//! Recurring tasks (specification §9, L11-US01).
//!
//! A series is the template of a project's occurrences, each a real ticket
//! (created ahead of time from L11-US02 on): a summary, a type, a priority,
//! the duration of an occurrence, its resources, and its recurrence, filled
//! as a simple form (`domain::recurrence`) and stored as the RRULE it
//! generates, with the dates removed one by one and the non-working day
//! policy. The working days are those of the series' first resource, the
//! tenant's calendar without any.
//!
//! Members with `create_ticket` and `assign_resources` on a project (tenant
//! admins always) create its series; whoever sees the project reads them.
//! Any member previews the occurrences of a form before saving it.
//!
//! The capacity of its resources is checked over the series' horizon (its
//! end, 12 months for an endless series; L11-US03, `infra::series_load`):
//! the preview tells the conflicts, and saving follows the tenant's
//! overload policy as an assignment's write does — refused in blocking
//! mode unless forced, saved in warning mode. The future load of a saved
//! series counts in the workload from then on.

use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use domain::dates::Weekday;
use domain::overload::{self as overload_rules, Outcome, Overload, Policy};
use domain::permissions::Permission;
use domain::recurrence::{self as rules, End, Frequency, MonthDay, NonWorkingDay, Occurrence, Rule};
use domain::time_tracking::{DAY_MINUTES, parse_duration};
use domain::validation::FieldError;
use infra::day_capacity::CapacityInputs;
use infra::nodes::Node;
use infra::recurring_series::{self as repo, NewSeries, Series, SeriesResource};
use infra::series_load::{self, Plan, Planned, ResourceConflicts};
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{Date, OffsetDateTime};
use utoipa::{IntoParams, ToSchema};

use crate::assignments::{OverloadModeView, forces};
use crate::etag::etag;
use crate::extract::{AcceptLanguage, ApiJson, ApiPath, ApiQuery};
use crate::issues::{Content, PersonView, PriorityView, ProjectView, StatusView, person, project_view};
use crate::nodes::{ensure_changeable, is_tenant_admin, visible_node};
use crate::permissions;
use crate::problem::{ErrorCode, OverloadDay, OverloadProblem, PROBLEM_JSON, Problem, ProblemBody};
use crate::roles::Language;
use crate::tenant::{AppState, TenantTx};

pub const TAG: &str = "recurring-series";

/// The most resources a series takes.
pub const MAX_RESOURCES: usize = 20;
/// Occurrences previewed by default, and at most.
const PREVIEW_DEFAULT: usize = 10;
const PREVIEW_MAX: usize = 50;
/// Occurrences shown with a series.
const NEXT_OCCURRENCES: usize = 10;
/// How far ahead occurrences are looked for: ten years.
const HORIZON_DAYS: i64 = 3653;
/// Conflicts sent at most, the first by date.
const CONFLICTS_MAX: usize = 100;

/// How often a series repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = SeriesFrequency)]
pub enum FrequencyView {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl From<FrequencyView> for Frequency {
    fn from(view: FrequencyView) -> Self {
        match view {
            FrequencyView::Daily => Self::Daily,
            FrequencyView::Weekly => Self::Weekly,
            FrequencyView::Monthly => Self::Monthly,
            FrequencyView::Yearly => Self::Yearly,
        }
    }
}

impl From<Frequency> for FrequencyView {
    fn from(frequency: Frequency) -> Self {
        match frequency {
            Frequency::Daily => Self::Daily,
            Frequency::Weekly => Self::Weekly,
            Frequency::Monthly => Self::Monthly,
            Frequency::Yearly => Self::Yearly,
        }
    }
}

/// A day of the week, by its RFC 5545 code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = SeriesWeekday)]
pub enum WeekdayView {
    Mo,
    Tu,
    We,
    Th,
    Fr,
    Sa,
    Su,
}

impl From<WeekdayView> for Weekday {
    fn from(view: WeekdayView) -> Self {
        match view {
            WeekdayView::Mo => Self::Monday,
            WeekdayView::Tu => Self::Tuesday,
            WeekdayView::We => Self::Wednesday,
            WeekdayView::Th => Self::Thursday,
            WeekdayView::Fr => Self::Friday,
            WeekdayView::Sa => Self::Saturday,
            WeekdayView::Su => Self::Sunday,
        }
    }
}

impl From<Weekday> for WeekdayView {
    fn from(weekday: Weekday) -> Self {
        match weekday {
            Weekday::Monday => Self::Mo,
            Weekday::Tuesday => Self::Tu,
            Weekday::Wednesday => Self::We,
            Weekday::Thursday => Self::Th,
            Weekday::Friday => Self::Fr,
            Weekday::Saturday => Self::Sa,
            Weekday::Sunday => Self::Su,
        }
    }
}

/// What a non-working day does to an occurrence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = NonWorkingDayPolicy)]
pub enum NonWorkingDayView {
    /// Moved to the next working day.
    #[default]
    Next,
    /// Moved to the previous working day.
    Previous,
    /// Dropped.
    Skip,
}

impl From<NonWorkingDayView> for NonWorkingDay {
    fn from(view: NonWorkingDayView) -> Self {
        match view {
            NonWorkingDayView::Next => Self::Next,
            NonWorkingDayView::Previous => Self::Previous,
            NonWorkingDayView::Skip => Self::Skip,
        }
    }
}

impl From<NonWorkingDay> for NonWorkingDayView {
    fn from(policy: NonWorkingDay) -> Self {
        match policy {
            NonWorkingDay::Next => Self::Next,
            NonWorkingDay::Previous => Self::Previous,
            NonWorkingDay::Skip => Self::Skip,
        }
    }
}

/// A series as the form fills it; previewing takes the recurrence alone.
#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    as = RecurringSeriesBody,
    example = json!({
        "summary": "Weekly on-call duty", "typeId": "0193a4f2-7c1e-7d5a-9b3e-2f6c8a1d4e70",
        "duration": "3h", "frequency": "weekly", "weekdays": ["mo", "th"], "startsOn": "2026-11-09",
        "nonWorkingDay": "next", "resourceIds": ["0193a4f2-7c1e-7d5a-9b3e-2f6c8a1d4e71"]
    })
)]
pub struct SeriesBody {
    /// The occurrences' summary; required to create.
    #[serde(default)]
    summary: Option<String>,
    /// The occurrences' type (`item_id` of the project's configuration), a
    /// standard one: neither a sub-task nor an epic; required to create.
    #[serde(default)]
    type_id: Option<Uuid>,
    #[serde(default)]
    priority: Option<PriorityView>,
    /// The duration of an occurrence as typed (`3h`, `1h30`, `90m`), or in
    /// `durationMinutes`; up to 24 h; required to create.
    #[serde(default)]
    duration: Option<String>,
    #[serde(default)]
    duration_minutes: Option<i64>,
    frequency: FrequencyView,
    /// Every `interval` days, weeks, months or years: 1 (default) to 99.
    #[serde(default)]
    interval: Option<u32>,
    /// Weekly only: the days; the start's day when empty.
    #[serde(default)]
    weekdays: Vec<WeekdayView>,
    /// Monthly only: on this day (1 to 31), months without it skipped…
    #[serde(default)]
    month_day: Option<u32>,
    /// …or on this week of the month (1 to 5, -1 the last one)…
    #[serde(default)]
    month_week: Option<i32>,
    /// …on this day of the week. Neither: the start's day of the month.
    #[serde(default)]
    month_weekday: Option<WeekdayView>,
    /// The first day of the series, a local date.
    #[schema(value_type = String, format = Date)]
    starts_on: Date,
    /// Its last day, included; or `count`; neither: never ends.
    #[serde(default)]
    #[schema(value_type = Option<String>, format = Date)]
    ends_on: Option<Date>,
    /// The number of the rule's occurrences (1 to 1000), exceptions
    /// included.
    #[serde(default)]
    count: Option<u32>,
    /// The rule's dates removed one by one (500 at most).
    #[serde(default)]
    #[schema(value_type = Vec<String>)]
    exceptions: Vec<Date>,
    /// What a non-working day does to an occurrence (default `next`).
    #[serde(default)]
    non_working_day: NonWorkingDayView,
    /// An IANA time zone; the member's by default.
    #[serde(default)]
    time_zone: Option<String>,
    /// The resources, in order (20 at most): the first one's calendar
    /// decides the working days, the tenant's without any.
    #[serde(default)]
    resource_ids: Vec<Uuid>,
    /// Creates it even when it takes a resource beyond its capacity plus
    /// tolerance within its horizon, in blocking mode: members with
    /// `force_overload` on the project (tenant admins always). Traced.
    #[serde(default)]
    force: bool,
}

/// An occurrence of a series.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeriesOccurrence)]
pub struct OccurrenceView {
    /// The day it takes place.
    #[schema(value_type = String, format = Date)]
    date: Date,
    /// The rule's date it comes from: another day when moved off a
    /// non-working day. Removing an occurrence removes this date.
    #[schema(value_type = String, format = Date)]
    planned_date: Date,
}

/// An occurrence of a previewed series.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeriesPreviewOccurrence)]
pub struct PreviewOccurrenceView {
    /// The day it takes place.
    #[schema(value_type = String, format = Date)]
    date: Date,
    /// The rule's date it comes from.
    #[schema(value_type = String, format = Date)]
    planned_date: Date,
    /// It would take a resource beyond its capacity plus the tolerance.
    conflict: bool,
}

/// The capacity of a series' resources checked over its horizon.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeriesCapacityCheck)]
pub struct CapacityView {
    /// The first day checked: today in the series' time zone, or its start.
    #[schema(value_type = String, format = Date)]
    from: Date,
    /// The last day checked: the series' end (an occurrence moved past it
    /// included), 12 months on for an endless series; ten years at most.
    #[schema(value_type = String, format = Date)]
    through: Date,
    /// The series never ends: checked over 12 months.
    endless: bool,
    /// The occurrences checked.
    occurrences: usize,
    /// What saving does with a conflict: refused unless forced
    /// (`blocking`), or saved (`warning`).
    mode: OverloadModeView,
    /// The days a resource would be beyond its capacity plus the tolerance,
    /// by date, each with its resource; 100 at most.
    conflicts: Vec<OverloadDay>,
    /// All of them.
    conflict_count: usize,
}

/// The occurrences a form gives.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeriesPreview)]
pub struct PreviewView {
    /// The RRULE generated (RFC 5545), without its start.
    rule: String,
    /// The first occurrences, from the start.
    occurrences: Vec<PreviewOccurrenceView>,
    /// There are more of them.
    more: bool,
    /// The capacity check over the series' horizon; `null` without a valid
    /// duration or any resource.
    #[schema(required = true)]
    capacity: Option<CapacityView>,
}

/// A resource of a series.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeriesResource)]
pub struct ResourceView {
    id: Uuid,
    name: String,
    active: bool,
}

/// A recurring series.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = RecurringSeries)]
pub struct SeriesView {
    id: Uuid,
    project_id: Uuid,
    project: ProjectView,
    summary: String,
    type_id: Uuid,
    priority: PriorityView,
    duration_minutes: i32,
    frequency: FrequencyView,
    interval: u32,
    weekdays: Vec<WeekdayView>,
    #[schema(required = true)]
    month_day: Option<u32>,
    #[schema(required = true)]
    month_week: Option<i32>,
    #[schema(required = true)]
    month_weekday: Option<WeekdayView>,
    #[schema(value_type = String, format = Date)]
    starts_on: Date,
    #[schema(value_type = Option<String>, format = Date, required = true)]
    ends_on: Option<Date>,
    #[schema(required = true)]
    count: Option<u32>,
    #[schema(value_type = Vec<String>)]
    exceptions: Vec<Date>,
    non_working_day: NonWorkingDayView,
    time_zone: String,
    /// The RRULE stored (RFC 5545), without its start.
    rule: String,
    /// In order: the first one's calendar decides the working days.
    resources: Vec<ResourceView>,
    /// The next occurrences from today in the series' time zone (with the
    /// series read alone; empty in lists).
    next_occurrences: Vec<OccurrenceView>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    version: i64,
}

/// The series of a project.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = RecurringSeriesList)]
pub struct ListView {
    /// Oldest first.
    items: Vec<SeriesView>,
    /// The member may create series there.
    can_create: bool,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct PreviewParams {
    /// Occurrences to show: 1 to 50, 10 by default.
    limit: Option<usize>,
}

fn local(date: Date) -> Result<domain::dates::Date, Problem> {
    infra::capacity::local_date(date).ok_or_else(|| Problem::new(ErrorCode::Internal))
}

fn sql(date: domain::dates::Date) -> Result<Date, Problem> {
    infra::capacity::sql_date(date).ok_or_else(|| Problem::new(ErrorCode::Internal))
}

/// The rule and the exceptions of `body`; the field errors otherwise.
fn rule_of(body: &SeriesBody) -> Result<(Rule, Vec<domain::dates::Date>), Problem> {
    let mut errors = Vec::new();
    let month_day = match (body.month_day, body.month_week, body.month_weekday) {
        (Some(_), Some(_), _) | (Some(_), None, Some(_)) => {
            errors.push(FieldError::new("monthWeek", "not_allowed"));
            None
        }
        (Some(day), None, None) => Some(MonthDay::Day(day)),
        (None, Some(week), Some(weekday)) => Some(MonthDay::Nth(week, weekday.into())),
        (None, Some(_), None) => {
            errors.push(FieldError::new("monthWeekday", "required"));
            None
        }
        (None, None, Some(_)) => {
            errors.push(FieldError::new("monthWeek", "required"));
            None
        }
        (None, None, None) => None,
    };
    let end = match (body.ends_on, body.count) {
        (Some(_), Some(_)) => {
            errors.push(FieldError::new("count", "not_allowed"));
            End::Never
        }
        (Some(until), None) => End::Until(local(until)?),
        (None, Some(count)) => End::Count(count),
        (None, None) => End::Never,
    };
    let rule = Rule {
        frequency: body.frequency.into(),
        interval: body.interval.unwrap_or(1),
        weekdays: body.weekdays.iter().map(|w| Weekday::from(*w)).collect(),
        month_day,
        start: local(body.starts_on)?,
        end,
    };
    if let Err(found) = rule.check() {
        errors.extend(found);
    }
    if body.exceptions.len() > rules::MAX_EXCEPTIONS {
        errors.push(FieldError::new("exceptions", "out_of_range"));
    }
    if !errors.is_empty() {
        return Err(Problem::validation(errors));
    }
    let mut exceptions = body
        .exceptions
        .iter()
        .map(|d| local(*d))
        .collect::<Result<Vec<_>, _>>()?;
    exceptions.sort();
    exceptions.dedup();
    Ok((rule, exceptions))
}

/// The resources of `body`, active, in order, each with its site calendar;
/// the field errors otherwise.
async fn resources_of(tx: &mut TenantTx, ids: &[Uuid]) -> Result<Vec<(Uuid, Option<Uuid>)>, Problem> {
    if ids.len() > MAX_RESOURCES {
        return Err(Problem::validation(vec![FieldError::new(
            "resourceIds",
            "too_many",
        )]));
    }
    let mut seen = ids.to_vec();
    seen.sort_unstable();
    seen.dedup();
    if seen.len() != ids.len() {
        return Err(Problem::validation(vec![FieldError::new(
            "resourceIds",
            "duplicate",
        )]));
    }
    let found = repo::active_resources(tx, ids).await?;
    ids.iter()
        .map(|id| {
            found
                .iter()
                .find(|(r, _)| r == id)
                .copied()
                .ok_or_else(|| Problem::validation(vec![FieldError::new("resourceIds", "unknown_resource")]))
        })
        .collect()
}

/// The occurrences of `rule` from its start to `through`, `limit` at most,
/// on the working days of the first of `resources` (the tenant's calendar
/// without any).
async fn occurrences(
    tx: &mut TenantTx,
    rule: &Rule,
    exceptions: &[domain::dates::Date],
    policy: NonWorkingDay,
    resources: &[(Uuid, Option<Uuid>)],
    through: domain::dates::Date,
    limit: usize,
) -> Result<Vec<Occurrence>, Problem> {
    let first = resources.first().copied();
    // An occurrence moves a month at most past the horizon.
    let to = sql(through.add_days(rules::MAX_MOVE_DAYS))?;
    let from = sql(rule.start.add_days(-rules::MAX_MOVE_DAYS))?;
    let inputs = infra::day_capacity::load(tx, first.as_slice(), from, to).await?;
    Ok(schedule_with(
        &inputs,
        first.map(|(id, _)| id),
        rule,
        exceptions,
        policy,
        through,
        limit,
    ))
}

fn schedule_with(
    inputs: &CapacityInputs,
    first: Option<Uuid>,
    rule: &Rule,
    exceptions: &[domain::dates::Date],
    policy: NonWorkingDay,
    through: domain::dates::Date,
    limit: usize,
) -> Vec<Occurrence> {
    let levels = match first {
        Some(id) => inputs.levels(id),
        None => inputs.tenant_levels(),
    };
    let calendar = first
        .and_then(|id| inputs.calendar(id, &levels))
        .unwrap_or_else(|| inputs.default_calendar(&levels));
    rules::schedule(
        rule,
        exceptions,
        policy,
        |date| calendar.day(date).scheduled > 0,
        through,
        limit,
    )
}

fn horizon(from: domain::dates::Date) -> domain::dates::Date {
    from.add_days(i32::try_from(HORIZON_DAYS).unwrap_or(3653))
}

fn occurrence_views(occurrences: &[Occurrence]) -> Result<Vec<OccurrenceView>, Problem> {
    occurrences
        .iter()
        .map(|o| {
            Ok(OccurrenceView {
                date: sql(o.date)?,
                planned_date: sql(o.planned)?,
            })
        })
        .collect()
}

/// A series' load over its horizon and the conflicts it would cause.
struct Checked {
    planned: Planned,
    policy: Policy,
    conflicts: Vec<ResourceConflicts>,
}

/// Checks the capacity of `resources` against the occurrences of `rule`
/// from today in `time_zone` to the series' horizon, `minutes` each.
async fn check_capacity(
    tx: &mut TenantTx,
    rule: &Rule,
    exceptions: &[domain::dates::Date],
    policy: NonWorkingDay,
    resources: &[(Uuid, Option<Uuid>)],
    minutes: i32,
    time_zone: &str,
) -> Result<Checked, Problem> {
    let today = local(repo::today_in(tx, time_zone).await?)?;
    let planned = series_load::plan(
        tx,
        &Plan {
            rule,
            exceptions,
            policy,
            resources,
            minutes: u32::try_from(minutes).unwrap_or(0),
            today,
            materialized: &[],
        },
    )
    .await?;
    let policy = infra::overload::policy(tx).await?;
    let conflicts = series_load::conflicts(tx, &planned, &policy, None).await?;
    Ok(Checked {
        planned,
        policy,
        conflicts,
    })
}

/// `conflicts` as sent, by date (the resources' order within a day).
async fn conflict_days(
    tx: &mut TenantTx,
    conflicts: &[ResourceConflicts],
) -> Result<Vec<OverloadDay>, Problem> {
    let mut days = Vec::new();
    for found in conflicts {
        let name = infra::resources::find(tx, found.resource_id)
            .await?
            .map(|r| r.display_name);
        for overload in &found.overloads {
            days.push(OverloadDay {
                date: sql(overload.date)?,
                planned_minutes: overload.planned,
                available_minutes: overload.available,
                limit_minutes: overload.limit,
                resource_id: Some(found.resource_id),
                resource_name: name.clone(),
            });
        }
    }
    days.sort_by_key(|d| d.date);
    Ok(days)
}

/// The capacity check of a previewed form: `None` without a valid duration
/// or any resource.
async fn preview_capacity(
    tx: &mut TenantTx,
    body: &SeriesBody,
    rule: &Rule,
    exceptions: &[domain::dates::Date],
    resources: &[(Uuid, Option<Uuid>)],
) -> Result<Option<(CapacityView, Vec<Date>)>, Problem> {
    let mut errors = Vec::new();
    let minutes = duration_of(body, &mut errors);
    if !errors.is_empty() || resources.is_empty() {
        return Ok(None);
    }
    let time_zone = match &body.time_zone {
        Some(zone) if repo::is_time_zone(tx, zone).await? => zone.clone(),
        Some(_) => return Ok(None),
        None => {
            let account = tx.account_id();
            repo::time_zone_of(tx, account).await?
        }
    };
    let checked = check_capacity(
        tx,
        rule,
        exceptions,
        body.non_working_day.into(),
        resources,
        minutes,
        &time_zone,
    )
    .await?;
    let mut days = conflict_days(tx, &checked.conflicts).await?;
    let dates: Vec<Date> = days.iter().map(|d| d.date).collect();
    let conflict_count = days.len();
    days.truncate(CONFLICTS_MAX);
    Ok(Some((
        CapacityView {
            from: sql(checked.planned.from)?,
            through: sql(checked.planned.through)?,
            endless: rule.end == End::Never,
            occurrences: checked.planned.occurrences.len(),
            mode: checked.policy.mode.into(),
            conflicts: days,
            conflict_count,
        },
        dates,
    )))
}

/// `workload.overload` for a series, listing the first of `days`.
fn series_overload_problem(mut days: Vec<OverloadDay>, forceable: bool) -> Problem {
    let count = days.len();
    let first = days.first().map(|d| d.date.to_string()).unwrap_or_default();
    days.truncate(CONFLICTS_MAX);
    Problem::overload(
        OverloadProblem { days, forceable },
        format!(
            "{count} day(s) over a resource's capacity plus tolerance within the series' horizon, the first on {first}"
        ),
    )
}

/// The project `id` if the member sees it; 404 for another node.
async fn project(state: &AppState, tx: &mut TenantTx, id: Uuid) -> Result<Node, Problem> {
    let node = visible_node(state, tx, id, "no such project").await?;
    if node.node_type == domain::hierarchy::NodeType::Project {
        Ok(node)
    } else {
        Err(Problem::new(ErrorCode::NotFound).with_detail("only projects have recurring series"))
    }
}

/// Whether the member may create series on `project`: `create_ticket` and
/// `assign_resources` there.
async fn creates(state: &AppState, tx: &mut TenantTx, project: Uuid) -> Result<bool, Problem> {
    if is_tenant_admin(tx) {
        return Ok(true);
    }
    let permissions = permissions::effective(state, tx, Some(project)).await?;
    Ok(permissions.contains(Permission::CreateTicket) && permissions.contains(Permission::AssignResources))
}

fn view_of(
    series: Series,
    project: &Node,
    resources: &[SeriesResource],
    next: Vec<OccurrenceView>,
) -> Result<SeriesView, Problem> {
    let start = local(series.starts_on)?;
    let rule = Rule::parse(&series.rrule, start).ok_or_else(|| Problem::new(ErrorCode::Internal))?;
    let (month_day, month_week, month_weekday) = match rule.month_day {
        Some(MonthDay::Day(day)) => (Some(day), None, None),
        Some(MonthDay::Nth(n, weekday)) => (None, Some(n), Some(weekday.into())),
        None => (None, None, None),
    };
    let (ends_on, count) = match rule.end {
        End::Never => (None, None),
        End::Until(until) => (Some(sql(until)?), None),
        End::Count(count) => (None, Some(count)),
    };
    Ok(SeriesView {
        id: series.id,
        project_id: series.project_id,
        project: project_view(project),
        summary: series.summary,
        type_id: series.type_id,
        priority: domain::issues::Priority::parse(&series.priority)
            .unwrap_or_default()
            .into(),
        duration_minutes: series.duration_minutes,
        frequency: rule.frequency.into(),
        interval: rule.interval,
        weekdays: rule.weekdays.iter().map(|w| WeekdayView::from(*w)).collect(),
        month_day,
        month_week,
        month_weekday,
        starts_on: series.starts_on,
        ends_on,
        count,
        exceptions: series.exception_dates,
        non_working_day: NonWorkingDay::parse(&series.non_working_day)
            .unwrap_or(NonWorkingDay::Next)
            .into(),
        time_zone: series.time_zone,
        rule: series.rrule,
        resources: resources
            .iter()
            .filter(|r| r.series_id == series.id)
            .map(|r| ResourceView {
                id: r.resource_id,
                name: r.display_name.clone(),
                active: r.active,
            })
            .collect(),
        next_occurrences: next,
        created_at: series.created_at,
        version: series.version,
    })
}

/// The duration of an occurrence in `body`, in minutes; the field errors
/// otherwise.
fn duration_of(body: &SeriesBody, errors: &mut Vec<FieldError>) -> i32 {
    let (minutes, field) = match (&body.duration, body.duration_minutes) {
        (Some(_), Some(_)) => {
            errors.push(FieldError::new("durationMinutes", "not_allowed"));
            return 0;
        }
        (None, None) => {
            errors.push(FieldError::new("duration", "required"));
            return 0;
        }
        (Some(raw), None) => match parse_duration(raw) {
            Ok(minutes) => (minutes, "duration"),
            Err(e) => {
                errors.push(FieldError::new("duration", e.code()));
                return 0;
            }
        },
        (None, Some(minutes)) => (minutes, "durationMinutes"),
    };
    match i32::try_from(minutes) {
        Ok(minutes) if (1..=DAY_MINUTES).contains(&minutes) => minutes,
        _ => {
            errors.push(FieldError::new(field, "out_of_range"));
            0
        }
    }
}

/// `POST /api/v1/recurring-series/preview`.
#[utoipa::path(
    post,
    path = "/recurring-series/preview",
    tag = TAG,
    operation_id = "previewRecurringSeries",
    summary = "The occurrences a recurrence gives",
    description = "Any member: the RRULE the form generates and its first occurrences from its \
                   start, on the working days of its first resource (the tenant's calendar without \
                   any), with its non-working day policy and exceptions. With a duration and \
                   resources, the capacity check over the series' horizon (its end, 12 months for \
                   an endless series): the days a resource would be beyond its capacity plus the \
                   tolerance, its occurrences marked. The summary and type are not read.",
    params(PreviewParams),
    request_body = SeriesBody,
    responses(
        (status = 200, description = "The occurrences", body = PreviewView),
        (status = 400, description = "`validation_failed`: `interval`, `monthDay`, `monthWeek`, `count`, `exceptions` `out_of_range`; `weekdays`, `monthDay`, `monthWeek`, `count` `not_allowed`; `monthWeek`, `monthWeekday` `required`; `endsOn` `before_start`; `resourceIds` (`too_many`, `duplicate`, `unknown_resource`); or `invalid_query`: `limit`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn preview(
    mut tx: TenantTx,
    ApiQuery(params): ApiQuery<PreviewParams>,
    ApiJson(body): ApiJson<SeriesBody>,
) -> Result<ApiJson<PreviewView>, Problem> {
    let limit = params.limit.unwrap_or(PREVIEW_DEFAULT);
    if !(1..=PREVIEW_MAX).contains(&limit) {
        return Err(Problem::new(ErrorCode::InvalidQuery).with_detail("limit must be between 1 and 50"));
    }
    let (rule, exceptions) = rule_of(&body)?;
    let resources = resources_of(&mut tx, &body.resource_ids).await?;
    let found = occurrences(
        &mut tx,
        &rule,
        &exceptions,
        body.non_working_day.into(),
        &resources,
        horizon(rule.start),
        limit + 1,
    )
    .await?;
    let capacity = preview_capacity(&mut tx, &body, &rule, &exceptions, &resources).await?;
    tx.commit().await?;
    let more = found.len() > limit;
    let conflicting: Vec<Date> = capacity
        .as_ref()
        .map(|(_, dates)| dates.clone())
        .unwrap_or_default();
    let occurrences = found[..found.len().min(limit)]
        .iter()
        .map(|o| {
            let date = sql(o.date)?;
            Ok(PreviewOccurrenceView {
                date,
                planned_date: sql(o.planned)?,
                conflict: conflicting.contains(&date),
            })
        })
        .collect::<Result<_, Problem>>()?;
    Ok(ApiJson(PreviewView {
        rule: rule.to_rrule(),
        occurrences,
        more,
        capacity: capacity.map(|(view, _)| view),
    }))
}

/// `GET /api/v1/nodes/{id}/recurring-series`.
#[utoipa::path(
    get,
    path = "/nodes/{id}/recurring-series",
    tag = TAG,
    operation_id = "listRecurringSeries",
    summary = "The recurring series of a project",
    description = "Members who see the project: its series, oldest first, with their resources.",
    params(("id" = Uuid, Path, description = "Id of the project")),
    responses(
        (status = 200, description = "The series", body = ListView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such project visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<ApiJson<ListView>, Problem> {
    let node = project(&state, &mut tx, id).await?;
    let series = repo::of_project(&mut tx, node.id).await?;
    let ids: Vec<Uuid> = series.iter().map(|s| s.id).collect();
    let resources = repo::resources_of(&mut tx, &ids).await?;
    let can_create = creates(&state, &mut tx, node.id).await? && !node.archived;
    tx.commit().await?;
    Ok(ApiJson(ListView {
        items: series
            .into_iter()
            .map(|s| view_of(s, &node, &resources, Vec::new()))
            .collect::<Result<_, _>>()?,
        can_create,
    }))
}

/// `POST /api/v1/nodes/{id}/recurring-series`.
#[utoipa::path(
    post,
    path = "/nodes/{id}/recurring-series",
    tag = TAG,
    operation_id = "createRecurringSeries",
    summary = "Create a recurring series in a project",
    description = "Members with `create_ticket` and `assign_resources` on the project (tenant admins \
                   always). The form is stored as the RRULE it generates; the series' time zone is \
                   the member's unless given. The capacity of its resources is checked over its \
                   horizon (its end, 12 months for an endless series) with the tenant's overload \
                   policy: in blocking mode a conflict refuses it (`workload.overload`, the days \
                   listed with their resource) unless `force` (`force_overload`, traced). Writes \
                   `series.created` to the event outbox, keeps its future load in the workload and \
                   queues the creation of its occurrences in the tenant's window as tickets.",
    params(("id" = Uuid, Path, description = "Id of the project")),
    request_body = SeriesBody,
    responses(
        (status = 201, description = "The series, with its next occurrences", body = SeriesView, headers(
            ("ETag" = String, description = "Version of the series"),
            ("Location" = String, description = "URL of the series"),
        )),
        (status = 400, description = "`validation_failed`: those of the preview, and `summary` (`required`, `too_long`), `typeId` (`required`, `not_found`, `not_allowed`), `duration` (`required`, `invalid`, `out_of_range`), `durationMinutes` (`not_allowed`, `out_of_range`), `timeZone` `invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`permission.denied` (also `force` without `force_overload`), or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such project visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`node.archived`; `workload.overload` (blocking mode): the days a resource would be beyond its capacity plus tolerance, 100 at most, each with `resourceId` and `resourceName`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<SeriesBody>,
) -> Result<Response, Problem> {
    let node = project(&state, &mut tx, id).await?;
    if !creates(&state, &mut tx, node.id).await? {
        return Err(Problem::new(ErrorCode::PermissionDenied)
            .with_detail("missing permission: create_ticket and assign_resources"));
    }
    ensure_changeable(&node)?;

    let mut errors = Vec::new();
    let summary = body.summary.as_deref().map(str::trim).unwrap_or_default();
    if summary.is_empty() {
        errors.push(FieldError::new("summary", "required"));
    } else if summary.chars().count() > 255 {
        errors.push(FieldError::new("summary", "too_long"));
    }
    let duration = duration_of(&body, &mut errors);
    let content = Content::of(&mut tx, node.id).await?;
    match body.type_id {
        None => errors.push(FieldError::new("typeId", "required")),
        Some(type_id) => match content.types.iter().find(|t| t.item_id == type_id) {
            None => errors.push(FieldError::new("typeId", "not_found")),
            Some(t) if t.is_subtask || t.color == "epic" => {
                errors.push(FieldError::new("typeId", "not_allowed"));
            }
            Some(_) => {}
        },
    }
    let time_zone = match &body.time_zone {
        Some(zone) => {
            if !repo::is_time_zone(&mut tx, zone).await? {
                errors.push(FieldError::new("timeZone", "invalid"));
            }
            zone.clone()
        }
        None => {
            let account = tx.account_id();
            repo::time_zone_of(&mut tx, account).await?
        }
    };
    let rule = rule_of(&body);
    if let Err(problem) = &rule {
        errors.extend(problem.errors.iter().cloned());
    }
    let resources = match resources_of(&mut tx, &body.resource_ids).await {
        Ok(resources) => resources,
        Err(problem) => {
            errors.extend(problem.errors);
            Vec::new()
        }
    };
    if !errors.is_empty() {
        return Err(Problem::validation(errors));
    }
    let (rule, exceptions) = rule?;

    // The resources' capacity over the series' horizon, under their locks
    // until the end of the transaction (L11-US03).
    let forceable = forces(&state, &mut tx, &node).await?;
    if body.force && !forceable {
        return Err(
            Problem::new(ErrorCode::PermissionDenied).with_detail("missing permission: force_overload")
        );
    }
    let mut locked: Vec<Uuid> = resources.iter().map(|(id, _)| *id).collect();
    locked.sort_unstable();
    for id in &locked {
        infra::overload::lock_resource(&mut tx, *id).await?;
    }
    let checked = check_capacity(
        &mut tx,
        &rule,
        &exceptions,
        body.non_working_day.into(),
        &resources,
        duration,
        &time_zone,
    )
    .await?;
    let overloads: Vec<Overload> = checked
        .conflicts
        .iter()
        .flat_map(|c| c.overloads.iter().copied())
        .collect();
    let outcome = overload_rules::decide(&checked.policy, overloads, body.force);
    if matches!(outcome, Outcome::Refused(_)) {
        let days = conflict_days(&mut tx, &checked.conflicts).await?;
        return Err(series_overload_problem(days, forceable));
    }
    let forced = match &outcome {
        Outcome::Forced(_) => Some(conflict_days(&mut tx, &checked.conflicts).await?),
        _ => None,
    };

    let priority = body
        .priority
        .map_or(domain::issues::Priority::default(), Into::into);
    let author = tx.account_id();
    let exception_dates = exceptions
        .iter()
        .map(|d| sql(*d))
        .collect::<Result<Vec<_>, _>>()?;
    let resource_ids: Vec<Uuid> = resources.iter().map(|(id, _)| *id).collect();
    let series = repo::insert(
        &mut tx,
        &NewSeries {
            id: infra::id::new_id(),
            project_id: node.id,
            summary,
            type_id: body.type_id.unwrap_or_default(),
            priority: priority.as_str(),
            rrule: &rule.to_rrule(),
            starts_on: body.starts_on,
            time_zone: &time_zone,
            exception_dates: &exception_dates,
            duration_minutes: duration,
            non_working_day: NonWorkingDay::from(body.non_working_day).as_str(),
            created_by: author,
            resources: &resource_ids,
        },
    )
    .await?;
    infra::outbox::record(
        &mut tx,
        &infra::outbox::Event {
            kind: "series.created",
            aggregate_type: "recurring_series",
            aggregate_id: series.id,
            payload: json!({
                "seriesId": series.id,
                "projectId": node.id,
                "rule": series.rrule,
                "startsOn": series.starts_on,
                "resourceIds": resource_ids,
                "forcedOverloads": forced.as_ref().map(|days| days.iter().map(|d| json!({
                    "date": d.date,
                    "resourceId": d.resource_id,
                    "plannedMinutes": d.planned_minutes,
                    "availableMinutes": d.available_minutes,
                    "limitMinutes": d.limit_minutes,
                })).collect::<Vec<_>>()),
            }),
            actor_id: Some(author),
        },
    )
    .await?;
    // Its future load counts in the workload from now on.
    series_load::write(&mut tx, series.id, &checked.planned).await?;
    if let Some(days) = &forced {
        let origin = tx.author().origin;
        tracing::info!(target: "audit", actor = %author, origin = origin.as_str(), series = %series.id,
                       days = days.len(), "overload forced by a recurring series");
    }
    // Its occurrences in the window become tickets (L11-US02).
    infra::occurrences::queue(&mut tx, Some(series.id)).await?;
    let next = next_occurrences(&mut tx, &series, &rule, &exceptions, &resources).await?;
    let stored = repo::resources_of(&mut tx, &[series.id]).await?;
    let origin = tx.author().origin;
    tracing::info!(target: "audit", actor = %author, origin = origin.as_str(), series = %series.id, project = %node.id, "recurring series created");
    tx.commit().await?;
    let (series_id, version) = (series.id, series.version);
    let mut response = (
        StatusCode::CREATED,
        ApiJson(view_of(series, &node, &stored, next)?),
    )
        .into_response();
    if let Ok(location) = format!("/api/v1/recurring-series/{series_id}").parse() {
        response.headers_mut().insert(header::LOCATION, location);
    }
    response.headers_mut().insert(header::ETAG, etag(version));
    Ok(response)
}

/// The next occurrences of `series` from today in its time zone.
async fn next_occurrences(
    tx: &mut TenantTx,
    series: &Series,
    rule: &Rule,
    exceptions: &[domain::dates::Date],
    resources: &[(Uuid, Option<Uuid>)],
) -> Result<Vec<OccurrenceView>, Problem> {
    let today = local(repo::today_in(tx, &series.time_zone).await?)?;
    let policy = NonWorkingDay::parse(&series.non_working_day).unwrap_or(NonWorkingDay::Next);
    let all = occurrences(
        tx,
        rule,
        exceptions,
        policy,
        resources,
        horizon(today.max(rule.start)),
        usize::MAX,
    )
    .await?;
    let upcoming: Vec<Occurrence> = all
        .into_iter()
        .filter(|o| o.date >= today)
        .take(NEXT_OCCURRENCES)
        .collect();
    occurrence_views(&upcoming)
}

/// `GET /api/v1/recurring-series/{id}`.
#[utoipa::path(
    get,
    path = "/recurring-series/{id}",
    tag = TAG,
    operation_id = "getRecurringSeries",
    summary = "Read a recurring series",
    description = "Members who see its project: the series with its next occurrences from today.",
    params(("id" = Uuid, Path, description = "Id of the series")),
    responses(
        (status = 200, description = "The series", body = SeriesView, headers(
            ("ETag" = String, description = "Version of the series"),
        )),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such series visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn read(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Response, Problem> {
    let not_found = || Problem::new(ErrorCode::NotFound).with_detail("no such recurring series");
    let series = repo::find(&mut tx, id).await?.ok_or_else(not_found)?;
    let node = project(&state, &mut tx, series.project_id)
        .await
        .map_err(|_| not_found())?;
    let rule = Rule::parse(&series.rrule, local(series.starts_on)?)
        .ok_or_else(|| Problem::new(ErrorCode::Internal))?;
    let exceptions = series
        .exception_dates
        .iter()
        .map(|d| local(*d))
        .collect::<Result<Vec<_>, _>>()?;
    let stored = repo::resources_of(&mut tx, &[series.id]).await?;
    let resources: Vec<(Uuid, Option<Uuid>)> =
        stored.iter().map(|r| (r.resource_id, r.calendar_id)).collect();
    let next = next_occurrences(&mut tx, &series, &rule, &exceptions, &resources).await?;
    tx.commit().await?;
    let version = series.version;
    let mut response = ApiJson(view_of(series, &node, &stored, next)?).into_response();
    response.headers_mut().insert(header::ETAG, etag(version));
    Ok(response)
}

/// Which occurrences to list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = OccurrencesWhen)]
pub enum When {
    /// From today on, soonest first.
    #[default]
    Upcoming,
    /// Before today, latest first.
    Past,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct OccurrencesParams {
    /// `upcoming` (default) or `past`.
    #[param(inline)]
    when: Option<When>,
    /// 1 to 200, 50 by default.
    limit: Option<i64>,
}

/// An occurrence of a series: its ticket.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeriesOccurrenceTicket)]
pub struct OccurrenceTicketView {
    id: Uuid,
    #[schema(example = "RUN-12")]
    key: String,
    summary: String,
    status: StatusView,
    /// The day it takes place (its start date).
    #[schema(value_type = Option<String>, format = Date, required = true)]
    date: Option<Date>,
    /// The rule's date it is the occurrence of.
    #[schema(value_type = String, format = Date)]
    occurrence_date: Date,
    #[schema(required = true)]
    assignee: Option<PersonView>,
}

/// Occurrences of a series.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeriesOccurrenceList)]
pub struct OccurrenceListView {
    items: Vec<OccurrenceTicketView>,
}

impl OccurrenceTicketView {
    fn of(found: infra::occurrences::Occurrence, status: StatusView) -> Self {
        Self {
            status,
            assignee: person(found.assignee_id, found.assignee_name.as_ref()),
            id: found.id,
            key: found.key,
            summary: found.summary,
            date: found.date,
            occurrence_date: found.occurrence_date,
        }
    }
}

/// `GET /api/v1/recurring-series/{id}/occurrences`.
#[utoipa::path(
    get,
    path = "/recurring-series/{id}/occurrences",
    tag = TAG,
    operation_id = "listSeriesOccurrences",
    summary = "The occurrence tickets of a recurring series",
    description = "Members who see its project: its tickets from today on (in the series' time \
                   zone), soonest first, or before today, latest first, with their status.",
    params(
        ("id" = Uuid, Path, description = "Id of the series"),
        OccurrencesParams,
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    responses(
        (status = 200, description = "The occurrences", body = OccurrenceListView),
        (status = 400, description = "`invalid_query`: `when` or `limit`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such series visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn occurrences_list(
    State(state): State<AppState>,
    mut tx: TenantTx,
    accept: AcceptLanguage,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(params): ApiQuery<OccurrencesParams>,
) -> Result<Response, Problem> {
    let limit = params.limit.unwrap_or(50);
    if !(1..=200).contains(&limit) {
        return Err(Problem::new(ErrorCode::InvalidQuery).with_detail("limit must be between 1 and 200"));
    }
    let not_found = || Problem::new(ErrorCode::NotFound).with_detail("no such recurring series");
    let series = repo::find(&mut tx, id).await?.ok_or_else(not_found)?;
    project(&state, &mut tx, series.project_id)
        .await
        .map_err(|_| not_found())?;
    let today = repo::today_in(&mut tx, &series.time_zone).await?;
    let upcoming = params.when.unwrap_or_default() == When::Upcoming;
    let found = infra::occurrences::of_series(&mut tx, series.id, today, upcoming, limit).await?;
    let content = Content::of(&mut tx, series.project_id).await?;
    let language = Language::of(&tx, &accept);
    tx.commit().await?;
    let items = found
        .into_iter()
        .map(|found| {
            let status = language.status_view(&content, found.status_id);
            OccurrenceTicketView::of(found, status)
        })
        .collect();
    let mut response = ApiJson(OccurrenceListView { items }).into_response();
    language.headers(&mut response);
    Ok(response)
}

/// The recurring series of a resource.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ResourceRecurringSeriesList)]
pub struct ResourceListView {
    /// Those of projects the member sees, oldest first.
    items: Vec<SeriesView>,
}

/// `GET /api/v1/resources/{id}/recurring-series`.
#[utoipa::path(
    get,
    path = "/resources/{id}/recurring-series",
    tag = TAG,
    operation_id = "listResourceRecurringSeries",
    summary = "The recurring series of a resource",
    description = "Members: the series the resource is one of the resources of, on the projects \
                   the member sees, oldest first.",
    params(("id" = Uuid, Path, description = "Id of the resource")),
    responses(
        (status = 200, description = "The series", body = ResourceListView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such resource", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn of_resource(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<ApiJson<ResourceListView>, Problem> {
    if infra::resources::find(&mut tx, id).await?.is_none() {
        return Err(Problem::new(ErrorCode::NotFound).with_detail("no such resource"));
    }
    let ids = infra::occurrences::series_of_resource(&mut tx, id).await?;
    let resources = repo::resources_of(&mut tx, &ids).await?;
    let mut items = Vec::new();
    for series_id in ids {
        let Some(series) = repo::find(&mut tx, series_id).await? else {
            continue;
        };
        // Only those of projects the member sees.
        let Ok(node) = project(&state, &mut tx, series.project_id).await else {
            continue;
        };
        items.push(view_of(series, &node, &resources, Vec::new())?);
    }
    tx.commit().await?;
    Ok(ApiJson(ResourceListView { items }))
}
