//! `log_time`: time the user spent on a ticket
//! (`POST /api/v1/issues/{key}/time-entries`).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use super::compact::{hours, object};
use super::project_options::argument_of;
use super::{CallerApi, ToolError, ToolResult, date_argument, key_argument, write_tool};

pub const NAME: &str = "log_time";

const DESCRIPTION: &str = "Log time the user spent on a ticket, for themselves. Ask the user to confirm \
first. `duration` as people write it: `1h30`, `1.5` (hours), `90m`, `1:30`; at most 24 h a day for the user, \
never on a day to come. The ticket's remaining work goes down by the time logged, unless `remaining` gives \
it. Logging it twice makes two entries.";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    /// Key of the ticket, such as `PLAT-142`.
    key: String,
    /// The day the time was spent, `YYYY-MM-DD`; today at the latest.
    date: String,
    /// How long: `1h30`, `1.5` (hours), `90m` or `1:30`.
    duration: String,
    /// What was done.
    #[serde(default)]
    comment: Option<String>,
    /// Billable to a customer (`false` by default).
    #[serde(default)]
    billable: Option<bool>,
    /// The ticket's remaining work afterwards, such as `6h`; left out, lowered
    /// by the time logged.
    #[serde(default)]
    remaining: Option<String>,
}

pub fn tool() -> Tool {
    write_tool::<Arguments>(NAME, "Log time on a ticket", DESCRIPTION)
}

pub async fn call(api: CallerApi<'_>, arguments: Arguments) -> ToolResult {
    let ticket_key = key_argument("key", &arguments.key)?;
    let date = date_argument("date", &arguments.date)?;
    if arguments.duration.trim().is_empty() {
        return Err(ToolError::arguments("`duration` is empty"));
    }
    let mut body = json!({"workDate": date.to_string(), "duration": arguments.duration.trim()});
    if let Some(comment) = arguments
        .comment
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
    {
        body["comment"] = json!(comment);
    }
    if let Some(billable) = arguments.billable {
        body["billable"] = json!(billable);
    }
    if let Some(remaining) = &arguments.remaining {
        body["remaining"] = json!(remaining.trim());
    }
    let entry = api
        .create(&format!("/issues/{ticket_key}/time-entries"), &body)
        .await
        .map_err(|error| {
            error.with_fields_named(|path| match path {
                "workDate" => "date".to_owned(),
                "minutes" => "duration".to_owned(),
                other => argument_of(other).to_owned(),
            })
        })?;
    Ok(object([
        ("ticket", entry["issue"]["key"].clone()),
        ("id", entry["id"].clone()),
        ("date", entry["workDate"].clone()),
        ("hours", hours(&entry["minutes"])),
        ("comment", entry["comment"].clone()),
        ("billable", super::compact::flag(entry["billable"] == true)),
    ]))
}
