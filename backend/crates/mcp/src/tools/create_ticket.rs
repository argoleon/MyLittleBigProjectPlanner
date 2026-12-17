//! `create_ticket`: a new ticket (`POST /api/v1/projects/{key}/issues`).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::compact::document;
use super::get_ticket::changed;
use super::project_options::ProjectOptions;
use super::{CallerApi, ToolError, ToolResult, date_argument, key_argument, write_tool};

pub const NAME: &str = "create_ticket";

const DESCRIPTION: &str = "Create a ticket in a project, in the first status of its workflow, as the user. \
Ask the user to confirm first. `list_options` gives the types of the project and its fields, with those \
`required_at_creation`. Fields go by their key; list values by their label or id; people by name, email, \
id or `me`. Returns the new ticket with its key. Creating the same ticket twice makes two tickets.";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    /// Key of the project, such as `PLAT`.
    project: String,
    /// Key of the type, such as `story` (`list_options`).
    #[serde(rename = "type")]
    issue_type: String,
    /// The title, 1 to 255 characters.
    summary: String,
    /// The description, plain text; a blank line between paragraphs.
    #[serde(default)]
    description: Option<String>,
    /// `highest`, `high`, `medium` (by default), `low` or `lowest`.
    #[serde(default)]
    priority: Option<String>,
    /// Who works on it: a name, an email, an id, or `me`.
    #[serde(default)]
    assignee: Option<String>,
    /// First day, `YYYY-MM-DD`.
    #[serde(default)]
    start: Option<String>,
    /// Due date, `YYYY-MM-DD`.
    #[serde(default)]
    due: Option<String>,
    /// Key of the ticket it sits under (required for a sub-task).
    #[serde(default)]
    parent: Option<String>,
    /// Values of the fields of the project, by key, such as `{"points": 3}`.
    #[serde(default)]
    fields: Map<String, Value>,
}

pub fn tool() -> Tool {
    write_tool::<Arguments>(NAME, "Create a ticket", DESCRIPTION)
}

pub async fn call(api: CallerApi<'_>, arguments: Arguments) -> ToolResult {
    let options = ProjectOptions::of(api, &arguments.project).await?;
    let mut body = json!({
        "typeId": options.type_id(&arguments.issue_type)?,
        "summary": arguments.summary,
        "fields": options.field_values(&arguments.fields).await?,
    });
    if let Some(description) = &arguments.description {
        body["description"] = document(description);
    }
    if let Some(priority) = &arguments.priority {
        body["priority"] = json!(priority.trim().to_lowercase());
    }
    if let Some(assignee) = &arguments.assignee {
        body["assigneeId"] = json!(options.person("assignee", "member", &json!(assignee)).await?);
    }
    for (name, field, date) in [
        ("start", "startDate", &arguments.start),
        ("due", "dueDate", &arguments.due),
    ] {
        if let Some(date) = date {
            body[field] = json!(date_argument(name, date)?.to_string());
        }
    }
    let mut parent_key = Value::Null;
    if let Some(parent) = &arguments.parent {
        let parent = api
            .get(&format!("/issues/{}", key_argument("parent", parent)?))
            .await
            .map_err(|error| parent_error(&error).unwrap_or(error))?;
        body["parentId"] = parent["id"].clone();
        parent_key = parent["key"].clone();
    }
    let created = api
        .create(&format!("/projects/{}/issues", options.project), &body)
        .await
        .map_err(|error| options.explain(error))?;
    let mut answer = changed(&created);
    if !parent_key.is_null() {
        answer["parent"] = parent_key;
    }
    Ok(answer)
}

/// A parent not found, said as such.
fn parent_error(error: &ToolError) -> Option<ToolError> {
    (error.code() == "not_found")
        .then(|| ToolError::new("not_found", "`parent`: no such ticket the user may see"))
}
