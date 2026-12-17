//! `assign_resource`: a resource assigned to a ticket over periods
//! (`POST /api/v1/issues/{key}/assignments`). The API checks the load against
//! the capacity; a refused overload comes back as its days, in hours.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::compact::{flag, hours, items, object};
use super::{CallerApi, ToolError, ToolResult, date_argument, key_argument, lookup, write_tool};

pub const NAME: &str = "assign_resource";

/// Most segments of one assignment, as the API takes them.
const MAX_SEGMENTS: usize = 50;
/// Overloaded days listed in an answer.
const LISTED_DAYS: usize = 31;

const DESCRIPTION: &str = "Assign a resource to a ticket over one or more periods, as the user. Ask the \
user to confirm first. Each segment gives its days and one of `hours_per_day`, `percent` (of the resource's \
capacity) or `total_hours` (spread over its working days). The application checks the load against the \
resource's capacity: in blocking mode an overload is refused with the days in excess (`overload`), and only \
members allowed to may `force` it; in warning mode it is written and the days are listed. One assignment per \
resource and ticket, within the ticket's dates. `find_availability` finds who is free first.";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Segment {
    /// First day, `YYYY-MM-DD`.
    start: String,
    /// Last day, included.
    end: String,
    /// Hours on each working day, such as `4` or `3.5`.
    #[serde(default)]
    hours_per_day: Option<f64>,
    /// Share of the resource's capacity each day, 1 to 100.
    #[serde(default)]
    percent: Option<u32>,
    /// Hours over the whole period, spread over its working days.
    #[serde(default)]
    total_hours: Option<f64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    /// Key of the ticket, such as `PLAT-142`.
    key: String,
    /// Name (or part of it) or id of the resource, or `me`.
    resource: String,
    /// The periods, which never share a day: 1 to 50.
    segments: Vec<Segment>,
    /// Pencilled in, not firm (`false` by default).
    #[serde(default)]
    provisional: Option<bool>,
    /// Write it even beyond the capacity, in blocking mode: only for members
    /// allowed to force an overload, and only after the user said so.
    #[serde(default)]
    force: Option<bool>,
}

pub fn tool() -> Tool {
    write_tool::<Arguments>(NAME, "Assign a resource to a ticket", DESCRIPTION)
}

pub async fn call(api: CallerApi<'_>, arguments: Arguments) -> ToolResult {
    let ticket_key = key_argument("key", &arguments.key)?;
    let segments = segments(&arguments.segments)?;
    let resource = lookup::resource(api, &arguments.resource).await?;
    let mut body = json!({"resourceId": resource["id"], "segments": segments});
    if let Some(provisional) = arguments.provisional {
        body["provisional"] = json!(provisional);
    }
    if let Some(force) = arguments.force {
        body["force"] = json!(force);
    }
    let assignment = api
        .create(&format!("/issues/{ticket_key}/assignments"), &body)
        .await
        .map_err(|error| overload(error.with_fields_named(argument_of)))?;
    let overloads = items(&assignment["overloads"]);
    Ok(object([
        ("ticket", json!(ticket_key)),
        ("resource", assignment["resource"]["displayName"].clone()),
        ("resource_id", assignment["resource"]["id"].clone()),
        ("hours", hours(&assignment["loadMinutes"])),
        ("provisional", flag(assignment["provisional"] == true)),
        (
            "segments",
            items(&assignment["segments"])
                .iter()
                .map(|s| {
                    object([
                        ("start", s["start"].clone()),
                        ("end", s["end"].clone()),
                        ("working_days", s["workingDays"].clone()),
                        ("hours", hours(&s["loadMinutes"])),
                    ])
                })
                .collect(),
        ),
        ("overloaded_days", days(overloads)),
        (
            "overloaded_days_total",
            if overloads.len() > LISTED_DAYS {
                json!(overloads.len())
            } else {
                Value::Null
            },
        ),
    ]))
}

/// The segments as the API takes them: a mode and its value, in minutes or
/// percent.
fn segments(given: &[Segment]) -> Result<Vec<Value>, ToolError> {
    if given.is_empty() || given.len() > MAX_SEGMENTS {
        return Err(ToolError::arguments(format!(
            "`segments` holds 1 to {MAX_SEGMENTS} periods"
        )));
    }
    given
        .iter()
        .enumerate()
        .map(|(index, segment)| {
            let name = |field: &str| format!("segments.{index}.{field}");
            let start = date_argument(&name("start"), &segment.start)?;
            let end = date_argument(&name("end"), &segment.end)?;
            let (mode, value) = match (segment.hours_per_day, segment.percent, segment.total_hours) {
                (Some(hours), None, None) => ("hours_per_day", minutes(&name("hours_per_day"), hours, 24.0)?),
                (None, Some(percent), None) if (1..=100).contains(&percent) => ("percentage", percent),
                (None, Some(_), None) => {
                    return Err(ToolError::arguments(format!(
                        "`{}` goes from 1 to 100",
                        name("percent")
                    )));
                }
                (None, None, Some(hours)) => {
                    ("total_effort", minutes(&name("total_hours"), hours, 10_000.0)?)
                }
                _ => {
                    return Err(ToolError::arguments(format!(
                        "`segments.{index}` takes one of `hours_per_day`, `percent` or `total_hours`"
                    )));
                }
            };
            Ok(json!({"start": start.to_string(), "end": end.to_string(), "mode": mode, "value": value}))
        })
        .collect()
}

/// `hours` in whole minutes, more than none and at most `max` hours.
fn minutes(name: &str, hours: f64, max: f64) -> Result<u32, ToolError> {
    if !(hours > 0.0 && hours <= max) {
        return Err(ToolError::arguments(format!(
            "`{name}` is more than 0 and at most {max} hours"
        )));
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Bounded above.
    Ok((hours * 60.0).round().max(1.0) as u32)
}

/// Overloaded days, in hours: planned, the limit (capacity plus tolerance)
/// and the capacity left after absences.
fn days(days: &[Value]) -> Value {
    days.iter()
        .take(LISTED_DAYS)
        .map(|day| {
            object([
                ("date", day["date"].clone()),
                ("planned_hours", hours(&day["plannedMinutes"])),
                ("limit_hours", hours(&day["limitMinutes"])),
                ("capacity_hours", hours(&day["availableMinutes"])),
            ])
        })
        .collect()
}

/// The argument an error of the API names: the resource, a segment.
fn argument_of(path: &str) -> String {
    match path.strip_suffix(".value") {
        _ if path == "resourceId" => "resource".to_owned(),
        Some(segment) => segment.to_owned(),
        None => path.to_owned(),
    }
}

/// A refused overload as the assistant tells the user: the days in excess,
/// and whether the user may force it.
fn overload(error: ToolError) -> ToolError {
    if error.code() != "workload.overload" {
        return error;
    }
    let overload = &error.0["overload"];
    let all = items(&overload["days"]);
    let forceable = overload["forceable"] == true;
    ToolError(object([
        ("code", json!("workload.overload")),
        (
            "detail",
            json!(format!(
                "the resource would be over its capacity on {} day(s): nothing was written. {}",
                all.len(),
                if forceable {
                    "The user may force it (`force: true`) if they say so, or choose other days or someone else."
                } else {
                    "Choose other days, fewer hours, or someone else (`find_availability`)."
                }
            )),
        ),
        ("days", days(all)),
        (
            "days_total",
            if all.len() > LISTED_DAYS {
                json!(all.len())
            } else {
                Value::Null
            },
        ),
        ("forceable", json!(forceable)),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(value: Value) -> Segment {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn each_segment_takes_one_way_of_loading_its_days() {
        let given = [
            segment(json!({"start": "2027-01-11", "end": "2027-01-15", "hours_per_day": 3.5})),
            segment(json!({"start": "2027-01-18", "end": "2027-01-22", "percent": 50})),
            segment(json!({"start": "2027-01-25", "end": "2027-01-29", "total_hours": 12})),
        ];
        assert_eq!(
            segments(&given).unwrap(),
            [
                json!({"start": "2027-01-11", "end": "2027-01-15", "mode": "hours_per_day", "value": 210}),
                json!({"start": "2027-01-18", "end": "2027-01-22", "mode": "percentage", "value": 50}),
                json!({"start": "2027-01-25", "end": "2027-01-29", "mode": "total_effort", "value": 720}),
            ]
        );
    }

    #[test]
    fn a_segment_without_one_valid_load_is_refused() {
        let detail = |value: Value| segments(&[segment(value)]).unwrap_err().0["detail"].clone();
        let days = json!({"start": "2027-01-11", "end": "2027-01-15"});
        let with = |extra: Value| {
            let mut value = days.clone();
            value
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            value
        };
        let one_of = "`segments.0` takes one of `hours_per_day`, `percent` or `total_hours`";
        assert_eq!(detail(days.clone()), one_of);
        assert_eq!(detail(with(json!({"hours_per_day": 2, "percent": 50}))), one_of);
        assert_eq!(
            detail(with(json!({"hours_per_day": 25}))),
            "`segments.0.hours_per_day` is more than 0 and at most 24 hours"
        );
        assert_eq!(
            detail(with(json!({"total_hours": 0}))),
            "`segments.0.total_hours` is more than 0 and at most 10000 hours"
        );
        assert_eq!(
            detail(with(json!({"percent": 0}))),
            "`segments.0.percent` goes from 1 to 100"
        );
        assert_eq!(
            detail(json!({"start": "next monday", "end": "2027-01-15", "percent": 50})),
            "`segments.0.start` is not a date such as 2027-01-11"
        );
        assert_eq!(
            segments(&[]).unwrap_err().0["detail"],
            "`segments` holds 1 to 50 periods"
        );
    }

    #[test]
    fn a_refused_overload_lists_its_days_in_hours() {
        let problem = json!({
            "code": "workload.overload", "detail": "The resource would be overloaded.",
            "overload": {"forceable": false, "days": [
                {"date": "2027-01-13", "plannedMinutes": 480, "availableMinutes": 420, "limitMinutes": 420},
                {"date": "2027-01-14", "plannedMinutes": 510, "availableMinutes": 420, "limitMinutes": 441},
            ]},
        });
        let error = overload(ToolError::of_problem(&problem, None));
        assert_eq!(
            error.0,
            json!({
                "code": "workload.overload",
                "detail": "the resource would be over its capacity on 2 day(s): nothing was written. Choose other \
                           days, fewer hours, or someone else (`find_availability`).",
                "days": [
                    {"date": "2027-01-13", "planned_hours": 8.0, "limit_hours": 7.0, "capacity_hours": 7.0},
                    {"date": "2027-01-14", "planned_hours": 8.5, "limit_hours": 7.35, "capacity_hours": 7.0},
                ],
                "forceable": false,
            })
        );
        assert_eq!(
            (
                argument_of("resourceId"),
                argument_of("segments.1.value"),
                argument_of("segments.0.end")
            ),
            (
                "resource".to_owned(),
                "segments.1".to_owned(),
                "segments.0.end".to_owned()
            )
        );
        let other = ToolError::new("not_found", "no ticket");
        assert_eq!(overload(other.clone()), other);
    }

    #[test]
    fn a_long_overload_lists_a_month_of_days_and_their_count() {
        let days: Vec<Value> = (0..40)
            .map(|i| {
                json!({"date": format!("2027-02-{:02}", i % 28 + 1), "plannedMinutes": 480,
                            "availableMinutes": 420, "limitMinutes": 420})
            })
            .collect();
        let problem = json!({"code": "workload.overload", "overload": {"forceable": true, "days": days}});
        let error = overload(ToolError::of_problem(&problem, None));
        assert_eq!(error.0["days"].as_array().unwrap().len(), LISTED_DAYS);
        assert_eq!(error.0["days_total"], 40);
        assert!(error.0["detail"].as_str().unwrap().contains("`force: true`"));
    }
}
