//! `browse_hierarchy`: one level of the portfolios, programs and projects
//! with their aggregates (`GET /api/v1/hierarchy`).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::compact::{cut, flag, hours, items, object, text};
use super::{CallerApi, ToolResult, limit_argument, lookup, page_of, query, read_tool};

pub const NAME: &str = "browse_hierarchy";

const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 50;
const NAME_CHARS: usize = 80;
/// The description and the objectives of the node browsed.
const TEXT_CHARS: usize = 800;
/// Owners shown for a node, and the length of their names.
const OWNERS: usize = 3;
const OWNER_CHARS: usize = 40;

const DESCRIPTION: &str = "Browse the portfolios, programs and projects the user may see, one level at a \
time. Without `node`: the top of the hierarchy. With the key of a node, such as `PORTF-HR` or `PLAT`: that \
node and its `children`. Use it to see how a portfolio, a program or a project is doing, and to find the \
keys that other tools take.

Each node has a `type` (portfolio, program, project), a `health` (on_track, at_risk, off_track), \
`has_children` when there is a level below, and an `aggregate` over its distinct projects, at any depth: \
`load_hours` planned, `capacity_hours`, `capacity_used_percent`, `progress_percent` (tickets done), \
`open_tickets`, and `late_tickets` (open past their due date). `confidential_projects` counts those that are \
confidential. A child with `confidential: true` is a project the user has no access to: only its load is \
known, say no more about it. For the tickets of a node, use `search_tickets` with `project = PLAT` or \
`project IN descendantsOf(\"PORTF-HR\")`.";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    /// Key (or id) of a portfolio, program or project, such as `PORTF-HR`.
    /// Left out: the top of the hierarchy.
    #[serde(default)]
    node: Option<String>,
    /// Children per page, from 1 to 50 (50 by default).
    #[serde(default)]
    #[schemars(range(min = 1, max = 50))]
    limit: Option<u32>,
    /// `next_offset` of the previous page, for the same node.
    #[serde(default)]
    offset: Option<u32>,
}

pub fn tool() -> Tool {
    read_tool::<Arguments>(NAME, "Browse the hierarchy", DESCRIPTION)
}

pub async fn call(api: CallerApi<'_>, arguments: Arguments) -> ToolResult {
    let limit = limit_argument("limit", arguments.limit, DEFAULT_LIMIT, 1..=MAX_LIMIT)?;
    let offset = arguments.offset.unwrap_or(0);
    let Some(node) = arguments.node else {
        return Ok(level(None, &api.get("/hierarchy").await?, offset, limit));
    };
    let node = lookup::node(api, &node).await?;
    let id = node["id"].as_str().unwrap_or_default();
    let children = api.get(&format!("/hierarchy{}", query(&[("under", id)]))).await?;
    let aggregate = api.get(&format!("/nodes/{id}/aggregate")).await?;
    Ok(level(Some((&node, &aggregate)), &children, offset, limit))
}

/// A page of the `children` of `node` (with its aggregate; none: at the
/// top), as the assistant reads it.
fn level(node: Option<(&Value, &Value)>, children: &Value, offset: u32, limit: u32) -> Value {
    let children = items(children);
    let (page, next_offset) = page_of(children, offset, limit);
    let mut level = object([
        (
            "node",
            node.map_or(Value::Null, |(node, aggregate)| browsed(node, aggregate)),
        ),
        ("children_total", json!(children.len())),
        ("next_offset", json!(next_offset)),
    ]);
    // Even empty: there is nothing below.
    level["children"] = page.iter().map(child).collect();
    level
}

/// The node browsed.
fn browsed(node: &Value, aggregate: &Value) -> Value {
    object([
        ("key", node["key"].clone()),
        ("id", node["id"].clone()),
        ("type", node["type"].clone()),
        ("name", text(&node["name"], NAME_CHARS)),
        ("archived", flag(node["archived"] == true)),
        ("health", node["health"].clone()),
        ("start", node["startDate"].clone()),
        ("end", node["endDate"].clone()),
        ("owners", owners(node)),
        ("description", text(&node["description"], TEXT_CHARS)),
        ("objectives", text(&node["objectives"], TEXT_CHARS)),
        ("aggregate", aggregate_view(aggregate)),
    ])
}

fn child(row: &Value) -> Value {
    // The weighting of the link, when it is not whole.
    let weight = match &row["weightPercent"] {
        weight if *weight == 100 => Value::Null,
        weight => weight.clone(),
    };
    if row["veiled"] == true {
        return object([
            ("confidential", json!(true)),
            ("type", row["type"].clone()),
            ("weight_percent", weight),
            ("load_hours", hours(&row["plannedMinutes"])),
        ]);
    }
    object([
        ("key", row["key"].clone()),
        ("id", row["id"].clone()),
        ("type", row["type"].clone()),
        ("name", text(&row["name"], NAME_CHARS)),
        ("health", row["health"].clone()),
        ("owners", owners(row)),
        ("weight_percent", weight),
        ("has_children", flag(row["hasChildren"] == true)),
        ("aggregate", aggregate_view(&row["aggregate"])),
    ])
}

fn owners(node: &Value) -> Value {
    items(&node["owners"])
        .iter()
        .take(OWNERS)
        .filter_map(|owner| owner["displayName"].as_str())
        .map(|name| json!(cut(name, OWNER_CHARS)))
        .collect()
}

fn aggregate_view(aggregate: &Value) -> Value {
    let unless_none = |value: &Value| {
        if *value == 0 { Value::Null } else { value.clone() }
    };
    object([
        ("projects", aggregate["projects"].clone()),
        (
            "confidential_projects",
            unless_none(&aggregate["confidentialProjects"]),
        ),
        ("load_hours", hours(&aggregate["plannedMinutes"])),
        ("capacity_hours", hours(&aggregate["capacityMinutes"])),
        ("capacity_used_percent", aggregate["capacityUsedPercent"].clone()),
        ("progress_percent", aggregate["progressPercent"].clone()),
        ("open_tickets", aggregate["openTickets"].clone()),
        ("late_tickets", aggregate["lateTickets"].clone()),
        (
            "confidential_open_tickets",
            unless_none(&aggregate["confidentialOpenTickets"]),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::MAX_RESPONSE_CHARS;
    use crate::tools::compact::size;

    const ID: &str = "01933b2e-7c4a-7b9e-8f3d-2a6c5e1f0b9a";

    fn aggregate() -> Value {
        json!({"projects": 6, "confidentialProjects": 1, "plannedMinutes": 212_430, "capacityMinutes": 246_900,
               "capacityUsedPercent": 86, "openTickets": 276, "lateTickets": 17, "progressPercent": 46,
               "confidentialOpenTickets": 38})
    }

    fn program(name: &str) -> Value {
        json!({
            "id": ID, "type": "program", "name": name, "key": "MOD", "health": "at_risk",
            "owners": [{"accountId": ID, "displayName": "Camille Martin"}], "weightPercent": 100,
            "otherParents": [], "hasChildren": true, "aggregate": aggregate(),
        })
    }

    #[test]
    fn a_level_gives_the_node_and_its_children_with_their_aggregates() {
        let node = json!({"id": ID, "type": "portfolio", "name": "Digital", "key": "DIGITAL", "health": "on_track",
                          "archived": false, "confidential": false, "description": "Everything digital",
                          "objectives": "", "owners": [], "parents": [], "startDate": "2026-09-01",
                          "endDate": null, "version": 3});
        let veiled = json!({"veiled": true, "id": "opaque", "type": "project", "weightPercent": 50,
                            "plannedMinutes": 36_000});
        let mut empty = aggregate();
        for (name, value) in [
            ("confidentialProjects", json!(0)),
            ("confidentialOpenTickets", json!(0)),
            ("lateTickets", json!(0)),
            ("progressPercent", Value::Null),
        ] {
            empty[name] = value;
        }
        let shown = json!({"projects": 6, "confidential_projects": 1, "load_hours": 3540.5, "capacity_hours": 4115.0,
                           "capacity_used_percent": 86, "progress_percent": 46, "open_tickets": 276,
                           "late_tickets": 17, "confidential_open_tickets": 38});
        assert_eq!(
            level(
                Some((&node, &empty)),
                &json!([program("Modernization"), veiled]),
                0,
                50
            ),
            json!({
                "node": {"key": "DIGITAL", "id": ID, "type": "portfolio", "name": "Digital", "health": "on_track",
                         "start": "2026-09-01", "description": "Everything digital",
                         "aggregate": {"projects": 6, "load_hours": 3540.5, "capacity_hours": 4115.0,
                                       "capacity_used_percent": 86, "open_tickets": 276, "late_tickets": 0}},
                "children_total": 2,
                "children": [
                    {"key": "MOD", "id": ID, "type": "program", "name": "Modernization", "health": "at_risk",
                     "owners": ["Camille Martin"], "has_children": true, "aggregate": shown},
                    // Neither a name nor an id, which would be of no use.
                    {"confidential": true, "type": "project", "weight_percent": 50, "load_hours": 600.0},
                ],
            })
        );
    }

    #[test]
    fn a_level_is_read_page_after_page() {
        let rows: Value = (0..5).map(|i| program(&format!("Program {i}"))).collect();
        let first = level(None, &rows, 0, 2);
        assert_eq!(first.get("node"), None);
        assert_eq!(
            (&first["children_total"], &first["next_offset"]),
            (&json!(5), &json!(2))
        );
        let last = level(None, &rows, 4, 2);
        assert_eq!(last["children"].as_array().unwrap().len(), 1);
        assert_eq!(last.get("next_offset"), None);
        assert_eq!(
            level(None, &json!([]), 0, 2),
            json!({"children_total": 0, "children": []})
        );
    }

    #[test]
    fn the_largest_level_stays_under_the_budget() {
        let mut row = program(&"é\"".repeat(100));
        row["key"] = json!("K".repeat(20));
        row["weightPercent"] = json!(33);
        let owner = json!({"accountId": ID, "displayName": "é\"".repeat(100)});
        row["owners"] = json!(vec![owner; 20]);
        let mut node = row.clone();
        node["description"] = json!("\"".repeat(10_000));
        node["objectives"] = json!("\"".repeat(10_000));
        let rows = json!(vec![row; 1_000]);
        let size = size(&level(Some((&node, &aggregate())), &rows, 0, MAX_LIMIT));
        assert!(size <= MAX_RESPONSE_CHARS, "{size}");
    }
}
