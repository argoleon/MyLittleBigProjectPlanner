//! `search_tickets`: a page of the tickets a query finds
//! (`POST /api/v1/search`).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::compact::{flag, items, object, text};
use super::{CallerApi, ToolResult, limit_argument, read_tool};

pub const NAME: &str = "search_tickets";

const DEFAULT_LIMIT: u32 = 20;
const MAX_LIMIT: u32 = 50;
/// Longest name of a person kept.
const NAME_CHARS: usize = 80;
/// Longest summary kept: whole in most cases (the API takes 255).
const SUMMARY_CHARS: usize = 200;

const DESCRIPTION: &str = "Search the tickets the user may see, with a query language inspired by JQL. \
Returns a compact page of tickets, `total` on the first page, and `next_cursor` when there are more.

Examples: `assignee = currentUser() AND statusCategory != done ORDER BY priority DESC, due ASC`; \
`project = PLAT AND type IN (bug, story) AND text ~ \"login\"`; `due < endOfWeek() AND status = in_progress`; \
`project IN descendantsOf(\"PORTF-HR\") AND updated > -7d`; `sprint IN openSprints()`; `assignee IS EMPTY`.

History of a field: `status WAS in_review` or `status WAS IN (in_review, done)` (now or before), \
`status CHANGED FROM todo TO done BY currentUser() AFTER -7d`, `priority CHANGED DURING (2026-11-01, \
2026-11-30)`; the qualifiers FROM, TO, BY, BEFORE, AFTER and DURING are optional and combine. Links: \
`linkedTo(\"PLAT-12\")`, `linkedTo(\"PLAT-12\", blocks)` (the tickets that block PLAT-12), `hasLink()`, \
`hasLink(blocked_by)`; the kinds are blocks, blocked_by, depends_on, required_by, duplicates, duplicated_by \
and relates_to.

Fields: key, project, type, status, statusCategory (todo, in_progress, done), priority (highest, high, \
medium, low, lowest), assignee, reporter, summary, description, text, created, updated, due, start, parent, \
sprint, fixVersion, late (an occurrence of a recurring task that was missed; tickets past their due date \
are `due < startOfDay() AND statusCategory != done`), and the custom fields of the projects by their key. Types, statuses and fields \
go by their stable key, never by their label: `list_options` gives those of a project. A query that cannot \
run returns the reason and its position, to correct it.";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    /// The query. Empty: every ticket the user may see.
    query: String,
    /// Tickets per page, from 1 to 50 (20 by default).
    #[serde(default)]
    #[schemars(range(min = 1, max = 50))]
    limit: Option<u32>,
    /// `next_cursor` of the previous page, with the same query.
    #[serde(default)]
    cursor: Option<String>,
}

pub fn tool() -> Tool {
    read_tool::<Arguments>(NAME, "Search tickets", DESCRIPTION)
}

pub async fn call(api: CallerApi<'_>, arguments: Arguments) -> ToolResult {
    let limit = limit_argument("limit", arguments.limit, DEFAULT_LIMIT, 1..=MAX_LIMIT)?;
    let mut search = json!({
        "query": arguments.query,
        "limit": limit,
        "fields": ["key", "summary", "type", "status", "priority", "assignee", "startDate", "dueDate",
                   "updatedAt", "late"],
        "expand": ["parent"],
    });
    if let Some(cursor) = arguments.cursor {
        search["cursor"] = json!(cursor);
    }
    Ok(page(&api.post("/search", &search).await?))
}

/// The page as the assistant reads it.
fn page(found: &Value) -> Value {
    let tickets: Vec<Value> = items(&found["items"]).iter().map(ticket).collect();
    let mut page = object([
        ("total", found["total"].clone()),
        ("next_cursor", found["nextCursor"].clone()),
    ]);
    // Even empty: nothing was found.
    page["tickets"] = json!(tickets);
    page
}

fn ticket(found: &Value) -> Value {
    object([
        ("key", found["key"].clone()),
        ("summary", text(&found["summary"], SUMMARY_CHARS)),
        ("type", found["type"]["key"].clone()),
        ("status", found["status"]["key"].clone()),
        ("priority", found["priority"].clone()),
        ("assignee", text(&found["assignee"]["name"], NAME_CHARS)),
        ("start", found["startDate"].clone()),
        ("due", found["dueDate"].clone()),
        ("parent", found["parent"]["key"].clone()),
        ("updated", found["updatedAt"].clone()),
        ("late", flag(found["late"] == true)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::MAX_RESPONSE_CHARS;
    use crate::tools::compact::size;

    fn found(summary: &str) -> Value {
        json!({
            "id": "01933b2e-7c4a-7b9e-8f3d-2a6c5e1f0b9a",
            "key": "PLAT-142",
            "summary": summary,
            "type": {"id": "01933b2e-7c4a-7b9e-8f3d-2a6c5e1f0b9b", "key": "story", "label": "Story", "icon": "bookmark"},
            "status": {"id": "01933b2e-7c4a-7b9e-8f3d-2a6c5e1f0b9c", "key": "in_progress", "label": "In progress", "category": "in_progress"},
            "priority": "high",
            "assignee": {"id": "01933b2e-7c4a-7b9e-8f3d-2a6c5e1f0b9d", "name": "Camille Martin"},
            "startDate": null,
            "dueDate": "2026-12-18",
            "parent": {"id": "01933b2e-7c4a-7b9e-8f3d-2a6c5e1f0b9e", "key": "PLAT-100", "summary": "Identity"},
            "updatedAt": "2026-12-16T08:30:00Z",
            "late": false,
        })
    }

    #[test]
    fn a_ticket_is_kept_in_a_few_keys() {
        let answer = json!({"items": [found("Migrate to OIDC")], "nextCursor": "abc", "total": 38});
        assert_eq!(
            page(&answer),
            json!({
                "total": 38,
                "next_cursor": "abc",
                "tickets": [{
                    "key": "PLAT-142", "summary": "Migrate to OIDC", "type": "story", "status": "in_progress",
                    "priority": "high", "assignee": "Camille Martin", "due": "2026-12-18", "parent": "PLAT-100",
                    "updated": "2026-12-16T08:30:00Z",
                }],
            })
        );
        assert_eq!(
            page(&json!({"items": [], "nextCursor": null, "total": 0})),
            json!({"total": 0, "tickets": []})
        );
    }

    #[test]
    fn the_largest_page_stays_under_the_budget() {
        let mut long = found(&"é\"".repeat(128));
        long["assignee"]["name"] = json!("n".repeat(200));
        let tickets = vec![long; MAX_LIMIT as usize];
        let answer = json!({"items": tickets, "nextCursor": "c".repeat(500), "total": 100_000});
        let size = size(&page(&answer));
        assert!(size <= MAX_RESPONSE_CHARS, "{size}");
    }
}
