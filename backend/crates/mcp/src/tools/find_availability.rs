//! `find_availability`: who has free hours or days over a period
//! (`GET /api/v1/workload/availability`).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::compact::{hours, items, object};
use super::get_resource_load::resource_ref;
use super::{CallerApi, ToolResult, date_argument, limit_argument, lookup, page_of, query, read_tool};

pub const NAME: &str = "find_availability";

const DEFAULT_LIMIT: u32 = 20;
const MAX_LIMIT: u32 = 50;

const DESCRIPTION: &str = "Find the resources with free time over a period of at most 92 days, in the whole \
organization or in a `team`, most free time first. Ask for `min_hours` free hours, or for `min_days` working \
days entirely free (not necessarily in a row), not both; without them, every active resource comes with its \
free time. Use it to answer \"who has 3 free days next week in the Platform team?\".

`free_hours` is the capacity (absences, public holidays and closures deducted) less the planned load, day by \
day; `free_days` counts the days with nothing planned, out of `working_days`. `generic` resources are not \
people but profiles, such as `Rust developer`. To see on which days someone is busy, use `get_resource_load`.";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    /// First day, such as `2027-01-11`.
    from: String,
    /// Last day, included: at most 92 days.
    to: String,
    /// Only the members of this team: its name or its id.
    #[serde(default)]
    team: Option<String>,
    /// At least these free hours over the period, from 1 to 2000. Not with
    /// `min_days`.
    #[serde(default)]
    #[schemars(range(min = 1, max = 2000))]
    min_hours: Option<u32>,
    /// At least this many working days entirely free, from 1 to 92. Not with
    /// `min_hours`.
    #[serde(default)]
    #[schemars(range(min = 1, max = 92))]
    min_days: Option<u32>,
    /// Provisional assignments take free time (`true` by default).
    #[serde(default)]
    include_provisional: Option<bool>,
    /// Resources per page, from 1 to 50 (20 by default).
    #[serde(default)]
    #[schemars(range(min = 1, max = 50))]
    limit: Option<u32>,
    /// `next_offset` of the previous page, for the same search.
    #[serde(default)]
    offset: Option<u32>,
}

pub fn tool() -> Tool {
    read_tool::<Arguments>(NAME, "Find who is available", DESCRIPTION)
}

pub async fn call(api: CallerApi<'_>, arguments: Arguments) -> ToolResult {
    let limit = limit_argument("limit", arguments.limit, DEFAULT_LIMIT, 1..=MAX_LIMIT)?;
    date_argument("from", &arguments.from)?;
    date_argument("to", &arguments.to)?;
    let team = match &arguments.team {
        Some(team) => Some(lookup::team(api, team).await?),
        None => None,
    };
    let provisional = arguments.include_provisional.unwrap_or(true).to_string();
    let min_hours = arguments.min_hours.map(|n| n.to_string());
    let min_days = arguments.min_days.map(|n| n.to_string());
    let mut search = vec![
        ("from", arguments.from.trim()),
        ("to", arguments.to.trim()),
        ("includeProvisional", provisional.as_str()),
    ];
    for (name, value) in [
        ("teamId", team.as_ref().and_then(|team| team["id"].as_str())),
        ("minHours", min_hours.as_deref()),
        ("minDays", min_days.as_deref()),
    ] {
        if let Some(value) = value {
            search.push((name, value));
        }
    }
    let found = api
        .get(&format!("/workload/availability{}", query(&search)))
        .await?;
    Ok(page(&found, arguments.offset.unwrap_or(0), limit))
}

/// A page of the resources found, as the assistant reads it.
fn page(found: &Value, offset: u32, limit: u32) -> Value {
    let resources = items(&found["items"]);
    let (shown, next_offset) = page_of(resources, offset, limit);
    let mut page = object([
        ("total", json!(resources.len())),
        ("next_offset", json!(next_offset)),
    ]);
    // Even empty: nobody is free enough.
    page["resources"] = shown
        .iter()
        .map(|item| {
            let mut resource = resource_ref(&item["resource"]);
            for (name, value) in [
                ("free_hours", hours(&item["freeMinutes"])),
                ("free_days", item["freeDays"].clone()),
                ("working_days", item["workingDays"].clone()),
                ("capacity_hours", hours(&item["capacityMinutes"])),
                ("load_hours", hours(&item["loadMinutes"])),
            ] {
                resource[name] = value;
            }
            resource
        })
        .collect();
    page
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::MAX_RESPONSE_CHARS;
    use crate::tools::compact::size;

    fn found(name: &str) -> Value {
        json!({
            "resource": {"id": "01933b2e-7c4a-7b9e-8f3d-2a6c5e1f0b9a", "kind": "person", "displayName": name,
                         "jobTitle": name, "linked": true},
            "freeMinutes": 1260, "freeDays": 2, "capacityMinutes": 2100, "loadMinutes": 850, "workingDays": 5,
        })
    }

    #[test]
    fn the_resources_come_with_their_free_time() {
        let answer = json!({"from": "2027-01-11", "to": "2027-01-15", "includeProvisional": true,
                            "items": [found("Camille"), found("Nathan"), found("Lucas")]});
        let first = page(&answer, 0, 2);
        assert_eq!((&first["total"], &first["next_offset"]), (&json!(3), &json!(2)));
        assert_eq!(
            first["resources"][0],
            json!({"name": "Camille", "id": "01933b2e-7c4a-7b9e-8f3d-2a6c5e1f0b9a", "job_title": "Camille",
                   "free_hours": 21.0, "free_days": 2, "working_days": 5, "capacity_hours": 35.0,
                   "load_hours": 14.17})
        );
        let last = page(&answer, 2, 2);
        assert_eq!(last["resources"][0]["name"], "Lucas");
        assert_eq!(last.get("next_offset"), None);
        assert_eq!(
            page(&json!({"items": []}), 0, 20),
            json!({"total": 0, "resources": []})
        );
    }

    #[test]
    fn the_largest_page_stays_under_the_budget() {
        let answer = json!({"items": vec![found(&"é\"".repeat(100)); 1_000]});
        let size = size(&page(&answer, 0, MAX_LIMIT));
        assert!(size <= MAX_RESPONSE_CHARS, "{size}");
    }
}
