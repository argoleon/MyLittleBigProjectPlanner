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
//!
//! The same members change or delete a series (L11-US04,
//! `domain::series_edit`): this occurrence (its ticket takes the values and
//! is detached; deleted, its date leaves the series), this and the
//! following ones (the series is split, or ends the day before), or all.
//! Past, completed and detached occurrences never change; an open one the
//! new rule drops is deleted when nobody worked on it, else detached.
//!
//! A series may take place at a fixed time (L11-US06, `domain::time_slot`):
//! one slot per day of the week it repeats on, or one for every occurrence.
//! Its occurrences then load their resources with the slot's length (no
//! duration), and book the slot for each of them (`infra::time_slots`): a
//! slot overlapping another booking of a resource, booked or to come from
//! another series within the horizon, is shown by the preview and refuses
//! the save (`time_slot.conflict`), never forced.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use domain::dates::Weekday;
use domain::missed::Missed;
use domain::overload::{self as overload_rules, Outcome, Overload, Policy};
use domain::permissions::Permission;
use domain::recurrence::{self as rules, End, Frequency, MonthDay, NonWorkingDay, Occurrence, Rule};
use domain::series_edit::{self as edits, Action, Scope};
use domain::time_slot::{self as slot_rules, DaySlot, Period, Slot, format_time, parse_time, slot_of};
use domain::time_tracking::{DAY_MINUTES, parse_duration};
use domain::validation::FieldError;
use infra::day_capacity::CapacityInputs;
use infra::nodes::Node;
use infra::recurring_series::{self as repo, NewSeries, Series, SeriesResource};
use infra::series_edits::{self as tickets, OccurrenceTicket, Values};
use infra::series_load::{self, Plan, Planned, ResourceConflicts};
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{Date, OffsetDateTime};
use utoipa::{IntoParams, ToSchema};

use crate::assignments::{OverloadModeView, forces};
use crate::etag::{etag, require_if_match};
use crate::extract::{AcceptLanguage, ApiJson, ApiPath, ApiQuery};
use crate::idempotency::{self, Start};
use crate::issues::{Content, PersonView, PriorityView, ProjectView, StatusView, person, project_view};
use crate::nodes::{Sight, ensure_changeable, is_tenant_admin, visible_node};
use crate::permissions;
use crate::problem::{
    ErrorCode, OverloadDay, OverloadProblem, PROBLEM_JSON, Problem, ProblemBody, SlotConflict, SlotProblem,
};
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

/// What happens to a missed occurrence (L11-US05).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = SeriesMissedPolicy)]
pub enum MissedView {
    /// It stays open, marked late, and its assignee is alerted.
    #[default]
    StayOpen,
    /// It is closed as not done once the next occurrence's day comes.
    Close,
}

impl From<MissedView> for Missed {
    fn from(view: MissedView) -> Self {
        match view {
            MissedView::StayOpen => Self::StayOpen,
            MissedView::Close => Self::Close,
        }
    }
}

impl From<Missed> for MissedView {
    fn from(missed: Missed) -> Self {
        match missed {
            Missed::StayOpen => Self::StayOpen,
            Missed::Close => Self::Close,
        }
    }
}

/// A fixed time slot of a series (L11-US06): local to its time zone,
/// within a day.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = SeriesSlot)]
pub struct SlotBody {
    /// Weekly: the day of the week it is for; absent or `null` otherwise
    /// (every occurrence).
    #[serde(default)]
    weekday: Option<WeekdayView>,
    /// `HH:MM`, 00:00 to 23:59.
    #[schema(example = "09:00")]
    start: String,
    /// `HH:MM`, after the start (excluded).
    #[schema(example = "12:00")]
    end: String,
}

impl SlotBody {
    fn of(day: &DaySlot) -> Self {
        Self {
            weekday: day.weekday.map(Into::into),
            start: format_time(day.slot.start),
            end: format_time(day.slot.end),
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
    /// What happens to a missed occurrence (default `stay_open`).
    #[serde(default)]
    missed: MissedView,
    /// A fixed time (L11-US06): weekly, one slot per day the series repeats
    /// on, each with its `weekday`; otherwise one slot without. Each
    /// occurrence then books its slot for each resource and loads it with
    /// the slot's length: no `duration` then.
    #[serde(default)]
    fixed_time: Option<Vec<SlotBody>>,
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
    /// At a fixed time: its slot, local to the series (`HH:MM`).
    #[schema(required = true)]
    start: Option<String>,
    #[schema(required = true)]
    end: Option<String>,
    /// At a fixed time: the first booking its slot overlaps, if any.
    #[schema(required = true)]
    overlaps: Option<SlotConflict>,
}

/// The fixed time slots of a series checked over its horizon (L11-US06).
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeriesSlotCheck)]
pub struct SlotCheckView {
    /// The slots overlapping another booking of their resource (a ticket's
    /// slot, or one to come of another series), by date; 100 at most.
    /// Saving is refused while there is one.
    conflicts: Vec<SlotConflict>,
    /// All of them.
    conflict_count: usize,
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
    /// duration (or fixed time) or any resource.
    #[schema(required = true)]
    capacity: Option<CapacityView>,
    /// At a fixed time, with resources: the slots checked.
    #[schema(required = true)]
    slots: Option<SlotCheckView>,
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
    /// What happens to a missed occurrence.
    missed: MissedView,
    /// Its fixed time, if any (L11-US06).
    #[schema(required = true)]
    fixed_time: Option<Vec<SlotBody>>,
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
    /// The member may change or delete it (with the series read alone or
    /// in its project's list).
    can_change: bool,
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
    /// The series being changed, if any (L11-US04): its own load and slots
    /// to come, and the slots of its occurrence tickets, are left out of
    /// the checks.
    series_id: Option<Uuid>,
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

/// The fixed time of `body` for a series following `rule`, if any; the
/// field errors otherwise.
fn fixed_of(body: &SeriesBody, rule: &Rule) -> Result<Option<Vec<DaySlot>>, Vec<FieldError>> {
    let Some(given) = &body.fixed_time else {
        return Ok(None);
    };
    let mut errors = Vec::new();
    let mut slots = Vec::new();
    for (index, item) in given.iter().enumerate() {
        let start = parse_time(&item.start);
        let end = parse_time(&item.end);
        if start.is_none() {
            errors.push(FieldError::new(format!("fixedTime[{index}].start"), "invalid"));
        }
        if end.is_none() {
            errors.push(FieldError::new(format!("fixedTime[{index}].end"), "invalid"));
        }
        if let (Some(start), Some(end)) = (start, end) {
            slots.push(DaySlot {
                weekday: item.weekday.map(Into::into),
                slot: Slot { start, end },
            });
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    slot_rules::check(rule, &slots)?;
    Ok(Some(slots))
}

/// The longest slot of `fixed`, in minutes: the duration a fixed-time
/// series keeps.
fn longest(fixed: &[DaySlot]) -> i32 {
    fixed
        .iter()
        .map(|d| i32::try_from(d.slot.minutes()).unwrap_or(0))
        .max()
        .unwrap_or(0)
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
pub(crate) struct Checked {
    planned: Planned,
    policy: Policy,
    conflicts: Vec<ResourceConflicts>,
}

/// Checks the capacity of `resources` against the occurrences of `rule`
/// from today in `time_zone` to the series' horizon, `minutes` each; the
/// load of the series `except` left out (it is being changed), and that of
/// the tickets `except_issues` (a change previewed: those it rewrites).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn check_capacity(
    tx: &mut TenantTx,
    rule: &Rule,
    exceptions: &[domain::dates::Date],
    policy: NonWorkingDay,
    resources: &[(Uuid, Option<Uuid>)],
    minutes: i32,
    time_zone: &str,
    except: Option<Uuid>,
    except_issues: &[Uuid],
    materialized: &[domain::dates::Date],
    fixed: Option<&[DaySlot]>,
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
            fixed,
            today,
            materialized,
        },
    )
    .await?;
    let policy = infra::overload::policy(tx).await?;
    let conflicts = series_load::conflicts(tx, &planned, &policy, except, except_issues).await?;
    Ok(Checked {
        planned,
        policy,
        conflicts,
    })
}

/// The slots of `checked` (a series at the fixed time `fixed` in
/// `time_zone`) overlapping another booking of their resource, as sent, by
/// date; the series `except` left out (it is being changed). None without
/// a fixed time.
pub(crate) async fn slot_conflicts(
    tx: &mut TenantTx,
    checked: &Checked,
    fixed: Option<&[DaySlot]>,
    time_zone: &str,
    except: Option<Uuid>,
) -> Result<Vec<SlotConflict>, Problem> {
    let Some(fixed) = fixed else {
        return Ok(Vec::new());
    };
    let found = infra::time_slots::conflicts(tx, &checked.planned, fixed, time_zone, except).await?;
    let sight = Sight::of(tx).await?;
    let mut sent = Vec::with_capacity(found.len());
    for conflict in found {
        sent.push(
            slot_conflict(
                tx,
                &sight,
                conflict.date,
                conflict.slot,
                conflict.resource_id,
                &conflict.with,
            )
            .await?,
        );
    }
    Ok(sent)
}

/// A slot of a resource on `date` overlapping `with`, as sent to a member
/// with this `sight`: mere busy time when they do not see its project.
async fn slot_conflict(
    tx: &mut TenantTx,
    sight: &Sight,
    date: domain::dates::Date,
    slot: Slot,
    resource: Uuid,
    with: &infra::time_slots::Booking,
) -> Result<SlotConflict, Problem> {
    let name = infra::resources::find(tx, resource)
        .await?
        .map(|r| r.display_name)
        .unwrap_or_default();
    let seen = sight.sees(with.project_id);
    Ok(SlotConflict {
        date: sql(date)?,
        start: format_time(slot.start),
        end: format_time(slot.end),
        resource_id: resource,
        resource_name: name,
        busy: !seen,
        with_summary: if seen { with.summary.clone() } else { String::new() },
        with_issue_id: with.issue_id.filter(|_| seen),
        with_issue_key: with.issue_key.clone().filter(|_| seen),
        with_series_id: with.series_id.filter(|_| seen),
        with_starts_at: with.starts_at(),
        with_ends_at: with.ends_at(),
    })
}

/// `time_slot.conflict`, listing the first of `conflicts`.
fn slot_problem(mut conflicts: Vec<SlotConflict>) -> Problem {
    let count = conflicts.len();
    let first = conflicts.first().map(|c| c.date.to_string()).unwrap_or_default();
    conflicts.truncate(CONFLICTS_MAX);
    Problem::slots(
        SlotProblem {
            conflicts,
            conflict_count: count,
        },
        format!("{count} slot(s) overlap another booking of their resource, the first on {first}"),
    )
}

/// `time_slot.conflict` for the slot of an occurrence on `date` that could
/// not be booked for `resource` at `period`: what it overlaps, read back.
async fn overlap_problem(
    tx: &mut TenantTx,
    date: domain::dates::Date,
    slot: Slot,
    resource: Uuid,
    period: Period,
) -> Result<Problem, Problem> {
    let booked = infra::time_slots::booked(tx, &[resource], period).await?;
    let sight = Sight::of(tx).await?;
    let mut conflicts = Vec::new();
    for with in &booked {
        conflicts.push(slot_conflict(tx, &sight, date, slot, resource, with).await?);
    }
    Ok(slot_problem(conflicts))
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
/// or any resource. `except`: the series being changed.
async fn preview_capacity(
    tx: &mut TenantTx,
    body: &SeriesBody,
    rule: &Rule,
    exceptions: &[domain::dates::Date],
    resources: &[(Uuid, Option<Uuid>)],
    fixed: Option<&[DaySlot]>,
    except: Option<Uuid>,
) -> Result<Option<(CapacityView, Vec<Date>, Option<Vec<SlotConflict>>)>, Problem> {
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
    let policy = body.non_working_day.into();
    // A change rewrites the series' open tickets: their load is replaced,
    // those it leaves keep theirs, as the change itself counts them.
    let (rewritten, kept_dates) = match except {
        Some(id) => change_of(tx, id, rule, exceptions, policy, resources).await?,
        None => (Vec::new(), Vec::new()),
    };
    let checked = check_capacity(
        tx,
        rule,
        exceptions,
        policy,
        resources,
        minutes,
        &time_zone,
        except,
        &rewritten,
        &kept_dates,
        fixed,
    )
    .await?;
    let slots = match fixed {
        Some(_) => Some(slot_conflicts(tx, &checked, fixed, &time_zone, except).await?),
        None => None,
    };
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
        slots,
    )))
}

/// What changing the series `id` to `rule` for all its occurrences would
/// do to its tickets, without doing it (the preview of a change): the
/// tickets it rewrites, and the rule's dates of those it leaves as they
/// are. Nothing for a series not found.
async fn change_of(
    tx: &mut TenantTx,
    id: Uuid,
    rule: &Rule,
    exceptions: &[domain::dates::Date],
    policy: NonWorkingDay,
    resources: &[(Uuid, Option<Uuid>)],
) -> Result<(Vec<Uuid>, Vec<domain::dates::Date>), Problem> {
    let Some(series) = repo::find(tx, id).await? else {
        return Ok((Vec::new(), Vec::new()));
    };
    let today = local(repo::today_in(tx, &series.time_zone).await?)?;
    let content = infra::tickets::Content::of(tx, series.project_id).await?;
    let found = tickets::tickets_of(tx, id, &content).await?;
    let schedule = schedule_for(tx, rule, exceptions, policy, resources, &found, today).await?;
    let actions = edits::plan(
        &found.iter().map(|t| t.ticket).collect::<Vec<_>>(),
        today,
        today,
        Some(&schedule),
    );
    let kept_dates = kept(&found, &actions);
    let rewritten = found
        .iter()
        .filter(|t| !kept_dates.contains(&t.ticket.planned))
        .map(|t| t.issue.id)
        .collect();
    Ok((rewritten, kept_dates))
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

/// A form checked: what a series is made of (its priority and type read
/// from the form).
pub(crate) struct Valid {
    pub(crate) summary: String,
    pub(crate) duration: i32,
    pub(crate) time_zone: String,
    pub(crate) rule: Rule,
    pub(crate) exceptions: Vec<domain::dates::Date>,
    pub(crate) resources: Vec<(Uuid, Option<Uuid>)>,
    /// Its fixed time, if any (L11-US06).
    pub(crate) fixed: Option<Vec<DaySlot>>,
}

/// Checks `body` as a whole series of the project `node`; the field errors
/// otherwise.
pub(crate) async fn validated(tx: &mut TenantTx, node: &Node, body: &SeriesBody) -> Result<Valid, Problem> {
    let mut errors = Vec::new();
    let summary = body.summary.as_deref().map(str::trim).unwrap_or_default();
    if summary.is_empty() {
        errors.push(FieldError::new("summary", "required"));
    } else if summary.chars().count() > 255 {
        errors.push(FieldError::new("summary", "too_long"));
    }
    let duration = duration_of(body, &mut errors);
    let content = Content::of(tx, node.id).await?;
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
            if !repo::is_time_zone(tx, zone).await? {
                errors.push(FieldError::new("timeZone", "invalid"));
            }
            zone.clone()
        }
        None => {
            let account = tx.account_id();
            repo::time_zone_of(tx, account).await?
        }
    };
    let rule = rule_of(body);
    let mut fixed = None;
    match &rule {
        Err(problem) => errors.extend(problem.errors.iter().cloned()),
        Ok((rule, _)) => match fixed_of(body, rule) {
            Ok(found) => fixed = found,
            Err(found) => errors.extend(found),
        },
    }
    let resources = match resources_of(tx, &body.resource_ids).await {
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
    Ok(Valid {
        summary: summary.to_owned(),
        duration: fixed.as_deref().map_or(duration, longest),
        time_zone,
        rule,
        exceptions,
        resources,
        fixed,
    })
}

/// Takes the locks of `resources`' load, in the order of their ids, until
/// the end of the transaction.
pub(crate) async fn lock_resources(
    tx: &mut TenantTx,
    resources: &[(Uuid, Option<Uuid>)],
) -> Result<(), Problem> {
    let mut locked: Vec<Uuid> = resources.iter().map(|(id, _)| *id).collect();
    locked.sort_unstable();
    locked.dedup();
    for id in &locked {
        infra::overload::lock_resource(tx, *id).await?;
    }
    Ok(())
}

/// What the overload policy does with `checked`, `force` asked by a member
/// who may or may not (`forceable`): refused, or the days forced (none when
/// nothing was).
pub(crate) async fn decide_capacity(
    tx: &mut TenantTx,
    checked: &Checked,
    force: bool,
    forceable: bool,
) -> Result<Option<Vec<OverloadDay>>, Problem> {
    let overloads: Vec<Overload> = checked
        .conflicts
        .iter()
        .flat_map(|c| c.overloads.iter().copied())
        .collect();
    match overload_rules::decide(&checked.policy, overloads, force) {
        Outcome::Refused(_) => {
            let days = conflict_days(tx, &checked.conflicts).await?;
            Err(series_overload_problem(days, forceable))
        }
        Outcome::Forced(_) => Ok(Some(conflict_days(tx, &checked.conflicts).await?)),
        Outcome::Accepted | Outcome::Flagged(_) => Ok(None),
    }
}

/// The days forced, as events carry them.
pub(crate) fn forced_json(forced: Option<&Vec<OverloadDay>>) -> serde_json::Value {
    forced.map_or(serde_json::Value::Null, |days| {
        days.iter()
            .map(|d| {
                json!({
                    "date": d.date,
                    "resourceId": d.resource_id,
                    "plannedMinutes": d.planned_minutes,
                    "availableMinutes": d.available_minutes,
                    "limitMinutes": d.limit_minutes,
                })
            })
            .collect()
    })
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
        missed: Missed::parse(&series.missed).unwrap_or_default().into(),
        fixed_time: infra::time_slots::fixed_of(series.fixed_time.as_ref())
            .map(|slots| slots.iter().map(SlotBody::of).collect()),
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
        can_change: false,
    })
}

/// The duration of an occurrence in `body`, in minutes; the field errors
/// otherwise.
fn duration_of(body: &SeriesBody, errors: &mut Vec<FieldError>) -> i32 {
    // At a fixed time, the slots give it.
    if body.fixed_time.is_some() {
        if body.duration.is_some() {
            errors.push(FieldError::new("duration", "not_allowed"));
        } else if body.duration_minutes.is_some() {
            errors.push(FieldError::new("durationMinutes", "not_allowed"));
        }
        return 0;
    }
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
    security(("session" = []), ("bearer" = ["workload:read"])),
    operation_id = "previewRecurringSeries",
    summary = "The occurrences a recurrence gives",
    description = "Any member: the RRULE the form generates and its first occurrences from its \
                   start, on the working days of its first resource (the tenant's calendar without \
                   any), with its non-working day policy and exceptions. With a duration and \
                   resources, the capacity check over the series' horizon (its end, 12 months for \
                   an endless series): the days a resource would be beyond its capacity plus the \
                   tolerance, its occurrences marked. At a fixed time, each occurrence's slot and the \
                   slots overlapping another booking of their resource (`slots`), booked or to come \
                   from another series. Changing a series (`seriesId`), its own load and slots \
                   are left out. The summary and type are not read.",
    params(PreviewParams),
    request_body = SeriesBody,
    responses(
        (status = 200, description = "The occurrences", body = PreviewView),
        (status = 400, description = "`validation_failed`: `interval`, `monthDay`, `monthWeek`, `count`, `exceptions` `out_of_range`; `weekdays`, `monthDay`, `monthWeek`, `count` `not_allowed`; `monthWeek`, `monthWeekday` `required`; `endsOn` `before_start`; `resourceIds` (`too_many`, `duplicate`, `unknown_resource`); `fixedTime` (`required`, `not_allowed`), `fixedTime[i].start` `invalid`, `fixedTime[i].end` (`invalid`, `before_start`); or `invalid_query`: `limit`", body = ProblemBody, content_type = PROBLEM_JSON),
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
    let fixed = fixed_of(&body, &rule).map_err(Problem::validation)?;
    let resources = resources_of(&mut tx, &body.resource_ids).await?;
    // A series the member does not see is no series of theirs to change.
    let changed = match params.series_id {
        Some(id) => {
            let sight = Sight::of(&mut tx).await?;
            repo::find(&mut tx, id)
                .await?
                .filter(|series| sight.sees(series.project_id))
                .map(|series| series.id)
        }
        None => None,
    };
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
    let capacity = preview_capacity(
        &mut tx,
        &body,
        &rule,
        &exceptions,
        &resources,
        fixed.as_deref(),
        changed,
    )
    .await?;
    tx.commit().await?;
    let more = found.len() > limit;
    let (capacity, conflicting, slots) = match capacity {
        Some((view, dates, slots)) => (Some(view), dates, slots),
        None => (None, Vec::new(), None),
    };
    let occurrences = found[..found.len().min(limit)]
        .iter()
        .map(|o| {
            let date = sql(o.date)?;
            let slot = fixed.as_deref().and_then(|f| slot_of(f, o.planned));
            Ok(PreviewOccurrenceView {
                date,
                planned_date: sql(o.planned)?,
                conflict: conflicting.contains(&date),
                start: slot.map(|s| format_time(s.start)),
                end: slot.map(|s| format_time(s.end)),
                overlaps: slots
                    .as_ref()
                    .and_then(|found| found.iter().find(|c| c.date == date))
                    .cloned(),
            })
        })
        .collect::<Result<_, Problem>>()?;
    Ok(ApiJson(PreviewView {
        rule: rule.to_rrule(),
        occurrences,
        more,
        capacity,
        slots: slots.map(|mut conflicts| {
            let conflict_count = conflicts.len();
            conflicts.truncate(CONFLICTS_MAX);
            SlotCheckView {
                conflicts,
                conflict_count,
            }
        }),
    }))
}

/// `GET /api/v1/nodes/{id}/recurring-series`.
#[utoipa::path(
    get,
    path = "/nodes/{id}/recurring-series",
    tag = TAG,
    security(("session" = []), ("bearer" = ["workload:read"])),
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
            .map(|s| {
                view_of(s, &node, &resources, Vec::new()).map(|view| SeriesView {
                    can_change: can_create,
                    ..view
                })
            })
            .collect::<Result<_, _>>()?,
        can_create,
    }))
}

/// `POST /api/v1/nodes/{id}/recurring-series`: idempotent with `Idempotency-Key`.
#[utoipa::path(
    post,
    path = "/nodes/{id}/recurring-series",
    tag = TAG,
    security(("session" = []), ("bearer" = ["workload:write"])),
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
    params(
        ("id" = Uuid, Path, description = "Id of the project"),
        ("Idempotency-Key" = Option<String>, Header, description = "Unique key of this creation, 1 to 255 visible ASCII characters"),
    ),
    request_body = SeriesBody,
    responses(
        (status = 201, description = "The series, with its next occurrences", body = SeriesView, headers(
            ("ETag" = String, description = "Version of the series"),
            ("Location" = String, description = "URL of the series"),
        )),
        (status = 400, description = "`validation_failed`: those of the preview, and `summary` (`required`, `too_long`), `typeId` (`required`, `not_found`, `not_allowed`), `duration` (`required`, `invalid`, `out_of_range`, `not_allowed` at a fixed time), `durationMinutes` (`not_allowed`, `out_of_range`), `timeZone` `invalid`; `idempotency_key.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`permission.denied` (also `force` without `force_overload`), or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such project visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 422, description = "`idempotency_key.reused`: the key came with another request", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`node.archived`, `idempotency_key.in_flight`; `workload.overload` (blocking mode): the days a resource would be beyond its capacity plus tolerance, 100 at most, each with `resourceId` and `resourceName`; `time_slot.conflict`: at a fixed time, the slots overlapping another booking of their resource (`slots`), never forced", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<SeriesBody>,
) -> Result<Response, Problem> {
    let node = project(&state, &mut tx, id).await?;
    let operation = format!("POST /api/v1/nodes/{}/recurring-series", node.id);
    if !creates(&state, &mut tx, node.id).await? {
        return Err(Problem::new(ErrorCode::PermissionDenied)
            .with_detail("missing permission: create_ticket and assign_resources"));
    }
    let key = match idempotency::start(&mut tx, &headers, &operation, &body).await? {
        Start::Proceed(key) => key,
        Start::Replay(response) => return Ok(response),
    };
    ensure_changeable(&node)?;
    let Valid {
        summary,
        duration,
        time_zone,
        rule,
        exceptions,
        resources,
        fixed,
    } = validated(&mut tx, &node, &body).await?;

    // The resources' capacity over the series' horizon, under their locks
    // until the end of the transaction (L11-US03).
    let forceable = forces(&state, &mut tx, &node).await?;
    if body.force && !forceable {
        return Err(
            Problem::new(ErrorCode::PermissionDenied).with_detail("missing permission: force_overload")
        );
    }
    lock_resources(&mut tx, &resources).await?;
    let checked = check_capacity(
        &mut tx,
        &rule,
        &exceptions,
        body.non_working_day.into(),
        &resources,
        duration,
        &time_zone,
        None,
        &[],
        &[],
        fixed.as_deref(),
    )
    .await?;
    // A slot overlapping another booking is never forced (L11-US06).
    let overlapping = slot_conflicts(&mut tx, &checked, fixed.as_deref(), &time_zone, None).await?;
    if !overlapping.is_empty() {
        return Err(slot_problem(overlapping));
    }
    let forced = decide_capacity(&mut tx, &checked, body.force, forceable).await?;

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
            summary: &summary,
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
                "forcedOverloads": forced_json(forced.as_ref()),
            }),
            actor_id: Some(author),
        },
    )
    .await?;
    repo::set_missed(&mut tx, series.id, Missed::from(body.missed).as_str()).await?;
    repo::set_fixed_time(
        &mut tx,
        series.id,
        fixed.as_deref().map(infra::time_slots::fixed_json).as_ref(),
    )
    .await?;
    let series = repo::find(&mut tx, series.id)
        .await?
        .ok_or_else(|| Problem::new(ErrorCode::Internal))?;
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
    let (series_id, version) = (series.id, series.version);
    let view = SeriesView {
        can_change: true,
        ..view_of(series, &node, &stored, next)?
    };
    let location = format!("/api/v1/recurring-series/{series_id}");
    let response = idempotency::created(&mut tx, key.as_deref(), &view, location, version).await?;
    tx.commit().await?;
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
    security(("session" = []), ("bearer" = ["workload:read"])),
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
    let can_change = creates(&state, &mut tx, node.id).await? && !node.archived;
    tx.commit().await?;
    let version = series.version;
    let mut response = ApiJson(SeriesView {
        can_change,
        ..view_of(series, &node, &stored, next)?
    })
    .into_response();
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
    /// Edited on its own: changes of the series no longer touch it.
    detached: bool,
    /// Still open while its day has passed (L11-US05).
    late: bool,
    /// Closed automatically as not done, missed (L11-US05).
    not_done: bool,
}

/// Occurrences of a series.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeriesOccurrenceList)]
pub struct OccurrenceListView {
    items: Vec<OccurrenceTicketView>,
}

impl OccurrenceTicketView {
    fn of(found: infra::occurrences::Occurrence, status: StatusView, done: bool) -> Self {
        Self {
            late: !done && found.late_since.is_some(),
            not_done: found.not_done,
            status,
            assignee: person(found.assignee_id, found.assignee_name.as_ref()),
            id: found.id,
            key: found.key,
            summary: found.summary,
            date: found.date,
            occurrence_date: found.occurrence_date,
            detached: found.detached,
        }
    }
}

/// `GET /api/v1/recurring-series/{id}/occurrences`.
#[utoipa::path(
    get,
    path = "/recurring-series/{id}/occurrences",
    tag = TAG,
    security(("session" = []), ("bearer" = ["workload:read"])),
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
            let done = crate::issues::is_done(&content, found.status_id);
            OccurrenceTicketView::of(found, status, done)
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
    security(("session" = []), ("bearer" = ["workload:read"])),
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

/// Which occurrences a change or a deletion applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = SeriesEditScope)]
pub enum ScopeView {
    /// The occurrence of `occurrenceDate` only.
    This,
    /// From `occurrenceDate` on: the series is split, or ends the day before.
    Following,
    /// The whole series, from today on.
    All,
}

impl From<ScopeView> for Scope {
    fn from(view: ScopeView) -> Self {
        match view {
            ScopeView::This => Self::This,
            ScopeView::Following => Self::Following,
            ScopeView::All => Self::All,
        }
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct ScopeParams {
    #[param(inline)]
    scope: ScopeView,
    /// `this`: the rule's date of the occurrence; `following`: the first
    /// day concerned, today or later.
    #[param(value_type = Option<String>, format = Date)]
    occurrence_date: Option<Date>,
}

/// The series `id`, its project and its rule, if the member sees it and
/// may change it; it locked, its version as `If-Match` expects.
async fn changeable(
    state: &AppState,
    tx: &mut TenantTx,
    headers: &HeaderMap,
    id: Uuid,
) -> Result<(Series, Node, Rule), Problem> {
    let not_found = || Problem::new(ErrorCode::NotFound).with_detail("no such recurring series");
    let series = repo::find(tx, id).await?.ok_or_else(not_found)?;
    let node = project(state, tx, series.project_id)
        .await
        .map_err(|_| not_found())?;
    if !creates(state, tx, node.id).await? {
        return Err(Problem::new(ErrorCode::PermissionDenied)
            .with_detail("missing permission: create_ticket and assign_resources"));
    }
    ensure_changeable(&node)?;
    let if_match = require_if_match(headers)?;
    let version = repo::lock(tx, id).await?.ok_or_else(not_found)?;
    if if_match.versions().is_some_and(|v| !v.contains(&version)) {
        return Err(
            Problem::new(ErrorCode::PreconditionFailed).with_detail("the series changed since this version")
        );
    }
    let series = repo::find(tx, id).await?.ok_or_else(not_found)?;
    let rule = Rule::parse(&series.rrule, local(series.starts_on)?)
        .ok_or_else(|| Problem::new(ErrorCode::Internal))?;
    Ok((series, node, rule))
}

/// The day a scope starts from: `occurrenceDate`, required for `this` and
/// `following`, today or later for `following`.
fn scope_date(
    params: &ScopeParams,
    today: domain::dates::Date,
) -> Result<Option<domain::dates::Date>, Problem> {
    let field = |code: &'static str| Problem::validation(vec![FieldError::new("occurrenceDate", code)]);
    match (params.scope, params.occurrence_date) {
        (ScopeView::All, _) => Ok(None),
        (_, None) => Err(field("required")),
        (ScopeView::Following, Some(date)) if local(date)? < today => Err(field("in_the_past")),
        (_, Some(date)) => Ok(Some(local(date)?)),
    }
}

/// The resources as the occurrences take them (all active, checked).
fn series_resources(series: Uuid, resources: &[(Uuid, Option<Uuid>)]) -> Vec<SeriesResource> {
    resources
        .iter()
        .map(|(id, calendar)| SeriesResource {
            series_id: series,
            resource_id: *id,
            display_name: String::new(),
            calendar_id: *calendar,
            active: true,
        })
        .collect()
}

/// The member of the first of `resources`, if any.
async fn assignee_of(tx: &mut TenantTx, resources: &[(Uuid, Option<Uuid>)]) -> Result<Option<Uuid>, Problem> {
    let Some((first, _)) = resources.first() else {
        return Ok(None);
    };
    Ok(infra::resources::find(tx, *first)
        .await?
        .filter(|r| r.active)
        .and_then(|r| r.account_id))
}

/// Applies `actions` to `found` (the series' tickets): removed ones are
/// gone already; updated ones take `values` (the slot of their rule date at
/// the fixed time `fixed`), moved to `series` when given; detached ones
/// stay as they are. A slot that cannot be booked refuses it all.
#[allow(clippy::too_many_arguments)]
async fn apply(
    tx: &mut TenantTx,
    content: &infra::tickets::Content,
    found: &[OccurrenceTicket],
    actions: &[Action],
    values: &Values<'_>,
    series: Option<Uuid>,
    fixed: Option<&[DaySlot]>,
) -> Result<(), Problem> {
    let author = tx.author();
    let account = tx.account_id();
    for action in actions {
        let planned = match action {
            Action::Update { planned, .. } | Action::Detach { planned } | Action::Remove { planned } => {
                *planned
            }
        };
        let Some(ticket) = found.iter().find(|t| t.ticket.planned == planned) else {
            continue;
        };
        match action {
            Action::Update { date, .. } => {
                infra::issues::lock(tx, ticket.issue.id).await?;
                let slot = fixed.and_then(|f| slot_of(f, planned));
                let updated = tickets::update(
                    tx,
                    author,
                    account,
                    content,
                    ticket.issue.clone(),
                    &Values { slot, ..*values },
                    sql(*date)?,
                    series,
                )
                .await?;
                if let (Some((resource, period)), Some(slot)) = (updated.overlapping, slot) {
                    return Err(overlap_problem(tx, *date, slot, resource, period).await?);
                }
            }
            Action::Detach { .. } => {
                tickets::detach(tx, ticket.issue.id, author).await?;
            }
            Action::Remove { .. } => {}
        }
    }
    Ok(())
}

/// Clears what `actions` replace before the capacity check: the tickets to
/// remove, and the assignments of those to update (their load comes back
/// with the new values). The series' own future load goes too.
async fn clear_for(
    tx: &mut TenantTx,
    series: Uuid,
    found: &[OccurrenceTicket],
    actions: &[Action],
) -> Result<(), Problem> {
    let account = Some(tx.account_id());
    series_load::clear(tx, series).await?;
    for action in actions {
        let (planned, remove) = match action {
            Action::Update { planned, .. } => (*planned, false),
            Action::Remove { planned } => (*planned, true),
            Action::Detach { .. } => continue,
        };
        let Some(ticket) = found.iter().find(|t| t.ticket.planned == planned) else {
            continue;
        };
        if remove {
            tickets::remove(tx, &ticket.issue, account).await?;
        } else {
            for assignment in infra::assignments::of_issue(tx, ticket.issue.id).await? {
                let _ = infra::assignments::delete(tx, assignment.id, None, account).await?;
            }
        }
    }
    Ok(())
}

/// The new schedule of `rule` up to the last day `found` or the window
/// reaches, on the working days of the first of `resources`.
async fn schedule_for(
    tx: &mut TenantTx,
    rule: &Rule,
    exceptions: &[domain::dates::Date],
    policy: NonWorkingDay,
    resources: &[(Uuid, Option<Uuid>)],
    found: &[OccurrenceTicket],
    today: domain::dates::Date,
) -> Result<Vec<Occurrence>, Problem> {
    let window = infra::occurrences::window_days(tx).await?;
    let last = found
        .iter()
        .map(|t| t.ticket.planned.max(t.ticket.date))
        .max()
        .unwrap_or(today)
        .max(today.add_days(window));
    occurrences(
        tx,
        rule,
        exceptions,
        policy,
        resources,
        last.add_days(rules::MAX_MOVE_DAYS),
        usize::MAX,
    )
    .await
}

/// The rule's dates of the tickets that keep their own load: those no
/// change touches.
fn kept(found: &[OccurrenceTicket], actions: &[Action]) -> Vec<domain::dates::Date> {
    found
        .iter()
        .map(|t| t.ticket.planned)
        .filter(|planned| {
            !actions.iter().any(|a| match a {
                Action::Update { planned: p, .. } | Action::Remove { planned: p } => p == planned,
                Action::Detach { .. } => false,
            })
        })
        .collect()
}

/// `PATCH /api/v1/recurring-series/{id}`: requires `If-Match`.
#[utoipa::path(
    patch,
    path = "/recurring-series/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["workload:write"])),
    operation_id = "updateRecurringSeries",
    summary = "Change a recurring series: this occurrence, this and the following ones, or all",
    description = "Members with `create_ticket` and `assign_resources` on its project. The body is \
                   the whole series, as on creation. `this`: the ticket of `occurrenceDate` takes its \
                   title, type, priority, assignee and assignments, and is detached from the series. \
                   `following`: the series ends the day before `occurrenceDate` and a new series \
                   takes the values from there (its first date from then on). `all`: the series \
                   takes the values. Then each open occurrence from then on, neither past nor \
                   detached, takes them (moved to its new day), or, when the rule no longer holds \
                   it, is deleted if nobody worked on it (comment, time, attachment, link, sub-task, \
                   sprint, status) and detached otherwise. The capacity is checked over the new \
                   horizon as on creation. Writes `series.updated`; the missing occurrences are \
                   created by the worker.",
    params(
        ("id" = Uuid, Path, description = "Id of the series"),
        ScopeParams,
        ("If-Match" = String, Header, description = "ETag of the version being replaced, or `*`"),
    ),
    request_body = SeriesBody,
    responses(
        (status = 200, description = "The series as it now is: the new one for `following`, the same otherwise", body = SeriesView, headers(
            ("ETag" = String, description = "Version of the series"),
        )),
        (status = 400, description = "`validation_failed`: those of a creation, and `occurrenceDate` (`required`, `in_the_past`, `not_found`, `not_changeable`)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`permission.denied` (also `force` without `force_overload`), or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such series visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`node.archived`; `workload.overload` and `time_slot.conflict` as on creation", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The series changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(params): ApiQuery<ScopeParams>,
    ApiJson(body): ApiJson<SeriesBody>,
) -> Result<Response, Problem> {
    let (series, node, old_rule) = changeable(&state, &mut tx, &headers, id).await?;
    let Valid {
        summary,
        duration,
        time_zone,
        rule,
        exceptions,
        resources,
        fixed,
    } = validated(&mut tx, &node, &body).await?;
    let today = local(repo::today_in(&mut tx, &series.time_zone).await?)?;
    let at = scope_date(&params, today)?;
    let forceable = forces(&state, &mut tx, &node).await?;
    if body.force && !forceable {
        return Err(
            Problem::new(ErrorCode::PermissionDenied).with_detail("missing permission: force_overload")
        );
    }
    let content = infra::tickets::Content::of(&mut tx, node.id).await?;
    let found = tickets::tickets_of(&mut tx, id, &content).await?;
    let old_resources: Vec<(Uuid, Option<Uuid>)> = repo::resources_of(&mut tx, &[id])
        .await?
        .into_iter()
        .map(|r| (r.resource_id, r.calendar_id))
        .collect();
    lock_resources(
        &mut tx,
        &[old_resources.as_slice(), resources.as_slice()].concat(),
    )
    .await?;
    let policy: NonWorkingDay = body.non_working_day.into();
    let priority = body
        .priority
        .map_or(domain::issues::Priority::default(), Into::into);
    let type_id = body.type_id.unwrap_or_default();
    let assignee = assignee_of(&mut tx, &resources).await?;
    let stored_resources = series_resources(id, &resources);
    let values = Values {
        summary: &summary,
        type_id,
        priority,
        assignee,
        resources: &stored_resources,
        minutes: duration,
        slot: None,
        time_zone: &time_zone,
    };
    let author = tx.account_id();
    let exception_dates = exceptions
        .iter()
        .map(|d| sql(*d))
        .collect::<Result<Vec<_>, _>>()?;
    let resource_ids: Vec<Uuid> = resources.iter().map(|(r, _)| *r).collect();
    let mut scope: Scope = params.scope.into();
    // A split from the series' start is the whole series.
    if scope == Scope::Following && at.is_some_and(|at| edits::split_end(&old_rule, at).is_none()) {
        scope = Scope::All;
    }

    let (result, new_series) = match scope {
        Scope::This => {
            let at = at.ok_or_else(|| Problem::new(ErrorCode::Internal))?;
            let field =
                |code: &'static str| Problem::validation(vec![FieldError::new("occurrenceDate", code)]);
            let ticket = found
                .iter()
                .find(|t| t.ticket.planned == at)
                .ok_or_else(|| field("not_found"))?;
            if !ticket.ticket.changeable(today) {
                return Err(field("not_changeable"));
            }
            infra::issues::lock(&mut tx, ticket.issue.id).await?;
            let actor = tx.author();
            let slot = fixed.as_deref().and_then(|f| slot_of(f, ticket.ticket.planned));
            let updated = tickets::update(
                &mut tx,
                actor,
                author,
                &content,
                ticket.issue.clone(),
                &Values { slot, ..values },
                sql(ticket.ticket.date)?,
                None,
            )
            .await?;
            if let (Some((resource, period)), Some(slot)) = (updated.overlapping, slot) {
                return Err(overlap_problem(&mut tx, ticket.ticket.date, slot, resource, period).await?);
            }
            tickets::detach(&mut tx, ticket.issue.id, actor).await?;
            (series.clone(), None)
        }
        Scope::All => {
            let schedule =
                schedule_for(&mut tx, &rule, &exceptions, policy, &resources, &found, today).await?;
            let actions = edits::plan(
                &found.iter().map(|t| t.ticket).collect::<Vec<_>>(),
                today,
                today,
                Some(&schedule),
            );
            clear_for(&mut tx, id, &found, &actions).await?;
            let checked = check_capacity(
                &mut tx,
                &rule,
                &exceptions,
                policy,
                &resources,
                duration,
                &time_zone,
                Some(id),
                &[],
                &kept(&found, &actions),
                fixed.as_deref(),
            )
            .await?;
            let overlapping =
                slot_conflicts(&mut tx, &checked, fixed.as_deref(), &time_zone, Some(id)).await?;
            if !overlapping.is_empty() {
                return Err(slot_problem(overlapping));
            }
            let forced = decide_capacity(&mut tx, &checked, body.force, forceable).await?;
            repo::update(
                &mut tx,
                id,
                &NewSeries {
                    id,
                    project_id: node.id,
                    summary: &summary,
                    type_id,
                    priority: priority.as_str(),
                    rrule: &rule.to_rrule(),
                    starts_on: sql(rule.start)?,
                    time_zone: &time_zone,
                    exception_dates: &exception_dates,
                    duration_minutes: duration,
                    non_working_day: policy.as_str(),
                    created_by: author,
                    resources: &resource_ids,
                },
            )
            .await?;
            repo::set_missed(&mut tx, id, Missed::from(body.missed).as_str()).await?;
            repo::set_fixed_time(
                &mut tx,
                id,
                fixed.as_deref().map(infra::time_slots::fixed_json).as_ref(),
            )
            .await?;
            let updated = repo::find(&mut tx, id)
                .await?
                .ok_or_else(|| Problem::new(ErrorCode::Internal))?;
            apply(
                &mut tx,
                &content,
                &found,
                &actions,
                &values,
                None,
                fixed.as_deref(),
            )
            .await?;
            series_load::refresh(&mut tx, id).await?;
            infra::occurrences::queue(&mut tx, Some(id)).await?;
            trace_forced(&mut tx, id, forced.as_ref());
            (updated, None)
        }
        Scope::Following => {
            let at = at.ok_or_else(|| Problem::new(ErrorCode::Internal))?;
            let old_end = edits::split_end(&old_rule, at).ok_or_else(|| Problem::new(ErrorCode::Internal))?;
            let Some(new_rule) = edits::split_rule(&rule, at) else {
                return Err(Problem::validation(vec![FieldError::new(
                    "occurrenceDate",
                    "not_found",
                )]));
            };
            let schedule =
                schedule_for(&mut tx, &new_rule, &exceptions, policy, &resources, &found, today).await?;
            let actions = edits::plan(
                &found.iter().map(|t| t.ticket).collect::<Vec<_>>(),
                at,
                today,
                Some(&schedule),
            );
            clear_for(&mut tx, id, &found, &actions).await?;
            let materialized: Vec<domain::dates::Date> =
                kept(&found, &actions).into_iter().filter(|d| *d >= at).collect();
            let checked = check_capacity(
                &mut tx,
                &new_rule,
                &exceptions,
                policy,
                &resources,
                duration,
                &time_zone,
                Some(id),
                &[],
                &materialized,
                fixed.as_deref(),
            )
            .await?;
            let overlapping =
                slot_conflicts(&mut tx, &checked, fixed.as_deref(), &time_zone, Some(id)).await?;
            if !overlapping.is_empty() {
                return Err(slot_problem(overlapping));
            }
            let forced = decide_capacity(&mut tx, &checked, body.force, forceable).await?;
            // The series ends the day before; its removed dates stay with it.
            let ended = Rule {
                end: old_end,
                ..old_rule.clone()
            };
            repo::set_rule(&mut tx, id, &ended.to_rrule(), &series.exception_dates).await?;
            let new_exceptions: Vec<Date> = exception_dates
                .iter()
                .copied()
                .filter(|d| local(*d).is_ok_and(|d| d >= new_rule.start))
                .collect();
            let created = repo::insert(
                &mut tx,
                &NewSeries {
                    id: infra::id::new_id(),
                    project_id: node.id,
                    summary: &summary,
                    type_id,
                    priority: priority.as_str(),
                    rrule: &new_rule.to_rrule(),
                    starts_on: sql(new_rule.start)?,
                    time_zone: &time_zone,
                    exception_dates: &new_exceptions,
                    duration_minutes: duration,
                    non_working_day: policy.as_str(),
                    created_by: author,
                    resources: &resource_ids,
                },
            )
            .await?;
            repo::set_split_from(&mut tx, created.id, id).await?;
            repo::set_missed(&mut tx, created.id, Missed::from(body.missed).as_str()).await?;
            repo::set_fixed_time(
                &mut tx,
                created.id,
                fixed.as_deref().map(infra::time_slots::fixed_json).as_ref(),
            )
            .await?;
            let values = Values {
                resources: &series_resources(created.id, &resources),
                ..values
            };
            apply(
                &mut tx,
                &content,
                &found,
                &actions,
                &values,
                Some(created.id),
                fixed.as_deref(),
            )
            .await?;
            series_load::refresh(&mut tx, id).await?;
            series_load::refresh(&mut tx, created.id).await?;
            infra::occurrences::queue(&mut tx, Some(created.id)).await?;
            trace_forced(&mut tx, created.id, forced.as_ref());
            let created = repo::find(&mut tx, created.id)
                .await?
                .ok_or_else(|| Problem::new(ErrorCode::Internal))?;
            (created, Some(id))
        }
    };
    infra::outbox::record(
        &mut tx,
        &infra::outbox::Event {
            kind: "series.updated",
            aggregate_type: "recurring_series",
            aggregate_id: id,
            payload: json!({
                "seriesId": id,
                "projectId": node.id,
                "scope": scope.as_str(),
                "occurrenceDate": params.occurrence_date,
                "newSeriesId": new_series.map(|_| result.id),
            }),
            actor_id: Some(author),
        },
    )
    .await?;
    let origin = tx.author().origin;
    tracing::info!(target: "audit", actor = %author, origin = origin.as_str(), series = %id, scope = scope.as_str(), "recurring series changed");
    let result_rule = Rule::parse(&result.rrule, local(result.starts_on)?)
        .ok_or_else(|| Problem::new(ErrorCode::Internal))?;
    let result_exceptions = result
        .exception_dates
        .iter()
        .map(|d| local(*d))
        .collect::<Result<Vec<_>, _>>()?;
    let next = next_occurrences(&mut tx, &result, &result_rule, &result_exceptions, &resources).await?;
    let stored = repo::resources_of(&mut tx, &[result.id]).await?;
    tx.commit().await?;
    let version = result.version;
    let mut response = ApiJson(SeriesView {
        can_change: true,
        ..view_of(result, &node, &stored, next)?
    })
    .into_response();
    response.headers_mut().insert(header::ETAG, etag(version));
    Ok(response)
}

/// Traces an overload forced by the series `id`.
fn trace_forced(tx: &mut TenantTx, id: Uuid, forced: Option<&Vec<OverloadDay>>) {
    if let Some(days) = forced {
        let author = tx.account_id();
        let origin = tx.author().origin;
        tracing::info!(target: "audit", actor = %author, origin = origin.as_str(), series = %id,
                       days = days.len(), "overload forced by a recurring series");
    }
}

/// `DELETE /api/v1/recurring-series/{id}`: requires `If-Match`.
#[utoipa::path(
    delete,
    path = "/recurring-series/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["workload:write"])),
    operation_id = "deleteRecurringSeries",
    summary = "Delete a recurring series: this occurrence, this and the following ones, or all",
    description = "Members with `create_ticket` and `assign_resources` on its project. `this`: the \
                   date of `occurrenceDate` leaves the series. `following`: the series ends the day \
                   before `occurrenceDate`. `all`: the series is deleted, its past tickets kept \
                   without it. Each open occurrence concerned, neither past nor detached, is deleted \
                   if nobody worked on it, detached otherwise. Writes `series.deleted`.",
    params(
        ("id" = Uuid, Path, description = "Id of the series"),
        ScopeParams,
        ("If-Match" = String, Header, description = "ETag of the version being deleted, or `*`"),
    ),
    responses(
        (status = 204, description = "Deleted"),
        (status = 400, description = "`validation_failed`: `occurrenceDate` (`required`, `in_the_past`, `not_changeable`)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`permission.denied`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such series visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`node.archived`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The series changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(params): ApiQuery<ScopeParams>,
) -> Result<StatusCode, Problem> {
    let (series, node, rule) = changeable(&state, &mut tx, &headers, id).await?;
    let today = local(repo::today_in(&mut tx, &series.time_zone).await?)?;
    let at = scope_date(&params, today)?;
    let content = infra::tickets::Content::of(&mut tx, node.id).await?;
    let found = tickets::tickets_of(&mut tx, id, &content).await?;
    let all: Vec<_> = found.iter().map(|t| t.ticket).collect();
    let mut scope: Scope = params.scope.into();
    if scope == Scope::Following && at.is_some_and(|at| edits::split_end(&rule, at).is_none()) {
        scope = Scope::All;
    }
    let author = tx.author();
    let account = tx.account_id();
    let actions = match scope {
        Scope::This => {
            let at = at.ok_or_else(|| Problem::new(ErrorCode::Internal))?;
            let ticket = found.iter().find(|t| t.ticket.planned == at);
            if ticket.is_some_and(|t| !t.ticket.changeable(today)) {
                return Err(Problem::validation(vec![FieldError::new(
                    "occurrenceDate",
                    "not_changeable",
                )]));
            }
            let mut removed = series.exception_dates.clone();
            removed.push(sql(at)?);
            removed.sort();
            removed.dedup();
            repo::set_rule(&mut tx, id, &series.rrule, &removed).await?;
            ticket
                .map(|t| edits::plan(&[t.ticket], at, today, None))
                .unwrap_or_default()
        }
        Scope::Following => {
            let at = at.ok_or_else(|| Problem::new(ErrorCode::Internal))?;
            let end = edits::split_end(&rule, at).ok_or_else(|| Problem::new(ErrorCode::Internal))?;
            repo::set_rule(
                &mut tx,
                id,
                &Rule { end, ..rule.clone() }.to_rrule(),
                &series.exception_dates,
            )
            .await?;
            edits::plan(&all, at, today, None)
        }
        Scope::All => edits::plan(&all, today, today, None),
    };
    for action in &actions {
        let (Action::Remove { planned } | Action::Detach { planned } | Action::Update { planned, .. }) =
            action;
        let Some(ticket) = found.iter().find(|t| t.ticket.planned == *planned) else {
            continue;
        };
        match action {
            Action::Remove { .. } => tickets::remove(&mut tx, &ticket.issue, Some(account)).await?,
            Action::Detach { .. } => {
                tickets::detach(&mut tx, ticket.issue.id, author).await?;
            }
            Action::Update { .. } => {}
        }
    }
    if scope == Scope::All {
        // Its future load goes, the weeks and months it touched marked.
        series_load::clear(&mut tx, id).await?;
        repo::delete(&mut tx, id).await?;
    } else {
        series_load::refresh(&mut tx, id).await?;
    }
    infra::outbox::record(
        &mut tx,
        &infra::outbox::Event {
            kind: "series.deleted",
            aggregate_type: "recurring_series",
            aggregate_id: id,
            payload: json!({
                "seriesId": id,
                "projectId": node.id,
                "scope": scope.as_str(),
                "occurrenceDate": params.occurrence_date,
            }),
            actor_id: Some(account),
        },
    )
    .await?;
    tracing::info!(target: "audit", actor = %account, origin = author.origin.as_str(), series = %id, scope = scope.as_str(), "recurring series deleted");
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;

    fn params(scope: ScopeView, occurrence_date: Option<Date>) -> ScopeParams {
        ScopeParams {
            scope,
            occurrence_date,
        }
    }

    fn fields(problem: &Problem) -> Vec<(String, String)> {
        problem
            .errors
            .iter()
            .map(|e| (e.field.clone(), e.code.to_string()))
            .collect()
    }

    #[test]
    fn a_scope_takes_the_date_it_needs() {
        let today = domain::dates::Date::from_ymd(2027, 2, 3).unwrap_or_else(|| panic!("date"));
        // All: no date needed, one given is ignored.
        assert_eq!(scope_date(&params(ScopeView::All, None), today).ok(), Some(None));
        assert_eq!(
            scope_date(&params(ScopeView::All, Some(date!(2020 - 01 - 01))), today).ok(),
            Some(None)
        );
        // This and following: required.
        for scope in [ScopeView::This, ScopeView::Following] {
            let refused = scope_date(&params(scope, None), today)
                .err()
                .unwrap_or_else(|| panic!("refused"));
            assert_eq!(
                fields(&refused),
                [("occurrenceDate".to_owned(), "required".to_owned())]
            );
        }
        // Following: not before today; this: any occurrence's date.
        let past = Some(date!(2027 - 02 - 01));
        let refused = scope_date(&params(ScopeView::Following, past), today)
            .err()
            .unwrap_or_else(|| panic!("past"));
        assert_eq!(
            fields(&refused),
            [("occurrenceDate".to_owned(), "in_the_past".to_owned())]
        );
        assert_eq!(
            scope_date(&params(ScopeView::This, past), today)
                .ok()
                .flatten()
                .map(|d| d.to_string()),
            Some("2027-02-01".to_owned())
        );
        assert_eq!(
            scope_date(&params(ScopeView::Following, Some(date!(2027 - 02 - 03))), today)
                .ok()
                .flatten()
                .map(|d| d.to_string()),
            Some("2027-02-03".to_owned())
        );
    }

    #[test]
    fn scopes_reach_the_domain() {
        assert_eq!(Scope::from(ScopeView::This), Scope::This);
        assert_eq!(Scope::from(ScopeView::Following), Scope::Following);
        assert_eq!(Scope::from(ScopeView::All), Scope::All);
        let parsed: ScopeParams =
            serde_json::from_value(json!({"scope": "following", "occurrenceDate": "2027-02-08"}))
                .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            (parsed.scope, parsed.occurrence_date),
            (ScopeView::Following, Some(date!(2027 - 02 - 08)))
        );
        assert!(serde_json::from_value::<ScopeParams>(json!({"scope": "every"})).is_err());
    }
}
