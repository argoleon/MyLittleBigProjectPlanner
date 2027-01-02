//! `transition_ticket`: a ticket moved through its workflow
//! (`POST /api/v1/issues/{key}/transitions`).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::compact::{cut, items};
use super::get_ticket::changed;
use super::project_options::ProjectOptions;
use super::update_ticket::stale;
use super::{CallerApi, ToolError, ToolResult, key_argument, write_tool};

pub const NAME: &str = "transition_ticket";

const DESCRIPTION: &str = "Change the status of a ticket through a transition of its workflow, as the user. \
Ask the user to confirm first. Name the status to reach (`to`, its key) or the transition (`transition`, its \
name or id); `list_options` gives the workflow. The workflow, the user's role and the state of the ticket decide: a \
transition refused says what is not met (`conditions`), and the error lists those they may run. Some transitions ask for field \
values (`fields`, by key). Give `version` to change it only if nobody did since `get_ticket` read it.";

/// Transitions listed in an error.
const LISTED: usize = 20;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    /// Key of the ticket, such as `PLAT-142`.
    key: String,
    /// Key of the status to reach, such as `done`.
    #[serde(default)]
    to: Option<String>,
    /// Name or id of the transition, instead of `to`.
    #[serde(default)]
    transition: Option<String>,
    /// Values of the fields the transition asks for, by key.
    #[serde(default)]
    fields: Map<String, Value>,
    /// The `version` of the ticket as `get_ticket` read it; left out, whatever
    /// its version.
    #[serde(default)]
    version: Option<i64>,
}

pub fn tool() -> Tool {
    write_tool::<Arguments>(NAME, "Change the status of a ticket", DESCRIPTION)
}

pub async fn call(api: CallerApi<'_>, arguments: Arguments) -> ToolResult {
    let ticket_key = key_argument("key", &arguments.key)?;
    let wanted = Wanted::of(&arguments)?;
    let ticket = api.get(&format!("/issues/{ticket_key}")).await?;
    let offered = api.get(&format!("/issues/{ticket_key}/transitions")).await?;
    let offered: Vec<Value> = items(&offered)
        .iter()
        .map(|t| json!({"id": t["id"], "name": t["name"], "to": t["toStatus"]["key"]}))
        .collect();
    let project = ticket["project"]["key"].as_str().unwrap_or_default();
    let options = ProjectOptions::of(api, project).await?;
    let id = match wanted.among(&offered) {
        Some(id) => id,
        None => {
            // Not offered to the user: the API says why, if the workflow
            // has it at all.
            let type_id = ticket["type"]["id"].as_str().unwrap_or_default();
            let workflow = options.transitions_of(type_id);
            let status = ticket["status"]["key"].as_str().unwrap_or_default();
            wanted
                .among(&workflow)
                .ok_or_else(|| not_in_workflow(&wanted, status, &offered))?
        }
    };
    let body = json!({
        "transitionId": id,
        "fields": options.field_values(&arguments.fields).await?,
    });
    let moved = api
        .change(
            reqwest::Method::POST,
            &format!("/issues/{ticket_key}/transitions"),
            &body,
            arguments.version,
        )
        .await
        .map_err(|error| match arguments.version {
            Some(version) => stale(error, version),
            None => error,
        })
        .map_err(|error| refused(options.explain(error), &offered))?;
    Ok(changed(&moved))
}

/// The transition asked for.
enum Wanted {
    To(String),
    Transition(String),
}

impl Wanted {
    fn of(arguments: &Arguments) -> Result<Self, ToolError> {
        match (&arguments.to, &arguments.transition) {
            (Some(to), None) if !to.trim().is_empty() => Ok(Self::To(to.trim().to_owned())),
            (None, Some(t)) if !t.trim().is_empty() => Ok(Self::Transition(t.trim().to_owned())),
            _ => Err(ToolError::arguments("give either `to` or `transition`")),
        }
    }

    /// The id of the first of `transitions` that is the one asked for.
    fn among(&self, transitions: &[Value]) -> Option<String> {
        let same = |value: &Value, text: &str| value.as_str().is_some_and(|v| v.eq_ignore_ascii_case(text));
        transitions
            .iter()
            .find(|t| match self {
                Self::To(to) => same(&t["to"], to),
                Self::Transition(name) => t["id"] == name.as_str() || same(&t["name"], name),
            })
            .and_then(|t| t["id"].as_str())
            .map(str::to_owned)
    }
}

/// No transition of the workflow is the one asked for.
fn not_in_workflow(wanted: &Wanted, status: &str, offered: &[Value]) -> ToolError {
    let what = match wanted {
        Wanted::To(to) => format!("leads from `{status}` to `{}`", cut(to, 80)),
        Wanted::Transition(name) => format!("is called `{}`", cut(name, 80)),
    };
    ToolError(json!({
        "code": "not_found",
        "detail": format!("no transition of the workflow of this ticket {what}"),
        "available": offered.iter().take(LISTED).collect::<Vec<_>>(),
    }))
}

/// A transition refused by the API, with those the user may run.
fn refused(mut error: ToolError, offered: &[Value]) -> ToolError {
    if matches!(
        error.code(),
        "permission.denied" | "transition.condition_not_met" | "validation_failed"
    ) && let Some(object) = error.0.as_object_mut()
    {
        object.insert(
            "available".to_owned(),
            offered.iter().take(LISTED).cloned().collect(),
        );
    }
    error
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transitions() -> Vec<Value> {
        vec![
            json!({"id": "x1", "name": "Start", "to": "in_progress"}),
            json!({"id": "x2", "name": "Finish", "to": "done"}),
        ]
    }

    fn wanted(mut arguments: Value) -> Result<Wanted, ToolError> {
        arguments["key"] = json!("PLAT-1");
        Wanted::of(&serde_json::from_value(arguments).unwrap())
    }

    #[test]
    fn a_transition_is_found_by_its_target_its_name_or_its_id() {
        let all = transitions();
        let found = |arguments: Value| wanted(arguments).unwrap().among(&all);
        assert_eq!(found(json!({"to": "DONE"})), Some("x2".to_owned()));
        assert_eq!(found(json!({"transition": "start"})), Some("x1".to_owned()));
        assert_eq!(found(json!({"transition": "x2"})), Some("x2".to_owned()));
        assert_eq!(found(json!({"to": "cancelled"})), None);
    }

    #[test]
    fn either_the_status_or_the_transition_is_asked_for() {
        for arguments in [
            json!({}),
            json!({"to": "done", "transition": "Finish"}),
            json!({"to": " "}),
        ] {
            assert_eq!(
                wanted(arguments).err().unwrap().0["detail"],
                "give either `to` or `transition`"
            );
        }
    }

    #[test]
    fn a_refusal_lists_what_the_user_may_run() {
        let error = not_in_workflow(&Wanted::To("cancelled".to_owned()), "todo", &transitions());
        assert_eq!(
            error.0["detail"],
            "no transition of the workflow of this ticket leads from `todo` to `cancelled`"
        );
        assert_eq!(error.0["available"].as_array().unwrap().len(), 2);
        let denied = ToolError::new("permission.denied", "the transition is restricted");
        assert_eq!(refused(denied, &transitions()).0["available"][1]["to"], "done");
        let other = ToolError::new("not_found", "no ticket");
        assert_eq!(refused(other, &transitions()).0.get("available"), None);
    }
}
