//! What the write tools take by stable key, as the API takes it by id: the
//! type, the fields and their values, and the people of a project
//! (`GET /api/v1/projects/{key}/options`, `GET /api/v1/projects/{key}/people`).
//!
//! It only translates: whether a value is allowed, required or hidden is the
//! API's answer (specification §16).

use infra::uuid::Uuid;
use serde_json::{Map, Value, json};

use super::compact::{cut, items};
use super::{CallerApi, ToolError, key_argument, query};

/// Longest name shown in an error.
const NAME_CHARS: usize = 80;
/// Values listed when the one given is not found.
const CANDIDATES: usize = 20;

fn is_id(text: &str) -> bool {
    Uuid::parse_str(text.trim()).is_ok()
}

/// The options of a project, and how to call the API about it.
pub struct ProjectOptions<'a> {
    api: CallerApi<'a>,
    /// The key of the project.
    pub project: String,
    options: Value,
}

impl<'a> ProjectOptions<'a> {
    /// The options of the project `project` (its key).
    pub async fn of(api: CallerApi<'a>, project: &str) -> Result<Self, ToolError> {
        let project = key_argument("project", project)?;
        let options = api.get(&format!("/projects/{project}/options")).await?;
        Ok(Self {
            api,
            project,
            options,
        })
    }

    #[cfg(test)]
    fn from_value(api: CallerApi<'a>, options: Value) -> Self {
        Self {
            api,
            project: options["project"]["key"].as_str().unwrap_or_default().to_owned(),
            options,
        }
    }

    /// The id of the type `key`.
    pub fn type_id(&self, key: &str) -> Result<String, ToolError> {
        let types = items(&self.options["types"]);
        types
            .iter()
            .find(|t| t["key"] == key.trim() || t["id"] == key.trim())
            .and_then(|t| t["id"].as_str())
            .map(str::to_owned)
            .ok_or_else(|| {
                ToolError::arguments(format!(
                    "no type `{}` in {}; there are: {}",
                    cut(key, NAME_CHARS),
                    self.project,
                    keys(types)
                ))
            })
    }

    /// The transitions of the workflow of the type `type_id`, the statuses
    /// by key: `id`, `name`, `from` (`*`: any status) and `to`.
    pub fn transitions_of(&self, type_id: &str) -> Vec<Value> {
        let Some(workflow) = items(&self.options["workflows"])
            .iter()
            .find(|w| items(&w["typeIds"]).iter().any(|id| id == type_id))
        else {
            return Vec::new();
        };
        let status_key = |id: &Value| {
            items(&workflow["statuses"])
                .iter()
                .find(|s| s["status"]["id"] == *id)
                .map_or(Value::Null, |s| s["status"]["key"].clone())
        };
        items(&workflow["transitions"])
            .iter()
            .map(|t| {
                json!({
                    "id": t["id"],
                    "name": t["name"],
                    "from": if t["fromStatusId"].is_null() { json!("*") } else { status_key(&t["fromStatusId"]) },
                    "to": status_key(&t["toStatusId"]),
                })
            })
            .collect()
    }

    /// `error`, its fields named as the tools name them: custom fields by
    /// key, the others by argument.
    pub fn explain(&self, error: ToolError) -> ToolError {
        let fields = items(&self.options["fields"]);
        error.with_fields_named(|path| {
            if let Some(id) = path.strip_prefix("fields.") {
                let key = fields
                    .iter()
                    .find(|f| f["fieldId"] == id)
                    .and_then(|f| f["key"].as_str())
                    .unwrap_or(id);
                return format!("fields.{key}");
            }
            argument_of(path).to_owned()
        })
    }

    /// The values of `fields` (by key, or by id), by field id, as the API
    /// takes them.
    pub async fn field_values(&self, fields: &Map<String, Value>) -> Result<Map<String, Value>, ToolError> {
        let all = items(&self.options["fields"]);
        let mut values = Map::new();
        for (key, value) in fields {
            let field = all
                .iter()
                .find(|f| f["key"] == key.as_str() || f["fieldId"] == key.as_str())
                .ok_or_else(|| {
                    ToolError::arguments(format!(
                        "no field `{}` in {}; there are: {}",
                        cut(key, NAME_CHARS),
                        self.project,
                        keys(all)
                    ))
                })?;
            let id = field["fieldId"].as_str().unwrap_or_default().to_owned();
            values.insert(id, self.value(field, value).await?);
        }
        Ok(values)
    }

    /// `value` for `field`: list values by label or id, people by name,
    /// email, id or `me`, a ticket by its key.
    async fn value(&self, field: &Value, value: &Value) -> Result<Value, ToolError> {
        if value.is_null() {
            return Ok(Value::Null);
        }
        let key = field["key"].as_str().unwrap_or_default();
        let one_or_many = |value: &Value| -> Vec<Value> {
            match value {
                Value::Array(all) => all.clone(),
                one => vec![one.clone()],
            }
        };
        match field["kind"].as_str().unwrap_or_default() {
            "single_select" => Ok(json!(self.list_value(field, value).await?)),
            "multi_select" => {
                let mut ids = Vec::new();
                for given in one_or_many(value) {
                    ids.push(json!(self.list_value(field, &given).await?));
                }
                Ok(Value::Array(ids))
            }
            "cascading_select" => {
                let path = one_or_many(value);
                let parent = match path.first() {
                    Some(first) => pick_value(key, &field["values"], first)?,
                    None => return Ok(json!([])),
                };
                let mut ids = vec![parent["id"].clone()];
                if let Some(second) = path.get(1) {
                    ids.push(json!(pick(key, &parent["children"], second)?));
                }
                Ok(Value::Array(ids))
            }
            "user" if field["multiple"] == true => {
                let mut ids = Vec::new();
                for person in one_or_many(value) {
                    ids.push(json!(self.person(key, "member", &person).await?));
                }
                Ok(Value::Array(ids))
            }
            "user" => Ok(json!(self.person(key, "member", value).await?)),
            "group" => Ok(json!(self.person(key, "group", value).await?)),
            "issue_link" => Ok(json!(self.ticket_id(key, value).await?)),
            _ => Ok(value.clone()),
        }
    }

    /// The id of the value `given` of the list `field`: its label or its id.
    /// A list too long for the options is searched.
    async fn list_value(&self, field: &Value, given: &Value) -> Result<String, ToolError> {
        let key = field["key"].as_str().unwrap_or_default();
        let listed = pick(key, &field["values"], given);
        let (true, Err(_), Some(text)) = (
            field["searchable"] == true,
            &listed,
            given.as_str().map(str::trim),
        ) else {
            return listed;
        };
        // Whether it is a value of the field is the API's answer.
        if is_id(text) {
            return Ok(text.to_owned());
        }
        let found = self
            .api
            .get(&format!(
                "/projects/{}/fields/{}/values{}",
                self.project,
                field["fieldId"].as_str().unwrap_or_default(),
                query(&[("search", text)])
            ))
            .await?;
        if items(&found).is_empty() {
            return Err(ToolError::arguments(format!(
                "`{key}` has no value `{}`, nor one that holds it",
                cut(text, NAME_CHARS)
            )));
        }
        pick(key, &found, given)
    }

    /// The id of the member (or group, `kind`) `who` names: an id, `me`
    /// (the user), else a name or an email the project's people hold.
    pub async fn person(&self, name: &str, kind: &str, who: &Value) -> Result<String, ToolError> {
        let who = who
            .as_str()
            .map(str::trim)
            .filter(|w| !w.is_empty())
            .ok_or_else(|| ToolError::arguments(format!("`{name}` takes a name, an email or an id")))?;
        if is_id(who) {
            return Ok(who.to_owned());
        }
        if kind == "member" && who.eq_ignore_ascii_case("me") {
            return Ok(self.api.caller.principal_id.clone());
        }
        let search = query(&[("search", who), ("kind", kind)]);
        let found = self
            .api
            .get(&format!("/projects/{}/people{search}", self.project))
            .await?;
        let found = items(&found);
        let exact: Vec<&Value> = found
            .iter()
            .filter(|p| p["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(who)))
            .collect();
        let chosen = match (exact.as_slice(), found) {
            ([one], _) => Some(*one),
            ([], [one]) => Some(one),
            _ => None,
        };
        if let Some(id) = chosen.and_then(|p| p["id"].as_str()) {
            return Ok(id.to_owned());
        }
        let what = if kind == "group" { "group" } else { "member" };
        if found.is_empty() {
            return Err(ToolError::new(
                "not_found",
                format!("`{name}`: no {what} matches `{}`", cut(who, NAME_CHARS)),
            ));
        }
        let candidates: Vec<Value> = found
            .iter()
            .take(CANDIDATES)
            .map(|p| json!({"id": p["id"], "name": p["name"]}))
            .collect();
        Err(ToolError(json!({
            "code": "ambiguous",
            "detail": format!("`{name}`: several {what}s match `{}`: give the id of one", cut(who, NAME_CHARS)),
            "candidates": candidates,
        })))
    }

    /// The id of the ticket `key` (its key, or its id).
    async fn ticket_id(&self, name: &str, ticket: &Value) -> Result<String, ToolError> {
        let ticket = ticket
            .as_str()
            .ok_or_else(|| ToolError::arguments(format!("`{name}` takes the key of a ticket")))?;
        if is_id(ticket) {
            return Ok(ticket.trim().to_owned());
        }
        let ticket = key_argument(name, ticket)?;
        let found = self.api.get(&format!("/issues/{ticket}")).await?;
        Ok(found["id"].as_str().unwrap_or_default().to_owned())
    }
}

/// The argument of the tools for the field `path` of the API.
pub fn argument_of(path: &str) -> &str {
    match path {
        "typeId" => "type",
        "assigneeId" => "assignee",
        "parentId" => "parent",
        "startDate" => "start",
        "dueDate" => "due",
        "transitionId" => "transition",
        "content" => "text",
        other => other,
    }
}

/// The keys of `all`, for an error.
fn keys(all: &[Value]) -> String {
    let keys: Vec<&str> = all.iter().filter_map(|i| i["key"].as_str()).collect();
    keys.join(", ")
}

/// The value of `values` that `given` names, by id or label (any case).
fn pick_value<'v>(name: &str, values: &'v Value, given: &Value) -> Result<&'v Value, ToolError> {
    let all = items(values);
    let given = given
        .as_str()
        .map(str::trim)
        .ok_or_else(|| ToolError::arguments(format!("`{name}` takes the label or the id of a value")))?;
    all.iter()
        .find(|v| v["id"] == given)
        .or_else(|| {
            all.iter()
                .find(|v| v["label"].as_str().is_some_and(|l| l.eq_ignore_ascii_case(given)))
        })
        .ok_or_else(|| {
            let labels: Vec<&str> = all
                .iter()
                .take(CANDIDATES)
                .filter_map(|v| v["label"].as_str())
                .collect();
            ToolError::arguments(format!(
                "`{name}` has no value `{}`; there are: {}{}",
                cut(given, NAME_CHARS),
                labels.join(", "),
                if all.len() > CANDIDATES {
                    "… (list_options gives them all)"
                } else {
                    ""
                }
            ))
        })
}

fn pick(name: &str, values: &Value, given: &Value) -> Result<String, ToolError> {
    pick_value(name, values, given).map(|v| v["id"].as_str().unwrap_or_default().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ApiClient;
    use crate::auth::Caller;

    fn caller() -> Caller {
        Caller {
            token: "t".to_owned(),
            host: "acme.example".to_owned(),
            tenant_slug: "acme".to_owned(),
            principal_id: "0193e0a2-0000-7000-8000-000000000001".to_owned(),
            principal_name: "Camille Martin".to_owned(),
            scopes: Vec::new(),
        }
    }

    fn options() -> Value {
        json!({
            "project": {"key": "PLAT"},
            "types": [{"id": "t1", "key": "story"}, {"id": "t2", "key": "bug"}],
            "fields": [
                {"fieldId": "f1", "key": "application", "kind": "single_select",
                 "values": [{"id": "v1", "label": "Directory", "children": []}, {"id": "v2", "label": "Mail", "children": []}]},
                {"fieldId": "f2", "key": "platforms", "kind": "multi_select",
                 "values": [{"id": "v3", "label": "Web", "children": []}, {"id": "v4", "label": "Mobile", "children": []}]},
                {"fieldId": "f3", "key": "area", "kind": "cascading_select",
                 "values": [{"id": "v5", "label": "Europe", "children": [{"id": "v6", "label": "France", "children": []}]}]},
                {"fieldId": "f4", "key": "points", "kind": "number"},
                {"fieldId": "f5", "key": "owner", "kind": "user"},
                {"fieldId": "f6", "key": "reviewers", "kind": "user", "multiple": true},
            ],
        })
    }

    fn translated(fields: &Value) -> Result<Map<String, Value>, ToolError> {
        let client = ApiClient::new("http://127.0.0.1:9").unwrap();
        let caller = caller();
        let api = CallerApi {
            api: &client,
            caller: &caller,
        };
        let options = ProjectOptions::from_value(api, options());
        let fields = fields.as_object().unwrap().clone();
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(options.field_values(&fields))
    }

    #[test]
    fn the_fields_of_an_error_are_named_as_the_tools_name_them() {
        let client = ApiClient::new("http://127.0.0.1:9").unwrap();
        let caller = caller();
        let api = CallerApi {
            api: &client,
            caller: &caller,
        };
        let options = ProjectOptions::from_value(api, options());
        let problem = json!({"code": "validation_failed", "errors": [
            {"field": "fields.f4", "code": "required"}, {"field": "dueDate", "code": "before_start"},
            {"field": "fields.gone", "code": "not_applicable"}, {"field": "summary", "code": "length"}]});
        assert_eq!(
            options.explain(ToolError::of_problem(&problem, None)).0["errors"],
            json!([{"field": "fields.points", "code": "required"}, {"field": "due", "code": "before_start"},
                   {"field": "fields.gone", "code": "not_applicable"}, {"field": "summary", "code": "length"}])
        );
    }

    #[test]
    fn types_go_by_key() {
        let client = ApiClient::new("http://127.0.0.1:9").unwrap();
        let caller = caller();
        let api = CallerApi {
            api: &client,
            caller: &caller,
        };
        let options = ProjectOptions::from_value(api, options());
        assert_eq!(options.type_id("bug"), Ok("t2".to_owned()));
        assert_eq!(options.type_id("t1"), Ok("t1".to_owned()));
        assert_eq!(
            options.type_id("epic").unwrap_err().0["detail"],
            "no type `epic` in PLAT; there are: story, bug"
        );
    }

    #[test]
    fn values_go_by_label_or_id_as_each_kind_takes_them() {
        let values = translated(&json!({
            "application": "mail",
            "platforms": ["Web", "v4"],
            "area": ["Europe", "france"],
            "points": 5,
            "owner": "me",
            "reviewers": "0193e0a2-0000-7000-8000-000000000002",
            "f1": null,
        }))
        .unwrap();
        assert_eq!(
            Value::Object(values),
            json!({
                "f1": null,
                "f2": ["v3", "v4"],
                "f3": ["v5", "v6"],
                "f4": 5,
                "f5": "0193e0a2-0000-7000-8000-000000000001",
                "f6": ["0193e0a2-0000-7000-8000-000000000002"],
            })
        );
    }

    #[test]
    fn an_unknown_field_or_value_lists_what_there_is() {
        let error = translated(&json!({"severity": 3})).unwrap_err();
        assert_eq!(
            error.0["detail"],
            "no field `severity` in PLAT; there are: application, platforms, area, points, owner, reviewers"
        );
        let error = translated(&json!({"application": "Calendar"})).unwrap_err();
        assert_eq!(
            error.0["detail"],
            "`application` has no value `Calendar`; there are: Directory, Mail"
        );
        let error = translated(&json!({"application": 3})).unwrap_err();
        assert_eq!(error.code(), "invalid_arguments");
        // A person not found is asked to the API: unreachable here.
        let error = translated(&json!({"owner": "Camille"})).unwrap_err();
        assert_eq!(error.code(), "unavailable");
    }
}
