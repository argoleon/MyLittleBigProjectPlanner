//! `update_ticket`: changes to the fields of a ticket
//! (`PATCH /api/v1/issues/{key}`), only if nobody changed it meanwhile.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};

use super::compact::document;
use super::get_ticket::changed;
use super::project_options::ProjectOptions;
use super::{CallerApi, ToolError, ToolResult, date_argument, key_argument, write_tool};

pub const NAME: &str = "update_ticket";

const DESCRIPTION: &str = "Change fields of a ticket, as the user; what is not given stays as it is, and \
`null` empties a field. Ask the user to confirm first. Give the `version` that `get_ticket` read: if the \
ticket changed since, nothing is written and the error says so; read it again and ask the user. Fields go \
by their key; list values by their label or id; people by name, email, id or `me`. Use \
`transition_ticket` to change its status.";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    /// Key of the ticket, such as `PLAT-142`.
    key: String,
    /// The `version` of the ticket as `get_ticket` read it.
    version: i64,
    /// The title, 1 to 255 characters.
    #[serde(default)]
    summary: Option<String>,
    /// The description, plain text; a blank line between paragraphs; `null`
    /// removes it. It replaces the whole description and its formatting.
    #[serde(default, deserialize_with = "given")]
    description: Option<Option<String>>,
    /// `highest`, `high`, `medium`, `low` or `lowest`.
    #[serde(default)]
    priority: Option<String>,
    /// Who works on it: a name, an email, an id, `me`; `null`: nobody.
    #[serde(default, deserialize_with = "given")]
    assignee: Option<Option<String>>,
    /// First day, `YYYY-MM-DD`; `null` removes it.
    #[serde(default, deserialize_with = "given")]
    start: Option<Option<String>>,
    /// Due date, `YYYY-MM-DD`; `null` removes it.
    #[serde(default, deserialize_with = "given")]
    due: Option<Option<String>>,
    /// Values of fields of the project to change, by key; `null` empties one.
    #[serde(default)]
    fields: Map<String, Value>,
}

/// An argument given, `null` included.
fn given<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

pub fn tool() -> Tool {
    write_tool::<Arguments>(NAME, "Update a ticket", DESCRIPTION)
}

pub async fn call(api: CallerApi<'_>, arguments: Arguments) -> ToolResult {
    let key = key_argument("key", &arguments.key)?;
    let mut body = Map::new();
    if let Some(summary) = &arguments.summary {
        body.insert("summary".to_owned(), json!(summary));
    }
    if let Some(description) = &arguments.description {
        body.insert(
            "description".to_owned(),
            description.as_deref().map_or(Value::Null, document),
        );
    }
    if let Some(priority) = &arguments.priority {
        body.insert("priority".to_owned(), json!(priority.trim().to_lowercase()));
    }
    for (name, field, date) in [
        ("start", "startDate", &arguments.start),
        ("due", "dueDate", &arguments.due),
    ] {
        if let Some(date) = date {
            let date = match date {
                Some(date) => json!(date_argument(name, date)?.to_string()),
                None => Value::Null,
            };
            body.insert(field.to_owned(), date);
        }
    }
    if body.is_empty() && arguments.assignee.is_none() && arguments.fields.is_empty() {
        return Err(ToolError::arguments("nothing to change"));
    }
    let ticket = api.get(&format!("/issues/{key}")).await?;
    let project = ticket["project"]["key"].as_str().unwrap_or_default();
    let options = ProjectOptions::of(api, project).await?;
    if let Some(assignee) = &arguments.assignee {
        let id = match assignee {
            Some(who) => json!(options.person("assignee", "member", &json!(who)).await?),
            None => Value::Null,
        };
        body.insert("assigneeId".to_owned(), id);
    }
    if !arguments.fields.is_empty() {
        body.insert(
            "fields".to_owned(),
            Value::Object(options.field_values(&arguments.fields).await?),
        );
    }
    let path = format!("/issues/{key}");
    let updated = api
        .change(
            reqwest::Method::PATCH,
            &path,
            &Value::Object(body),
            Some(arguments.version),
        )
        .await
        .map_err(|error| stale(error, arguments.version))
        .map_err(|error| options.explain(error))?;
    Ok(changed(&updated))
}

/// A change refused because the ticket is no longer at `version`, said as
/// what the assistant should do.
pub fn stale(error: ToolError, version: i64) -> ToolError {
    if error.code() != "precondition_failed" {
        return error;
    }
    ToolError(json!({
        "code": "conflict",
        "detail": format!(
            "the ticket changed since version {version}: nothing was written; read it again with \
             get_ticket, tell the user what changed, then retry with its new version"
        ),
    }))
}
