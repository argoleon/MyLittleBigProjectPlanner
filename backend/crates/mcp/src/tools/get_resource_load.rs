//! `get_resource_load`: the load and capacity of a resource or a team, per
//! day, week or month (`GET /api/v1/workload/heatmap`).

use domain::dates::Date;
use domain::workload::{self, periods};
use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::compact::{flag, hours_of, items, object, text};
use super::{CallerApi, ToolError, ToolResult, date_argument, lookup, page_of, query, read_tool};

pub const NAME: &str = "get_resource_load";

/// Days shown one by one when the scale is left out; a longer period is
/// summed by week, then by month.
const DAYS: i32 = 31;
/// Members of a team per page.
const MEMBERS: u32 = 50;
const NAME_CHARS: usize = 80;

const DESCRIPTION: &str = "Read the planned load and the capacity of a resource (a person, or a generic \
resource such as `Rust developer`) or of a team over a period. Give either `resource` or `team`. Use it to \
answer \"how busy is Camille in January?\"; to find who is free, use `find_availability`.

Returns the `total` and the `periods`: one per day up to 31 days, else per week from Monday, or per month \
beyond a year, unless `scale` says otherwise. Weeks and months are whole, even beyond `from` and `to`. Hours: \
`load_hours` planned; `capacity_hours`, public holidays and absences deducted (`absence_hours`); \
`provisional_hours` and `hidden_hours` are parts of the load: provisional assignments, and work on tickets the \
user may not see, to call busy time and nothing more. `overloaded` is beyond the capacity and the tolerance of \
the organization. Days without capacity nor load, such as weekends, are left out. For a team, `periods` add up \
its members, `overloaded_members` counts those overloaded, and `members` gives the total of each.";

/// The span of a period.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars", inline)]
#[serde(rename_all = "snake_case")]
pub enum Scale {
    Day,
    Week,
    Month,
}

impl Scale {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }

    /// The finest scale that keeps the answer short from `from` to `to`.
    fn fitting(from: Date, to: Date) -> Self {
        let days = to.days_since(from).saturating_add(1);
        let weeks = workload::Scale::Week;
        let most = i32::try_from(weeks.max_periods()).unwrap_or(i32::MAX);
        if days <= DAYS {
            Self::Day
        } else if days <= most * 7 && periods(weeks, from, to).len() <= weeks.max_periods() {
            Self::Week
        } else {
            Self::Month
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    /// A resource: its name or part of it, its id, or `me` for the user's
    /// own. Not with `team`.
    #[serde(default)]
    resource: Option<String>,
    /// A team: its name or its id. Not with `resource`.
    #[serde(default)]
    team: Option<String>,
    /// First day, such as `2027-01-11`.
    from: String,
    /// Last day, included. At most 92 days by day, 53 weeks by week, 24
    /// months by month.
    to: String,
    /// `day`, `week` or `month`. Left out: by day up to 31 days, else by
    /// week, or by month beyond a year.
    #[serde(default)]
    scale: Option<Scale>,
    /// Count the provisional assignments in the load (`true` by default).
    #[serde(default)]
    include_provisional: Option<bool>,
    /// For a team: `next_offset` of the previous page of its members.
    #[serde(default)]
    offset: Option<u32>,
}

pub fn tool() -> Tool {
    read_tool::<Arguments>(NAME, "Read the load of a resource or a team", DESCRIPTION)
}

pub async fn call(api: CallerApi<'_>, arguments: Arguments) -> ToolResult {
    let from = date_argument("from", &arguments.from)?;
    let to = date_argument("to", &arguments.to)?;
    let scale = arguments.scale.unwrap_or_else(|| Scale::fitting(from, to));
    let (filter, whose) = match (&arguments.resource, &arguments.team) {
        (Some(resource), None) => ("resourceId", lookup::resource(api, resource).await?),
        (None, Some(team)) => ("teamId", lookup::team(api, team).await?),
        _ => return Err(ToolError::arguments("give either `resource` or `team`")),
    };
    let provisional = arguments.include_provisional.unwrap_or(true).to_string();
    let heatmap = api
        .get(&format!(
            "/workload/heatmap{}",
            query(&[
                ("scale", scale.as_str()),
                ("from", arguments.from.trim()),
                ("to", arguments.to.trim()),
                (filter, whose["id"].as_str().unwrap_or_default()),
                ("includeProvisional", &provisional),
            ])
        ))
        .await?;
    if filter == "teamId" {
        return Ok(team_view(&whose, &heatmap, arguments.offset.unwrap_or(0)));
    }
    let [row] = items(&heatmap["rows"]) else {
        return Err(ToolError::new(
            "resource_inactive",
            "this resource is not active: it has no load nor capacity",
        ));
    };
    Ok(resource_view(row, &heatmap))
}

/// Minutes over one or several periods of one or several resources.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Sums {
    load: u64,
    provisional: u64,
    hidden: u64,
    capacity: u64,
    scheduled: u64,
}

impl Sums {
    /// Those of `row`, a resource of the heatmap, in its column `column`.
    fn of(row: &Value, column: usize) -> Self {
        let at = |series: &str| row[series][column].as_u64().unwrap_or(0);
        Self {
            load: at("load"),
            provisional: at("provisional"),
            hidden: at("hidden"),
            capacity: at("capacity"),
            scheduled: at("scheduled"),
        }
    }

    const fn plus(self, other: Self) -> Self {
        Self {
            load: self.load + other.load,
            provisional: self.provisional + other.provisional,
            hidden: self.hidden + other.hidden,
            capacity: self.capacity + other.capacity,
            scheduled: self.scheduled + other.scheduled,
        }
    }

    /// Beyond the capacity and the tolerance, as the heatmap shows it.
    const fn overloaded(self, tolerance_percent: u64) -> bool {
        self.load > self.capacity * (100 + tolerance_percent) / 100
    }

    /// No work possible, and none planned.
    const fn is_idle(self) -> bool {
        self.load == 0 && self.scheduled == 0
    }

    fn view(self) -> [(&'static str, Value); 6] {
        let unless_none = |minutes: u64| {
            if minutes == 0 {
                Value::Null
            } else {
                hours_of(minutes)
            }
        };
        [
            ("load_hours", hours_of(self.load)),
            ("capacity_hours", hours_of(self.capacity)),
            (
                "used_percent",
                json!((self.load * 100 + self.capacity / 2).checked_div(self.capacity)),
            ),
            ("provisional_hours", unless_none(self.provisional)),
            ("hidden_hours", unless_none(self.hidden)),
            (
                "absence_hours",
                unless_none(self.scheduled.saturating_sub(self.capacity)),
            ),
        ]
    }
}

/// `entries`, then the figures of `sums`.
fn with_sums(entries: Vec<(&'static str, Value)>, sums: Sums) -> Value {
    let mut view = object(sums.view());
    let mut all = serde_json::Map::new();
    for (name, value) in entries {
        if !value.is_null() {
            all.insert(name.to_owned(), value);
        }
    }
    if let Value::Object(figures) = &mut view {
        all.append(figures);
    }
    Value::Object(all)
}

/// When the column `column` of `heatmap` is: its date, or its bounds.
fn when(heatmap: &Value, column: usize) -> Vec<(&'static str, Value)> {
    let period = &heatmap["periods"][column];
    if heatmap["scale"] == "day" {
        vec![("date", period["start"].clone())]
    } else {
        vec![("from", period["start"].clone()), ("to", period["end"].clone())]
    }
}

fn columns(heatmap: &Value) -> std::ops::Range<usize> {
    0..items(&heatmap["periods"]).len()
}

fn total_of(row: &Value, heatmap: &Value) -> Sums {
    columns(heatmap).fold(Sums::default(), |sum, column| sum.plus(Sums::of(row, column)))
}

fn resource_view(row: &Value, heatmap: &Value) -> Value {
    let tolerance = heatmap["tolerancePercent"].as_u64().unwrap_or(0);
    let periods: Value = columns(heatmap)
        .filter_map(|column| {
            let sums = Sums::of(row, column);
            let mut entries = when(heatmap, column);
            entries.push(("overloaded", flag(sums.overloaded(tolerance))));
            (!sums.is_idle()).then(|| with_sums(entries, sums))
        })
        .collect();
    let mut view = object([
        ("resource", resource_ref(&row["resource"])),
        ("scale", heatmap["scale"].clone()),
        ("tolerance_percent", json!(tolerance)),
        ("total", object(total_of(row, heatmap).view())),
    ]);
    view["periods"] = periods;
    view
}

fn team_view(team: &Value, heatmap: &Value, offset: u32) -> Value {
    let tolerance = heatmap["tolerancePercent"].as_u64().unwrap_or(0);
    let rows = items(&heatmap["rows"]);
    let overloaded = |row: &Value, column: usize| Sums::of(row, column).overloaded(tolerance);
    let unless_none = |count: usize| if count == 0 { Value::Null } else { json!(count) };

    let mut total = Sums::default();
    let mut periods = Vec::new();
    for column in columns(heatmap) {
        let sums = rows
            .iter()
            .fold(Sums::default(), |sum, row| sum.plus(Sums::of(row, column)));
        total = total.plus(sums);
        if !sums.is_idle() {
            let over = rows.iter().filter(|row| overloaded(row, column)).count();
            let mut entries = when(heatmap, column);
            entries.push(("overloaded_members", unless_none(over)));
            periods.push(with_sums(entries, sums));
        }
    }
    let (page, next_offset) = page_of(rows, offset, MEMBERS);
    let members: Value = page
        .iter()
        .map(|row| {
            let over = columns(heatmap).filter(|c| overloaded(row, *c)).count();
            let entries = vec![
                ("name", text(&row["resource"]["displayName"], NAME_CHARS)),
                ("id", row["resource"]["id"].clone()),
                ("overloaded_periods", unless_none(over)),
            ];
            with_sums(entries, total_of(row, heatmap))
        })
        .collect();
    let mut view = object([
        (
            "team",
            object([
                ("name", text(&team["name"], NAME_CHARS)),
                ("id", team["id"].clone()),
            ]),
        ),
        ("scale", heatmap["scale"].clone()),
        ("tolerance_percent", json!(tolerance)),
        ("total", object(total.view())),
        ("members_total", json!(rows.len())),
        ("next_offset", json!(next_offset)),
    ]);
    view["periods"] = json!(periods);
    view["members"] = members;
    view
}

/// A resource, as the tools on workload name it.
pub fn resource_ref(resource: &Value) -> Value {
    object([
        ("name", text(&resource["displayName"], NAME_CHARS)),
        ("id", resource["id"].clone()),
        ("job_title", text(&resource["jobTitle"], NAME_CHARS)),
        ("generic", flag(resource["kind"] == "generic")),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::MAX_RESPONSE_CHARS;
    use crate::tools::compact::size;

    const ID: &str = "01933b2e-7c4a-7b9e-8f3d-2a6c5e1f0b9a";

    fn date(text: &str) -> Date {
        Date::parse(text).unwrap()
    }

    /// Friday to Monday: Camille overloaded on Friday, absent half of
    /// Monday; Nathan provisional on Friday.
    fn heatmap() -> Value {
        json!({
            "scale": "day",
            "periods": [
                {"start": "2027-01-15", "end": "2027-01-15"}, {"start": "2027-01-16", "end": "2027-01-16"},
                {"start": "2027-01-17", "end": "2027-01-17"}, {"start": "2027-01-18", "end": "2027-01-18"}],
            "rows": [
                {"resource": {"id": "r1", "kind": "person", "displayName": "Camille Martin", "jobTitle": "Architect", "linked": true},
                 "load": [480, 0, 0, 210], "provisional": [0, 0, 0, 0], "hidden": [60, 0, 0, 0],
                 "capacity": [420, 0, 0, 210], "scheduled": [420, 0, 0, 420]},
                {"resource": {"id": "r2", "kind": "generic", "displayName": "Rust developer", "linked": false},
                 "load": [210, 0, 0, 0], "provisional": [210, 0, 0, 0], "hidden": [0, 0, 0, 0],
                 "capacity": [420, 0, 0, 420], "scheduled": [420, 0, 0, 420]},
            ],
            "tolerancePercent": 10,
            "includeProvisional": true,
        })
    }

    #[test]
    fn a_long_period_is_summed_by_week_then_by_month() {
        for (from, to, scale) in [
            ("2027-01-11", "2027-01-11", Scale::Day),
            ("2027-01-01", "2027-01-31", Scale::Day),
            ("2027-01-01", "2027-02-01", Scale::Week),
            ("2027-01-01", "2027-12-31", Scale::Week),
            // 371 days from a Monday: 53 weeks; a day later, one more.
            ("2027-01-04", "2028-01-09", Scale::Week),
            ("2027-01-04", "2028-01-10", Scale::Month),
            // As many days over 54 weeks.
            ("2027-01-05", "2028-01-10", Scale::Month),
            ("2027-01-01", "9999-12-31", Scale::Month),
            // The API says what is wrong.
            ("2027-01-11", "2027-01-10", Scale::Day),
        ] {
            assert_eq!(Scale::fitting(date(from), date(to)), scale, "{from} {to}");
        }
    }

    #[test]
    fn a_resource_has_its_load_day_by_day() {
        let heatmap = heatmap();
        assert_eq!(
            resource_view(&heatmap["rows"][0], &heatmap),
            json!({
                "resource": {"name": "Camille Martin", "id": "r1", "job_title": "Architect"},
                "scale": "day",
                "tolerance_percent": 10,
                "total": {"load_hours": 11.5, "capacity_hours": 10.5, "used_percent": 110, "hidden_hours": 1.0,
                          "absence_hours": 3.5},
                // The weekend is left out.
                "periods": [
                    {"date": "2027-01-15", "overloaded": true, "load_hours": 8.0, "capacity_hours": 7.0,
                     "used_percent": 114, "hidden_hours": 1.0},
                    {"date": "2027-01-18", "load_hours": 3.5, "capacity_hours": 3.5, "used_percent": 100,
                     "absence_hours": 3.5},
                ],
            })
        );
    }

    #[test]
    fn a_team_adds_up_its_members() {
        let team = json!({"id": "t1", "name": "Platform"});
        assert_eq!(
            team_view(&team, &heatmap(), 0),
            json!({
                "team": {"name": "Platform", "id": "t1"},
                "scale": "day",
                "tolerance_percent": 10,
                "total": {"load_hours": 15.0, "capacity_hours": 24.5, "used_percent": 61, "provisional_hours": 3.5,
                          "hidden_hours": 1.0, "absence_hours": 3.5},
                "periods": [
                    {"date": "2027-01-15", "overloaded_members": 1, "load_hours": 11.5, "capacity_hours": 14.0,
                     "used_percent": 82, "provisional_hours": 3.5, "hidden_hours": 1.0},
                    {"date": "2027-01-18", "load_hours": 3.5, "capacity_hours": 10.5, "used_percent": 33,
                     "absence_hours": 3.5},
                ],
                "members_total": 2,
                "members": [
                    {"name": "Camille Martin", "id": "r1", "overloaded_periods": 1, "load_hours": 11.5,
                     "capacity_hours": 10.5, "used_percent": 110, "hidden_hours": 1.0, "absence_hours": 3.5},
                    {"name": "Rust developer", "id": "r2", "load_hours": 3.5, "capacity_hours": 14.0,
                     "used_percent": 25, "provisional_hours": 3.5},
                ],
            })
        );
        // Nobody in the team.
        let mut nobody = heatmap();
        nobody["rows"] = json!([]);
        let view = team_view(&team, &nobody, 0);
        assert_eq!(
            (&view["members_total"], &view["periods"]),
            (&json!(0), &json!([]))
        );
    }

    #[test]
    fn load_without_capacity_is_an_overload() {
        let sums = |load, capacity| Sums {
            load,
            capacity,
            ..Sums::default()
        };
        assert!(sums(60, 0).overloaded(10));
        assert!(!sums(0, 0).overloaded(10));
        // 7 h and 10%: 7 h 42.
        assert!(!sums(462, 420).overloaded(10));
        assert!(sums(463, 420).overloaded(10));
    }

    #[test]
    fn the_largest_team_stays_under_the_budget() {
        let row = json!({
            "resource": {"id": ID, "kind": "person", "displayName": "é\"".repeat(100), "linked": true},
            "load": vec![1001; 92], "provisional": vec![101; 92], "hidden": vec![103; 92],
            "capacity": vec![401; 92], "scheduled": vec![421; 92],
        });
        let heatmap = json!({
            "scale": "week",
            "periods": vec![json!({"start": "2027-01-15", "end": "2027-01-15"}); 92],
            "rows": vec![row; 500],
            "tolerancePercent": 0,
        });
        let view = team_view(&json!({"id": ID, "name": "é".repeat(200)}), &heatmap, 0);
        assert_eq!(
            (&view["members_total"], &view["next_offset"]),
            (&json!(500), &json!(50))
        );
        assert!(size(&view) <= MAX_RESPONSE_CHARS, "{}", size(&view));
    }
}
