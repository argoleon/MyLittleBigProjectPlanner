//! `list_options`: what the tickets of a project can be
//! (`GET /api/v1/projects/{key}/options`).

use std::collections::HashMap;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::compact::{fit, flag, items, object};
use super::{CallerApi, MAX_RESPONSE_CHARS, ToolError, ToolResult, key_argument, query, read_tool};

pub const NAME: &str = "list_options";

/// The values of a list field shown, divided when the answer does not fit
/// the budget; of the only field asked, all that fit.
const FIELD_VALUES: usize = 50;
const ONE_FIELD_VALUES: usize = 1_000;

const DESCRIPTION: &str = "List what the tickets of a project can be: its types, its workflows (statuses, \
and transitions from one status to another, `allowed` when the user may run them), and its fields with the \
values of the lists. Queries and tickets use the `key` of each; changes also take the `id`. `from: \"*\"` is \
any status. `required_at_creation` is true, or the types it is required for. A list longer than what is \
shown gives its `values_total`: ask for this `field` alone to get more. One marked `searchable` only shows its \
first values: give part of a label as `value` with this `field` to find the others. Ask for one `type` to get only what \
applies to it.";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    /// Key of the project, such as `PLAT`.
    project: String,
    /// Key of a type: only its workflow and its fields.
    #[serde(default, rename = "type")]
    issue_type: Option<String>,
    /// Key of a field: only this field, with all its values.
    #[serde(default)]
    field: Option<String>,
    /// With `field`, for one marked `searchable`: its values that hold this
    /// text.
    #[serde(default)]
    value: Option<String>,
}

pub fn tool() -> Tool {
    read_tool::<Arguments>(NAME, "List the options of a project", DESCRIPTION)
}

pub async fn call(api: CallerApi<'_>, arguments: Arguments) -> ToolResult {
    let project = key_argument("project", &arguments.project)?;
    let mut options = api.get(&format!("/projects/{project}/options")).await?;
    if let Some(value) = &arguments.value {
        search(api, &project, &mut options, arguments.field.as_deref(), value).await?;
    }
    let chosen = Chosen::of(
        &options,
        arguments.issue_type.as_deref(),
        arguments.field.as_deref(),
    )?;
    Ok(fit(MAX_RESPONSE_CHARS, |divisor| {
        view(&options, &chosen, divisor)
    }))
}

/// Puts in `options` the values of the field `key` that hold `value`.
async fn search(
    api: CallerApi<'_>,
    project: &str,
    options: &mut Value,
    key: Option<&str>,
    value: &str,
) -> Result<(), ToolError> {
    let key = key.ok_or_else(|| ToolError::arguments("`value` goes with the `field` to search"))?;
    let field = options["fields"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .find(|f| f["key"] == key.trim() && f["searchable"] == true);
    // Of another list, every value is listed already.
    if let Some(field) = field {
        let id = field["fieldId"].as_str().unwrap_or_default();
        let path = format!(
            "/projects/{project}/fields/{id}/values{}",
            query(&[("search", value.trim())])
        );
        field["values"] = api.get(&path).await?;
    }
    Ok(())
}

/// What is asked of the options of a project.
#[derive(Default)]
struct Chosen<'a> {
    type_id: Option<&'a str>,
    field: Option<&'a str>,
}

impl<'a> Chosen<'a> {
    fn of(options: &'a Value, issue_type: Option<&str>, field: Option<&str>) -> Result<Self, ToolError> {
        let named = |name: &str, all: &'a Value, key: Option<&str>| match key {
            None => Ok(None),
            Some(key) => items(all)
                .iter()
                .find(|item| item["key"] == key)
                .map(Some)
                .ok_or_else(|| {
                    let keys: Vec<&str> = items(all).iter().filter_map(|i| i["key"].as_str()).collect();
                    ToolError::arguments(format!("no {name} `{key}`; there are {}", keys.join(", ")))
                }),
        };
        Ok(Self {
            type_id: named("type", &options["types"], issue_type)?.and_then(|t| t["id"].as_str()),
            field: named("field", &options["fields"], field)?.and_then(|f| f["key"].as_str()),
        })
    }

    /// The type `id` is asked for.
    fn includes(&self, id: &Value) -> bool {
        self.type_id.is_none_or(|chosen| *id == chosen)
    }

    /// The field applies to a type asked for.
    fn applies(&self, field: &Value) -> bool {
        self.field.is_none_or(|chosen| field["key"] == chosen)
            && (field["allTypes"] == true || items(&field["typeIds"]).iter().any(|id| self.includes(id)))
    }
}

/// The options as the assistant reads them, the lists of values divided by
/// `divisor`.
fn view(options: &Value, chosen: &Chosen<'_>, divisor: usize) -> Value {
    let keys_of = |all: &Value| -> HashMap<String, Value> {
        items(all)
            .iter()
            .filter_map(|item| Some((item["id"].as_str()?.to_owned(), item["key"].clone())))
            .collect()
    };
    let type_keys = keys_of(&options["types"]);
    let key_in = |keys: &HashMap<String, Value>, id: &Value| {
        id.as_str()
            .and_then(|id| keys.get(id))
            .cloned()
            .unwrap_or_default()
    };
    let type_list = |ids: &Value| -> Value { items(ids).iter().map(|id| key_in(&type_keys, id)).collect() };

    let max = if chosen.field.is_some() {
        ONE_FIELD_VALUES
    } else {
        FIELD_VALUES
    } / divisor;
    let fields: Value = items(&options["fields"])
        .iter()
        .filter(|field| chosen.applies(field))
        .map(|field| {
            let values = items(&field["values"]);
            object([
                ("key", field["key"].clone()),
                ("id", field["fieldId"].clone()),
                ("label", field["label"].clone()),
                ("kind", field["kind"].clone()),
                (
                    "types",
                    if field["allTypes"] == true {
                        Value::Null
                    } else {
                        type_list(&field["typeIds"])
                    },
                ),
                ("required_at_creation", required(field, chosen, &type_list)),
                ("unit", field["unit"].clone()),
                ("multiple", flag(field["multiple"] == true)),
                ("calculated", flag(field["calculated"] == true)),
                ("searchable", flag(field["searchable"] == true)),
                ("values", values.iter().take(max).map(value_view).collect()),
                (
                    "values_total",
                    if values.len() > max {
                        json!(values.len())
                    } else {
                        Value::Null
                    },
                ),
            ])
        })
        .collect();
    if chosen.field.is_some() {
        return object([("project", options["project"]["key"].clone()), ("fields", fields)]);
    }

    let types: Value = items(&options["types"])
        .iter()
        .filter(|t| chosen.includes(&t["id"]))
        .map(|t| {
            object([
                ("key", t["key"].clone()),
                ("id", t["id"].clone()),
                ("label", t["label"].clone()),
                ("subtask", flag(t["isSubtask"] == true)),
                ("milestone", flag(t["isMilestone"] == true)),
                ("parents", type_list(&t["parentIds"])),
            ])
        })
        .collect();
    let workflows: Value = items(&options["workflows"])
        .iter()
        .filter(|w| items(&w["typeIds"]).iter().any(|id| chosen.includes(id)))
        .map(|w| {
            let statuses: Value = items(&w["statuses"])
                .iter()
                .map(|s| s["status"].clone())
                .collect();
            let status_keys = keys_of(&statuses);
            object([
                ("types", type_list(&w["typeIds"])),
                (
                    "statuses",
                    items(&w["statuses"])
                        .iter()
                        .map(|s| {
                            object([
                                ("key", s["status"]["key"].clone()),
                                ("label", s["status"]["label"].clone()),
                                ("category", s["status"]["category"].clone()),
                                ("initial", flag(s["isInitial"] == true)),
                            ])
                        })
                        .collect(),
                ),
                (
                    "transitions",
                    items(&w["transitions"])
                        .iter()
                        .map(|t| {
                            object([
                                ("id", t["id"].clone()),
                                ("name", t["name"].clone()),
                                (
                                    "from",
                                    if t["fromStatusId"].is_null() {
                                        json!("*")
                                    } else {
                                        key_in(&status_keys, &t["fromStatusId"])
                                    },
                                ),
                                ("to", key_in(&status_keys, &t["toStatusId"])),
                                ("allowed", t["allowed"].clone()),
                            ])
                        })
                        .collect(),
                ),
            ])
        })
        .collect();
    object([
        (
            "project",
            object([
                ("key", options["project"]["key"].clone()),
                ("name", options["project"]["name"].clone()),
            ]),
        ),
        ("types", types),
        ("workflows", workflows),
        ("fields", fields),
    ])
}

/// Whether a field must be filled to create a ticket: `true` (for the type
/// asked), the types it is required for, or nothing.
fn required(field: &Value, chosen: &Chosen<'_>, type_list: &dyn Fn(&Value) -> Value) -> Value {
    let types: Value = items(&field["rules"])
        .iter()
        .filter(|r| r["mode"] == "required" && r["statusId"].is_null() && chosen.includes(&r["issueTypeId"]))
        .map(|r| r["issueTypeId"].clone())
        .collect();
    if chosen.type_id.is_some() {
        flag(!items(&types).is_empty())
    } else {
        type_list(&types)
    }
}

fn value_view(value: &Value) -> Value {
    object([
        ("id", value["id"].clone()),
        ("label", value["label"].clone()),
        (
            "children",
            items(&value["children"]).iter().map(value_view).collect(),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::compact::size;

    fn options() -> Value {
        json!({
            "project": {"id": "p", "key": "PLAT", "name": "Identity platform"},
            "types": [
                {"id": "t1", "key": "story", "label": "Story", "icon": "bookmark", "color": "story", "isSubtask": false, "isMilestone": false, "parentIds": []},
                {"id": "t2", "key": "subtask", "label": "Sub-task", "icon": "task", "color": "task", "isSubtask": true, "isMilestone": false, "parentIds": ["t1"]},
            ],
            "workflows": [
                {"id": "w1", "key": "software", "typeIds": ["t1"],
                 "statuses": [
                    {"isInitial": true, "status": {"id": "s1", "key": "todo", "label": "To do", "category": "todo"}},
                    {"isInitial": false, "status": {"id": "s2", "key": "done", "label": "Done", "category": "done"}}],
                 "transitions": [
                    {"id": "x1", "name": "Finish", "fromStatusId": "s1", "toStatusId": "s2", "allowed": true},
                    {"id": "x2", "name": "Reopen", "fromStatusId": null, "toStatusId": "s1", "allowed": false}]},
                {"id": "w2", "key": "simple", "typeIds": ["t2"], "statuses": [], "transitions": []},
            ],
            "fields": [
                {"fieldId": "f1", "key": "application", "label": "Application", "kind": "single_select", "allTypes": false,
                 "typeIds": ["t1"], "rules": [{"issueTypeId": "t1", "statusId": null, "mode": "required"}],
                 "values": [{"id": "v1", "label": "Directory", "children": []}]},
                {"fieldId": "f2", "key": "remaining", "label": "Remaining", "kind": "number", "allTypes": true,
                 "typeIds": [], "rules": [{"issueTypeId": "t1", "statusId": "s2", "mode": "hidden"}], "unit": "hours"},
            ],
        })
    }

    #[test]
    fn the_options_are_told_by_their_stable_keys() {
        assert_eq!(
            view(&options(), &Chosen::default(), 1),
            json!({
                "project": {"key": "PLAT", "name": "Identity platform"},
                "types": [
                    {"key": "story", "id": "t1", "label": "Story"},
                    {"key": "subtask", "id": "t2", "label": "Sub-task", "subtask": true, "parents": ["story"]},
                ],
                "workflows": [
                    {"types": ["story"],
                     "statuses": [{"key": "todo", "label": "To do", "category": "todo", "initial": true},
                                  {"key": "done", "label": "Done", "category": "done"}],
                     "transitions": [{"id": "x1", "name": "Finish", "from": "todo", "to": "done", "allowed": true},
                                     {"id": "x2", "name": "Reopen", "from": "*", "to": "todo", "allowed": false}]},
                    {"types": ["subtask"]},
                ],
                "fields": [
                    {"key": "application", "id": "f1", "label": "Application", "kind": "single_select", "types": ["story"],
                     "required_at_creation": ["story"], "values": [{"id": "v1", "label": "Directory"}]},
                    {"key": "remaining", "id": "f2", "label": "Remaining", "kind": "number", "unit": "hours"},
                ],
            })
        );
    }

    #[test]
    fn one_type_or_one_field_can_be_asked() {
        let options = options();
        let chosen = Chosen::of(&options, Some("subtask"), None).unwrap();
        let answer = view(&options, &chosen, 1);
        assert_eq!(answer["types"].as_array().unwrap().len(), 1);
        assert_eq!(answer["workflows"], json!([{"types": ["subtask"]}]));
        assert_eq!(answer["fields"].as_array().unwrap().len(), 1);
        assert_eq!(answer["fields"][0]["key"], "remaining");

        let chosen = Chosen::of(&options, Some("story"), None).unwrap();
        assert_eq!(
            view(&options, &chosen, 1)["fields"][0]["required_at_creation"],
            true
        );

        let chosen = Chosen::of(&options, None, Some("application")).unwrap();
        let answer = view(&options, &chosen, 1);
        assert_eq!(answer["project"], "PLAT");
        assert_eq!(answer["fields"].as_array().unwrap().len(), 1);
        assert_eq!(answer.get("types"), None);

        let mut calculated = options.clone();
        calculated["fields"][1]["calculated"] = json!(true);
        let answer = view(&calculated, &Chosen::default(), 1);
        assert_eq!(answer["fields"][1]["calculated"], true);

        let error = Chosen::of(&options, Some("Story"), None).err().unwrap();
        assert_eq!(error.0["detail"], "no type `Story`; there are story, subtask");
    }

    #[test]
    fn long_lists_of_values_are_cut_under_the_budget() {
        let mut options = options();
        let values: Vec<Value> = (0..400)
            .map(|i| json!({"id": format!("01933b2e-7c4a-7b9e-8f3d-{i:012}"), "label": format!("Application {i}"), "children": []}))
            .collect();
        let mut field = options["fields"][0].clone();
        field["values"] = json!(values);
        options["fields"] = json!(vec![field; 60]);
        let answer = fit(MAX_RESPONSE_CHARS, |d| view(&options, &Chosen::default(), d));
        assert!(size(&answer) <= MAX_RESPONSE_CHARS, "{}", size(&answer));
        assert_eq!(answer["fields"][0]["values_total"], 400);
        // Alone, the field gives them all.
        options["fields"] = json!([options["fields"][0]]);
        let chosen = Chosen::of(&options, None, Some("application")).unwrap();
        let answer = fit(MAX_RESPONSE_CHARS, |d| view(&options, &chosen, d));
        assert_eq!(answer["fields"][0]["values"].as_array().unwrap().len(), 400);
    }
}
