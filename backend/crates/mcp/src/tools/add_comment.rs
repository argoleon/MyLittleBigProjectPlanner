//! `add_comment`: a comment on a ticket (`POST /api/v1/issues/{key}/comments`).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use super::compact::{document, object};
use super::project_options::argument_of;
use super::{CallerApi, ToolError, ToolResult, key_argument, write_tool};

pub const NAME: &str = "add_comment";

const DESCRIPTION: &str = "Comment on a ticket, as the user. Ask the user to confirm first, and whether \
the comment is `internal` (the team only, by default) or `public` (also the requester on a request portal). \
Plain text; a blank line between paragraphs; ticket keys become links. Writing it twice makes two comments.";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
enum Visibility {
    Internal,
    Public,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    /// Key of the ticket, such as `PLAT-142`.
    key: String,
    /// The comment, plain text.
    text: String,
    /// `internal` (by default): the team only; `public`: also the requester
    /// on a request portal.
    #[serde(default)]
    visibility: Option<Visibility>,
}

pub fn tool() -> Tool {
    write_tool::<Arguments>(NAME, "Comment on a ticket", DESCRIPTION)
}

pub async fn call(api: CallerApi<'_>, arguments: Arguments) -> ToolResult {
    let ticket_key = key_argument("key", &arguments.key)?;
    if arguments.text.trim().is_empty() {
        return Err(ToolError::arguments("`text` is empty"));
    }
    let visibility = match arguments.visibility {
        Some(Visibility::Public) => "public",
        Some(Visibility::Internal) | None => "internal",
    };
    let body = json!({"content": document(&arguments.text), "visibility": visibility});
    let comment = api
        .create(&format!("/issues/{ticket_key}/comments"), &body)
        .await
        .map_err(|error| error.with_fields_named(|path| argument_of(path).to_owned()))?;
    Ok(object([
        ("ticket", json!(ticket_key.to_uppercase())),
        ("id", comment["id"].clone()),
        ("visibility", comment["visibility"].clone()),
        ("created", comment["createdAt"].clone()),
    ]))
}
