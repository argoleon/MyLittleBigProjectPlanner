//! Selection of returned fields (`?fields=id,code,label`, specification §15).
//!
//! Without `fields`, a resource returns its default fields. With it, only the
//! listed ones; an unknown name is a 400 so typos do not go unnoticed.
//!
//! Every JSON `GET` of the contract accepts `fields` (L15-US07): the
//! [`select`] layer keeps the selected properties of the resource, of each
//! element of an array, or of each element of `items` in a page (the page's
//! own `nextCursor` stays). The names it accepts are the properties the
//! contract declares for the response ([`FieldTable`], read from the
//! contract at startup like the scopes), and [`document_selection`] adds the
//! parameter to those operations. Handlers never see it: it is taken out of
//! the query string. An operation that declares its own `fields` parameter
//! (the reference items, with default fields) handles it itself.

use std::collections::{BTreeSet, HashMap};

use axum::body::{Body, to_bytes};
use axum::extract::{MatchedPath, Request, State};
use axum::http::{Method, Uri, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use domain::validation::FieldError;
use serde_json::{Value, json};
use utoipa::openapi::OpenApi as Contract;

use crate::problem::{ErrorCode, Problem};
use crate::tenant::AppState;

/// Name of the query parameter.
pub const PARAM: &str = "fields";

/// Largest response body the layer reads back to select fields.
const MAX_BODY: usize = 64 * 1024 * 1024;

/// The fields to return.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldSelection(Vec<String>);

impl FieldSelection {
    /// Parses `?fields=` against the resource's `available` fields;
    /// `None` or empty selects `defaults`.
    pub fn parse(raw: Option<&str>, available: &[&str], defaults: &[&str]) -> Result<Self, Problem> {
        let Some(raw) = raw.filter(|r| !r.trim().is_empty()) else {
            return Ok(Self(defaults.iter().map(|f| (*f).to_owned()).collect()));
        };
        let mut selected = Vec::new();
        let mut unknown = Vec::new();
        for name in raw.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            if !available.contains(&name) {
                unknown.push(FieldError::new(format!("fields.{name}"), "unknown_field"));
            } else if !selected.iter().any(|s| s == name) {
                selected.push(name.to_owned());
            }
        }
        if unknown.is_empty() {
            Ok(Self(selected))
        } else {
            Err(Problem::new(ErrorCode::InvalidQuery).with_errors(unknown))
        }
    }

    /// Keeps only the selected keys of a serialized object.
    pub fn apply(&self, mut value: Value) -> Value {
        if let Value::Object(map) = &mut value {
            map.retain(|key, _| self.0.iter().any(|f| f == key));
        }
        value
    }

    /// Keeps only the selected keys where `shape` says the fields are.
    fn apply_to(&self, shape: Shape, value: Value) -> Value {
        match (shape, value) {
            (Shape::Object, value) => self.apply(value),
            (Shape::Array, Value::Array(items)) => {
                Value::Array(items.into_iter().map(|i| self.apply(i)).collect())
            }
            (Shape::Items, Value::Object(mut page)) => {
                if let Some(Value::Array(items)) = page.remove("items") {
                    let items = items.into_iter().map(|i| self.apply(i)).collect();
                    page.insert("items".to_owned(), Value::Array(items));
                }
                Value::Object(page)
            }
            (_, value) => value,
        }
    }
}

/// Where the selectable fields of a response are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// The response is the resource.
    Object,
    /// The response is an array of resources.
    Array,
    /// The response is a page: resources under `items`.
    Items,
}

/// The fields a `GET` operation lets select.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Selectable {
    shape: Shape,
    names: Vec<String>,
}

/// The selectable fields of every JSON `GET` of the contract, by path
/// template (`/api/v1/issues/{idOrKey}`, as `MatchedPath` gives it).
#[derive(Debug, Default, Clone)]
pub struct FieldTable {
    operations: HashMap<String, Selectable>,
}

impl FieldTable {
    /// The `GET` operations whose response the contract describes as JSON
    /// objects with properties, but those declaring `fields` themselves.
    fn from_value(contract: &Value) -> Self {
        let mut operations = HashMap::new();
        let schemas = &contract["components"]["schemas"];
        if let Some(paths) = contract["paths"].as_object() {
            for (path, item) in paths {
                let operation = &item["get"];
                if !operation.is_object() || declares_fields(operation) {
                    continue;
                }
                let schema = &operation["responses"]["200"]["content"]["application/json"]["schema"];
                if let Some(selectable) = selectable(schema, schemas) {
                    operations.insert(path.clone(), selectable);
                }
            }
        }
        Self { operations }
    }

    fn get(&self, path: &str) -> Option<&Selectable> {
        self.operations.get(path)
    }

    /// The path templates of the operations, sorted (tests).
    pub fn paths(&self) -> Vec<&str> {
        let mut paths: Vec<&str> = self.operations.keys().map(String::as_str).collect();
        paths.sort_unstable();
        paths
    }
}

/// Whether `operation` declares a `fields` query parameter of its own.
fn declares_fields(operation: &Value) -> bool {
    operation["parameters"]
        .as_array()
        .is_some_and(|ps| ps.iter().any(|p| p["in"] == "query" && p["name"] == PARAM))
}

/// `schema` with its `$ref` followed.
fn resolve<'a>(schema: &'a Value, schemas: &'a Value) -> &'a Value {
    let mut current = schema;
    for _ in 0..8 {
        let Some(target) = current["$ref"].as_str() else {
            break;
        };
        let Some(name) = target.strip_prefix("#/components/schemas/") else {
            break;
        };
        current = &schemas[name];
    }
    current
}

/// Whether `schema` is of `kind` (`"type": "array"` or `["array", "null"]`).
fn is_type(schema: &Value, kind: &str) -> bool {
    match &schema["type"] {
        Value::String(t) => t == kind,
        Value::Array(types) => types.iter().any(|t| t == kind),
        _ => false,
    }
}

/// The properties of an object schema: its own, and those of its `allOf`,
/// `oneOf` and `anyOf` members.
fn properties(schema: &Value, schemas: &Value, found: &mut BTreeSet<String>, depth: u8) {
    if depth > 8 {
        return;
    }
    let schema = resolve(schema, schemas);
    if let Some(own) = schema["properties"].as_object() {
        found.extend(own.keys().cloned());
    }
    for combinator in ["allOf", "oneOf", "anyOf"] {
        for member in schema[combinator].as_array().into_iter().flatten() {
            properties(member, schemas, found, depth + 1);
        }
    }
}

/// The selectable fields of a response `schema`, if it has any.
fn selectable(schema: &Value, schemas: &Value) -> Option<Selectable> {
    let schema = resolve(schema, schemas);
    let named = |shape: Shape, of: &Value| {
        let mut found = BTreeSet::new();
        properties(of, schemas, &mut found, 0);
        (!found.is_empty()).then(|| Selectable {
            shape,
            names: found.into_iter().collect(),
        })
    };
    if is_type(schema, "array") {
        return named(Shape::Array, &schema["items"]);
    }
    let items = resolve(&schema["properties"]["items"], schemas);
    if is_type(items, "array")
        && let Some(page) = named(Shape::Items, &items["items"])
    {
        return Some(page);
    }
    named(Shape::Object, schema)
}

/// Adds the `fields` parameter, and its 400 answer, to every operation of
/// `contract` that [`select`] serves; returns their table.
pub fn document_selection(contract: &mut Contract) -> FieldTable {
    let Ok(json) = serde_json::to_value(&*contract) else {
        return FieldTable::default();
    };
    let table = FieldTable::from_value(&json);
    for (path, item) in &mut contract.paths.paths {
        let (Some(operation), Some(selectable)) = (item.get.as_mut(), table.get(path)) else {
            continue;
        };
        let of = match selectable.shape {
            Shape::Object => "",
            Shape::Array => " of each element",
            Shape::Items => " of each element of `items`",
        };
        let parameter = json!({
            "name": PARAM,
            "in": "query",
            "required": false,
            "description": format!(
                "Comma-separated fields to return{of}, e.g. `{}`. Default: every field. \
                 An unknown name: 400 `invalid_query`.",
                selectable.names.iter().take(2).cloned().collect::<Vec<_>>().join(",")
            ),
            "schema": {"type": "string"},
        });
        if let Ok(parameter) = serde_json::from_value(parameter) {
            operation.parameters.get_or_insert_with(Vec::new).push(parameter);
        }
        if !operation.responses.responses.contains_key("400") {
            let response = json!({
                "description": "`invalid_query`: an unknown name in `fields`",
                "content": {"application/problem+json": {"schema": {"$ref": "#/components/schemas/Problem"}}},
            });
            if let Ok(response) = serde_json::from_value(response) {
                operation.responses.responses.insert("400".to_owned(), response);
            }
        }
    }
    table
}

/// The value of `fields` in `query`, if given and not empty.
fn requested(query: Option<&str>) -> Option<String> {
    url::form_urlencoded::parse(query?.as_bytes())
        .find(|(name, _)| name == PARAM)
        .map(|(_, value)| value.into_owned())
        .filter(|value| !value.trim().is_empty())
}

/// `uri` without its `fields` parameter.
fn without_fields(uri: &Uri) -> Option<Uri> {
    let query = uri.query()?;
    let kept: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes())
        .filter(|(name, _)| name != PARAM)
        .map(|(n, v)| (n.into_owned(), v.into_owned()))
        .collect();
    let mut path_and_query = uri.path().to_owned();
    if !kept.is_empty() {
        path_and_query.push('?');
        path_and_query.push_str(
            &url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs(kept)
                .finish(),
        );
    }
    let mut parts = uri.clone().into_parts();
    parts.path_and_query = path_and_query.parse().ok();
    Uri::from_parts(parts).ok()
}

/// Layer of the router: applies `?fields=` to the JSON `GET` operations of
/// the [`FieldTable`].
pub async fn select(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    if request.method() != Method::GET {
        return next.run(request).await;
    }
    let Some(raw) = requested(request.uri().query()) else {
        return next.run(request).await;
    };
    let Some(selectable) = request
        .extensions()
        .get::<MatchedPath>()
        .and_then(|path| state.fields.get(path.as_str()))
        .cloned()
    else {
        return next.run(request).await;
    };
    let names: Vec<&str> = selectable.names.iter().map(String::as_str).collect();
    let selection = match FieldSelection::parse(Some(&raw), &names, &[]) {
        Ok(selection) => selection,
        Err(problem) => return problem.into_response(),
    };
    if let Some(uri) = without_fields(request.uri()) {
        *request.uri_mut() = uri;
    }
    let response = next.run(request).await;
    let is_json = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"));
    if !response.status().is_success() || !is_json {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let Ok(Ok(value)) = to_bytes(body, MAX_BODY)
        .await
        .map(|b| serde_json::from_slice::<Value>(&b))
    else {
        return Problem::new(ErrorCode::Internal).into_response();
    };
    let selected = selection.apply_to(selectable.shape, value);
    let Ok(bytes) = serde_json::to_vec(&selected) else {
        return Problem::new(ErrorCode::Internal).into_response();
    };
    parts.headers.remove(header::CONTENT_LENGTH);
    Response::from_parts(parts, Body::from(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    const AVAILABLE: &[&str] = &["id", "code", "label", "labelTranslations"];
    const DEFAULTS: &[&str] = &["id", "code", "label"];

    #[test]
    fn absent_or_empty_selects_defaults() {
        let expected = FieldSelection(vec!["id".into(), "code".into(), "label".into()]);
        assert_eq!(
            FieldSelection::parse(None, AVAILABLE, DEFAULTS).unwrap(),
            expected
        );
        assert_eq!(
            FieldSelection::parse(Some(" "), AVAILABLE, DEFAULTS).unwrap(),
            expected
        );
    }

    #[test]
    fn selected_fields_are_kept_once() {
        let selection = FieldSelection::parse(Some("id, labelTranslations,id"), AVAILABLE, DEFAULTS).unwrap();
        let value = json!({"id": 1, "code": "A", "label": "x", "labelTranslations": {"fr": "x"}});
        assert_eq!(
            selection.apply(value),
            json!({"id": 1, "labelTranslations": {"fr": "x"}})
        );
    }

    #[test]
    fn unknown_fields_are_reported() {
        let err = FieldSelection::parse(Some("id,secret,cod"), AVAILABLE, DEFAULTS).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidQuery);
        let fields: Vec<_> = err.errors.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(fields, vec!["fields.secret", "fields.cod"]);
    }

    fn contract() -> Value {
        let page = json!({"$ref": "#/components/schemas/ThingPage"});
        json!({
            "paths": {
                "/things": {"get": {"responses": {"200": {"content": {"application/json": {"schema": page}}}}}},
                "/things/{id}": {"get": {"responses": {"200": {"content": {"application/json": {
                    "schema": {"$ref": "#/components/schemas/Thing"}}}}}}},
                "/things/all": {"get": {"responses": {"200": {"content": {"application/json": {
                    "schema": {"type": "array", "items": {"$ref": "#/components/schemas/Thing"}}}}}}}},
                "/things/{id}/file": {"get": {"responses": {"200": {"content": {"text/csv": {}}}}}},
                "/own": {"get": {
                    "parameters": [{"in": "query", "name": "fields"}],
                    "responses": {"200": {"content": {"application/json": {
                        "schema": {"$ref": "#/components/schemas/Thing"}}}}}}},
                "/things/{id}/rename": {"post": {"responses": {"200": {"content": {"application/json": {
                    "schema": {"$ref": "#/components/schemas/Thing"}}}}}}},
            },
            "components": {"schemas": {
                "Thing": {"allOf": [
                    {"type": "object", "properties": {"id": {}, "code": {}}},
                    {"oneOf": [{"properties": {"label": {}}}, {"properties": {"color": {}}}]},
                ]},
                "ThingPage": {"type": "object", "properties": {
                    "items": {"type": "array", "items": {"$ref": "#/components/schemas/Thing"}},
                    "nextCursor": {"type": ["string", "null"]},
                }},
            }},
        })
    }

    #[test]
    fn the_table_holds_the_json_gets_without_their_own_fields() {
        let table = FieldTable::from_value(&contract());
        assert_eq!(table.paths(), vec!["/things", "/things/all", "/things/{id}"]);
        let names = vec![
            "code".to_owned(),
            "color".to_owned(),
            "id".to_owned(),
            "label".to_owned(),
        ];
        assert_eq!(
            table.get("/things"),
            Some(&Selectable {
                shape: Shape::Items,
                names: names.clone()
            })
        );
        assert_eq!(
            table.get("/things/all"),
            Some(&Selectable {
                shape: Shape::Array,
                names: names.clone()
            })
        );
        assert_eq!(
            table.get("/things/{id}"),
            Some(&Selectable {
                shape: Shape::Object,
                names
            })
        );
    }

    #[test]
    fn the_selection_applies_where_the_fields_are() {
        let names = ["id", "code", "label"];
        let selection = FieldSelection::parse(Some("id"), &names, &[]).unwrap();
        let thing = || json!({"id": 1, "code": "A", "label": "x"});
        assert_eq!(selection.apply_to(Shape::Object, thing()), json!({"id": 1}));
        assert_eq!(
            selection.apply_to(Shape::Array, json!([thing(), thing()])),
            json!([{"id": 1}, {"id": 1}])
        );
        assert_eq!(
            selection.apply_to(Shape::Items, json!({"items": [thing()], "nextCursor": "c"})),
            json!({"items": [{"id": 1}], "nextCursor": "c"})
        );
        // Another shape than the contract's is left alone.
        assert_eq!(selection.apply_to(Shape::Array, thing()), thing());
    }

    #[test]
    fn fields_is_read_and_taken_out_of_the_query() {
        assert_eq!(
            requested(Some("limit=5&fields=id%2Ccode")),
            Some("id,code".to_owned())
        );
        assert_eq!(requested(Some("fields=")), None);
        assert_eq!(requested(Some("limit=5")), None);
        assert_eq!(requested(None), None);
        let uri: Uri = "/api/v1/things?limit=5&fields=id,code&cursor=a%2Bb"
            .parse()
            .unwrap();
        assert_eq!(
            without_fields(&uri).unwrap().to_string(),
            "/api/v1/things?limit=5&cursor=a%2Bb"
        );
        let uri: Uri = "/api/v1/things?fields=id".parse().unwrap();
        assert_eq!(without_fields(&uri).unwrap().to_string(), "/api/v1/things");
    }
}
