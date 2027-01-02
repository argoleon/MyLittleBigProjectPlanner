//! The operations of the generated contract, and the requests the suite
//! makes of them: path, query and body filled from a tenant's fixture.
//!
//! Every path parameter, identifier field of a body and required query
//! parameter names a kind of object ([`path_kind`], [`field_kind`]); the
//! fixture of a tenant holds one object of each kind. A parameter or field
//! of a kind the suite does not know is an error: an operation added to
//! the API without the data to call it fails the suite.

use std::cell::Cell;
use std::collections::BTreeMap;

use reqwest::Method;
use serde_json::{Map, Value, json};

/// One object of each kind, by kind: ids, keys, slugs (strings).
pub type Fixture = BTreeMap<&'static str, String>;

/// Who may call an operation, from its `security` in the contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// No authentication (`[{}]`): sign-in, portals' public pages.
    Public,
    /// A session, and for most an API token too.
    Session,
}

/// An operation of the contract.
#[derive(Debug, Clone)]
pub struct Operation {
    pub method: Method,
    /// The path as in the contract, `{param}` included.
    pub template: String,
    pub spec: Value,
}

impl Operation {
    /// `GET /api/v1/boards/{id}`: how the suite and its lists name it.
    pub fn name(&self) -> String {
        format!("{} {}", self.method, self.template)
    }

    pub fn security(&self) -> Security {
        match self.spec.get("security").and_then(Value::as_array) {
            Some(schemes) if schemes.iter().any(|s| s.as_object().is_some_and(Map::is_empty)) => {
                Security::Public
            }
            _ => Security::Session,
        }
    }

    /// Whether an API token may call it (a `bearer` scheme).
    pub fn accepts_token(&self) -> bool {
        self.spec
            .get("security")
            .and_then(Value::as_array)
            .is_some_and(|schemes| schemes.iter().any(|s| s.get("bearer").is_some()))
    }

    /// The path parameters, in order.
    pub fn params(&self) -> Vec<&str> {
        self.template
            .split('/')
            .filter_map(|s| s.strip_prefix('{').and_then(|s| s.strip_suffix('}')))
            .collect()
    }

    /// Whether the path names an object of a tenant: the call is aimed at
    /// that object. `notice` and `event` are names fixed by the API.
    pub fn targeted(&self) -> bool {
        self.params()
            .iter()
            .any(|p| path_kind(&self.template, p).is_some_and(|kind| !FIXED_KINDS.contains(&kind)))
    }

    /// The JSON schema of the request body, if any.
    pub fn body_schema(&self) -> Option<&Value> {
        self.spec.pointer("/requestBody/content/application~1json/schema")
    }

    /// The query parameters: name, required, schema.
    pub fn query_params(&self) -> Vec<(&str, bool, &Value)> {
        self.spec
            .get("parameters")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|p| p["in"] == "query")
            .map(|p| {
                (
                    p["name"].as_str().unwrap_or_default(),
                    p["required"].as_bool().unwrap_or(false),
                    &p["schema"],
                )
            })
            .collect()
    }
}

/// Every operation of `contract`, in the contract's order.
pub fn operations(contract: &Value) -> Vec<Operation> {
    let mut operations = Vec::new();
    for (template, item) in contract["paths"].as_object().into_iter().flatten() {
        for (method, spec) in item.as_object().into_iter().flatten() {
            let method = match method.as_str() {
                "get" => Method::GET,
                "post" => Method::POST,
                "put" => Method::PUT,
                "patch" => Method::PATCH,
                "delete" => Method::DELETE,
                _ => continue,
            };
            operations.push(Operation {
                method,
                template: template.clone(),
                spec: spec.clone(),
            });
        }
    }
    operations
}

/// Kinds whose value is a name fixed by the API, the same in every tenant.
pub const FIXED_KINDS: &[&str] = &["notice", "event"];

/// The kind of object the path parameter `param` of `template` names.
pub fn path_kind(template: &str, param: &str) -> Option<&'static str> {
    let rest = template.strip_prefix("/api/v1/")?;
    let segments: Vec<&str> = rest.split('/').collect();
    let at = segments.iter().position(|s| *s == format!("{{{param}}}"))?;
    let root = segments[0];
    let before = if at > 0 { segments[at - 1] } else { "" };
    let kind = match (root, before, param) {
        ("assignments", _, "id") => "assignment",
        ("auth", "oidc", "id") | ("tenant", "oidc-providers", "id") => "oidcProvider",
        ("boards", _, "id") => "board",
        ("bulk-actions", _, "id") => "bulkAction",
        ("calendars", _, "id") => "calendar",
        ("calendars", "exceptions", "exceptionId") => "calendarException",
        ("dashboards", _, "id") => "dashboard",
        ("dashboards", _, "gadgetId") => "gadget",
        ("dashboards", _, "shareId") => "dashboardShare",
        ("exports", _, "id") => "listExport",
        ("import-connections", _, "id") => "importConnection",
        ("external-sources", _, "id") => "externalSource",
        ("imports", _, "id") => "import",
        ("issues", _, "idOrKey") => "issueKey",
        ("issues", _, "attachmentId") => "attachment",
        ("issues", _, "commentId") => "comment",
        ("issues", _, "linkId") => "link",
        ("me", "api-tokens", "id") => "apiToken",
        ("me", "exports", "id") => "personalExport",
        ("me", "oauth-grants", "id") => "oauthGrant",
        ("me", "sessions", "id") => "session",
        ("me", "themes", "id") => "myTheme",
        ("nodes", _, "id") => "project",
        ("nodes", _, "grantId") => "grant",
        ("nodes", _, "parentId") => "program",
        ("platform", "accounts", "accountId") => "account",
        ("platform", "tenants", "id") => "tenant",
        ("platform", "exports", "exportId") | ("tenant", "exports", "id") => "tenantExport",
        ("portal", _, "slug") => "portalSlug",
        ("portal", "requests", "key") => "requestKey",
        ("portal", _, "attachmentId") => "requestAttachment",
        ("portal" | "projects", "fields", "fieldId") => "sourceField",
        ("portals", _, "id") => "portal",
        ("portals", _, "notice") => "notice",
        ("portals", _, "invitationId") => "portalInvitation",
        ("portals", _, "logoId") => "logo",
        ("portals", _, "requestTypeId") => "requestType",
        ("project-configs", _, "id") => "config",
        ("project-configs", _, "automationId") => "automation",
        ("project-configs", _, "fieldId") => "field",
        ("project-configs", _, "typeId") => "issueType",
        ("project-configs", _, "migrationId") => "migration",
        ("project-configs", _, "event") => "event",
        ("project-configs", _, "screenId") => "screen",
        ("project-configs", _, "statusId") => "status",
        ("project-configs", _, "transitionId") => "transition",
        ("project-configs", _, "workflowId") => "workflow",
        ("projects", _, "key") => "projectKey",
        ("recurring-series", _, "id") => "series",
        ("reference-items", _, "id") => "referenceItem",
        ("resources", _, "id") | ("teams", _, "resourceId") => "resource",
        ("resources", _, "absenceId") => "absence",
        ("resources", _, "patternId") => "capacityPattern",
        ("resources", "exceptions", "exceptionId") => "resourceException",
        ("saved-filters", _, "id") => "savedFilter",
        ("sprints", _, "id") => "sprint",
        ("teams", _, "id") => "team",
        ("themes", _, "id") => "theme",
        ("tenant", "groups", "id") => "group",
        ("tenant", "members", "accountId") => "member",
        ("tenant", "invitations", "id") => "invitation",
        ("tenant", "oauth-clients", "id") => "oauthClient",
        ("tenant", "roles", "id") => "role",
        ("tenant", "service-accounts", "id") => "serviceAccount",
        ("tenant", _, "tokenId") => "serviceToken",
        ("time-entries", _, "id") => "timeEntry",
        ("versions", _, "id") => "version",
        _ => return None,
    };
    Some(kind)
}

/// The kind of object an identifier field of a body or a query parameter
/// names, from its name (plural names as their singular).
pub fn field_kind(template: &str, name: &str) -> Option<&'static str> {
    let singular = match name {
        "ids" => "id",
        "accountIds" | "fieldIds" | "groupIds" | "issueIds" | "issueTypeIds" | "parentIds"
        | "resourceIds" | "roleIds" | "versionIds" | "ownerIds" => &name[..name.len() - 1],
        "statusIds" => "statusId",
        other => other,
    };
    let kind = match singular {
        // The id of the object itself or of its siblings, by path.
        "id" if template.contains("/notifications/") => "notification",
        "id" if template.contains("/request-types/") => "requestType",
        "id" if template.contains("/issue-types/") => "issueType",
        // A member no resource is linked to yet.
        "accountId" if template == "/api/v1/resources" || template == "/api/v1/resources/{id}" => {
            "freeMember"
        }
        "accountId" | "assigneeId" | "ownerId" => "member",
        "afterId" | "beforeId" | "issueId" => "issue",
        "assignmentId" => "assignment",
        "calendarId" => "calendar",
        "columnId" => "boardColumn",
        "connectionId" => "importConnection",
        "configId" => "config",
        "sourceId" => "externalSource",
        "copyOf" | "workflowId" => "workflow",
        "dashboardId" => "dashboard",
        "id" if template.contains("/dashboards/") => "gadget",
        "team" | "teamId" => "team",
        "themeId" => "theme",
        "under" | "ancestorOf" | "descendantOf" | "node" | "nodeId" | "projectId" => "project",
        "seriesId" => "series",
        "automation" => "automation",
        "fieldId" | "validators" => "field",
        "fromId" | "toId" | "statusId" => "status",
        "groupId" | "targetId" => "group",
        "issueTypeId" | "typeId" | "parentId" if template.contains("/project-configs/") => "issueType",
        "issueTypeId" | "typeId" => "issueType",
        "parentId" if template.starts_with("/api/v1/nodes") => "program",
        "parentId" => "parentIssue",
        "logoId" => "logo",
        "moveTo" => "otherVersion",
        "personId" | "resourceId" => "resource",
        "requestTypeId" => "requestType",
        "roleId" => "role",
        "screenId" => "screen",
        "serviceAccountId" => "serviceAccount",
        "sprintId" => "sprint",
        "tenantId" => "tenant",
        "transitionId" => "transition",
        "versionId" => "version",
        _ => return None,
    };
    Some(kind)
}

/// Requests to an operation, filled from one tenant's fixture.
pub struct Generator<'a> {
    pub contract: &'a Value,
    pub fixture: &'a Fixture,
    /// The date of the generated dates (`YYYY-MM-DD`).
    pub today: String,
    counter: Cell<u32>,
}

impl<'a> Generator<'a> {
    pub fn new(contract: &'a Value, fixture: &'a Fixture, today: String) -> Self {
        Self {
            contract,
            fixture,
            today,
            counter: Cell::new(0),
        }
    }

    fn next(&self) -> u32 {
        self.counter.set(self.counter.get() + 1);
        self.counter.get()
    }

    fn fixture(&self, kind: &str, what: &str) -> Result<String, String> {
        self.fixture
            .get(kind)
            .cloned()
            .ok_or_else(|| format!("{what}: no {kind} in the fixture"))
    }

    /// The path of `op`, its parameters filled.
    pub fn path(&self, op: &Operation) -> Result<String, String> {
        let mut path = op.template.clone();
        for param in op.params() {
            let kind = path_kind(&op.template, param)
                .ok_or_else(|| format!("{}: no kind for the path parameter {{{param}}}", op.name()))?;
            let value = self.fixture(kind, &op.name())?;
            path = path.replace(&format!("{{{param}}}"), &value);
        }
        Ok(path)
    }

    /// The query string of `op` (with its `?`), or nothing: its required
    /// parameters, and its optional identifier ones, which may let data
    /// through as filters.
    pub fn query(&self, op: &Operation) -> Result<String, String> {
        let mut pairs = Vec::new();
        for (name, required, schema) in op.query_params() {
            let schema = self.resolve(schema);
            let is_id = self.mentions_uuid(schema, 0);
            if !required && !is_id {
                continue;
            }
            let value = self.value(op, schema, name, 0)?;
            let text = match value {
                Value::String(s) => s,
                Value::Array(items) => items
                    .iter()
                    .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
                    .collect::<Vec<_>>()
                    .join(","),
                Value::Null => continue,
                other => other.to_string(),
            };
            pairs.push(format!("{name}={}", encode(&text)));
        }
        Ok(if pairs.is_empty() {
            String::new()
        } else {
            format!("?{}", pairs.join("&"))
        })
    }

    /// The body of `op`, if it takes one.
    pub fn body(&self, op: &Operation) -> Result<Option<Value>, String> {
        match op.body_schema() {
            Some(schema) => self.value(op, schema, "", 0).map(Some),
            None => Ok(None),
        }
    }

    fn resolve<'s>(&'s self, schema: &'s Value) -> &'s Value {
        let mut schema = schema;
        for _ in 0..8 {
            match schema.get("$ref").and_then(Value::as_str) {
                Some(reference) => {
                    let pointer = reference.trim_start_matches('#');
                    match self.contract.pointer(pointer) {
                        Some(target) => schema = target,
                        None => return schema,
                    }
                }
                None => return schema,
            }
        }
        schema
    }

    /// Whether `schema` holds an identifier (`format: uuid`) somewhere.
    fn mentions_uuid(&self, schema: &Value, depth: u32) -> bool {
        if depth > 6 {
            return false;
        }
        let schema = self.resolve(schema);
        if schema.get("format").and_then(Value::as_str) == Some("uuid") {
            return true;
        }
        ["oneOf", "anyOf", "allOf"]
            .iter()
            .filter_map(|k| schema.get(*k).and_then(Value::as_array))
            .flatten()
            .chain(schema.get("items"))
            .chain(
                schema
                    .get("properties")
                    .and_then(Value::as_object)
                    .into_iter()
                    .flat_map(|p| p.values()),
            )
            .any(|s| self.mentions_uuid(s, depth + 1))
    }

    /// A value for `schema`, the field `name` of `op`.
    fn value(&self, op: &Operation, schema: &Value, name: &str, depth: u32) -> Result<Value, String> {
        if depth > 8 {
            return Ok(Value::Null);
        }
        let schema = self.resolve(schema);
        if let Some(all) = schema.get("allOf").and_then(Value::as_array) {
            let mut merged = Map::new();
            for part in all {
                if let Value::Object(object) = self.value(op, part, name, depth + 1)? {
                    merged.extend(object);
                }
            }
            return Ok(Value::Object(merged));
        }
        for key in ["oneOf", "anyOf"] {
            if let Some(variants) = schema.get(key).and_then(Value::as_array) {
                let variant = variants
                    .iter()
                    .find(|v| self.resolve(v).get("type").and_then(Value::as_str) != Some("null"))
                    .unwrap_or(&variants[0]);
                return self.value(op, variant, name, depth + 1);
            }
        }
        if let Some(constant) = schema.get("const") {
            return Ok(constant.clone());
        }
        if let Some(values) = schema.get("enum").and_then(Value::as_array) {
            return Ok(values
                .iter()
                .find(|v| !v.is_null())
                .cloned()
                .unwrap_or(Value::Null));
        }
        let kind = match schema.get("type") {
            Some(Value::String(t)) => t.as_str(),
            Some(Value::Array(types)) => types
                .iter()
                .filter_map(Value::as_str)
                .find(|t| *t != "null")
                .unwrap_or("null"),
            _ if schema.get("properties").is_some() => "object",
            _ => "",
        };
        let format = schema.get("format").and_then(Value::as_str).unwrap_or_default();
        Ok(match (kind, format) {
            ("string", "uuid") => {
                let kind = field_kind(&op.template, name)
                    .ok_or_else(|| format!("{}: no kind for the identifier field `{name}`", op.name()))?;
                Value::String(self.fixture(kind, &op.name())?)
            }
            ("string", "date") => Value::String(self.today.clone()),
            ("string", "date-time") => Value::String(format!("{}T09:00:00Z", self.today)),
            ("string", "email") => Value::String(format!("isolation-{}@example.test", self.next())),
            ("string", "uri") => Value::String("https://client.example.test/callback".to_owned()),
            ("string", _) => Value::String(self.text(op, name)?),
            ("integer", _) => json!(schema.get("minimum").and_then(Value::as_i64).unwrap_or(1).max(1)),
            ("number", _) => json!(schema.get("minimum").and_then(Value::as_f64).unwrap_or(1.0)),
            ("boolean", _) => Value::Bool(false),
            // Nested lists (value trees) stop at an empty one.
            ("array", _) if depth > 3 => json!([]),
            ("array", _) => {
                let items = schema.get("items").cloned().unwrap_or(Value::Null);
                let count = schema.get("minItems").and_then(Value::as_u64).unwrap_or(1).max(1);
                let mut values = Vec::new();
                for _ in 0..count {
                    values.push(self.value(op, &items, name, depth + 1)?);
                }
                Value::Array(values)
            }
            ("object", _) => {
                let properties = schema.get("properties").and_then(Value::as_object);
                let Some(properties) = properties else {
                    // A map: translations, or values by key.
                    return Ok(if name.ends_with("Translations") {
                        json!({"en": "isolation", "fr": "isolation"})
                    } else {
                        json!({})
                    });
                };
                let required: Vec<&str> = schema
                    .get("required")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                let mut object = Map::new();
                for (field, field_schema) in properties {
                    let wanted = required.contains(&field.as_str())
                        || (field != "id" && self.mentions_uuid(field_schema, 0));
                    if wanted {
                        object.insert(field.clone(), self.value(op, field_schema, field, depth + 1)?);
                    }
                }
                Value::Object(object)
            }
            // No type: rich text (a Tiptap document) in this API.
            _ => json!({"type": "doc", "content": [
                {"type": "paragraph", "content": [{"type": "text", "text": "isolation"}]}
            ]}),
        })
    }

    /// A text for the string field `name`.
    fn text(&self, op: &Operation, name: &str) -> Result<String, String> {
        let n = self.next();
        Ok(match name {
            "projectKey" => self.fixture("projectKey", &op.name())?,
            "issue" => self.fixture("otherIssueKey", &op.name())?,
            "statusKey" => self.fixture("statusKey", &op.name())?,
            "query" | "filter" => format!("project = {}", self.fixture("projectKey", &op.name())?),
            "slug" => format!("isolation-{n}"),
            "key" if op.template.starts_with("/api/v1/nodes") => format!("ISZ{}", letters(n)),
            "key" => format!("isolation_{n}"),
            "duration" | "remaining" => "1h".to_owned(),
            "timeZone" => "Europe/Paris".to_owned(),
            "start" => "09:00".to_owned(),
            "end" => "10:00".to_owned(),
            "icon" => "bug_report".to_owned(),
            "kind" if op.template.ends_with("/resolved-screen") => "creation".to_owned(),
            "code" => format!("ISO-{n}"),
            "issuer" => "https://sso.example.test/realms/isolation".to_owned(),
            "color" => "#336699".to_owned(),
            "language" | "locale" => "en".to_owned(),
            _ => format!("isolation {n}"),
        })
    }
}

/// `n` written with the letters A to Z (1 = A, 27 = AA).
pub fn letters(mut n: u32) -> String {
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(char::from(b'A' + u8::try_from(n % 26).unwrap_or(0)));
        n /= 26;
    }
    out.iter().rev().collect()
}

/// Percent-encodes a query value.
pub fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contract() -> Value {
        json!({
            "paths": {
                "/api/v1/boards/{id}": {
                    "get": {"security": [{"session": []}]},
                    "put": {
                        "security": [{"session": []}, {"bearer": ["admin"]}],
                        "requestBody": {"content": {"application/json": {"schema": {"$ref": "#/components/schemas/Board"}}}}
                    }
                },
                "/api/v1/portals/{id}/email-templates/{notice}": {"put": {}},
                "/api/v1/auth/sign-in": {"post": {"security": [{}]}},
                "/api/v1/workload/cell": {"get": {"parameters": [
                    {"in": "query", "name": "resourceId", "required": true, "schema": {"type": "string", "format": "uuid"}},
                    {"in": "query", "name": "day", "required": true, "schema": {"type": "string", "format": "date"}},
                    {"in": "query", "name": "limit", "schema": {"type": "integer"}}
                ]}},
                "/api/v1/widgets/{widgetId}": {"delete": {}}
            },
            "components": {"schemas": {"Board": {
                "type": "object",
                "required": ["name", "nameTranslations"],
                "properties": {
                    "name": {"type": "string"},
                    "nameTranslations": {"type": "object", "additionalProperties": {"type": "string"}},
                    "nodeId": {"type": ["string", "null"], "format": "uuid"},
                    "note": {"type": "string"},
                    "kind": {"type": "string", "enum": ["kanban", "scrum"]},
                    "columns": {"type": "array", "items": {"type": "object", "required": ["name"],
                        "properties": {"name": {"type": "string"}, "statusId": {"type": "string", "format": "uuid"}}}}
                }
            }}}
        })
    }

    fn fixture() -> Fixture {
        Fixture::from([
            ("board", "b-1".to_owned()),
            ("portal", "p-1".to_owned()),
            ("project", "n-1".to_owned()),
            ("resource", "r-1".to_owned()),
            ("status", "s-1".to_owned()),
        ])
    }

    fn op<'c>(operations: &'c [Operation], name: &str) -> &'c Operation {
        operations.iter().find(|o| o.name() == name).unwrap()
    }

    #[test]
    fn operations_are_read_with_their_security_and_aim() {
        let contract = contract();
        let operations = operations(&contract);
        assert_eq!(operations.len(), 6);
        assert_eq!(
            op(&operations, "POST /api/v1/auth/sign-in").security(),
            Security::Public
        );
        assert_eq!(
            op(&operations, "GET /api/v1/boards/{id}").security(),
            Security::Session
        );
        assert!(op(&operations, "PUT /api/v1/boards/{id}").accepts_token());
        assert!(!op(&operations, "GET /api/v1/boards/{id}").accepts_token());
        assert!(op(&operations, "GET /api/v1/boards/{id}").targeted());
        assert!(!op(&operations, "GET /api/v1/workload/cell").targeted());
        // The notice is a name of the API; the portal is the target.
        assert!(op(&operations, "PUT /api/v1/portals/{id}/email-templates/{notice}").targeted());
    }

    #[test]
    fn paths_are_filled_from_the_fixture_and_unknown_parameters_fail() {
        let contract = contract();
        let operations = operations(&contract);
        let fixture = fixture();
        let generator = Generator::new(&contract, &fixture, "2026-12-18".to_owned());
        assert_eq!(
            generator
                .path(op(&operations, "GET /api/v1/boards/{id}"))
                .unwrap(),
            "/api/v1/boards/b-1"
        );
        let error = generator
            .path(op(&operations, "DELETE /api/v1/widgets/{widgetId}"))
            .unwrap_err();
        assert!(
            error.contains("no kind for the path parameter {widgetId}"),
            "{error}"
        );
        let error = generator
            .path(op(
                &operations,
                "PUT /api/v1/portals/{id}/email-templates/{notice}",
            ))
            .unwrap_err();
        assert!(error.contains("no notice in the fixture"), "{error}");
    }

    #[test]
    fn bodies_hold_the_required_fields_and_every_identifier() {
        let contract = contract();
        let operations = operations(&contract);
        let fixture = fixture();
        let generator = Generator::new(&contract, &fixture, "2026-12-18".to_owned());
        let body = generator
            .body(op(&operations, "PUT /api/v1/boards/{id}"))
            .unwrap()
            .unwrap();
        assert_eq!(
            body,
            json!({
                "columns": [{"name": "isolation 1", "statusId": "s-1"}],
                "name": "isolation 2",
                "nameTranslations": {"en": "isolation", "fr": "isolation"},
                "nodeId": "n-1"
            })
        );
        assert_eq!(
            generator
                .body(op(&operations, "GET /api/v1/boards/{id}"))
                .unwrap(),
            None
        );
    }

    #[test]
    fn queries_hold_the_required_and_identifier_parameters() {
        let contract = contract();
        let operations = operations(&contract);
        let fixture = fixture();
        let generator = Generator::new(&contract, &fixture, "2026-12-18".to_owned());
        assert_eq!(
            generator
                .query(op(&operations, "GET /api/v1/workload/cell"))
                .unwrap(),
            "?resourceId=r-1&day=2026-12-18"
        );
        let empty = Fixture::new();
        let generator = Generator::new(&contract, &empty, "2026-12-18".to_owned());
        let error = generator
            .query(op(&operations, "GET /api/v1/workload/cell"))
            .unwrap_err();
        assert!(error.contains("no resource in the fixture"), "{error}");
    }

    #[test]
    fn identifier_fields_of_unknown_kinds_fail() {
        assert_eq!(field_kind("/api/v1/boards", "nodeId"), Some("project"));
        assert_eq!(field_kind("/api/v1/nodes", "parentId"), Some("program"));
        assert_eq!(
            field_kind("/api/v1/projects/{key}/issues", "parentId"),
            Some("parentIssue")
        );
        assert_eq!(field_kind("/api/v1/bulk-actions", "issueIds"), Some("issue"));
        assert_eq!(field_kind("/api/v1/anything", "widgetId"), None);
    }

    #[test]
    fn letters_count_like_spreadsheet_columns_and_queries_are_encoded() {
        assert_eq!(letters(1), "A");
        assert_eq!(letters(26), "Z");
        assert_eq!(letters(27), "AA");
        assert_eq!(encode("project = ISA"), "project%20%3D%20ISA");
    }
}
