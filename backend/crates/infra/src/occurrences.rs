//! The occurrences of recurring series as tickets (specification §9,
//! L11-US02).
//!
//! [`materialize`] creates, for each series of the current tenant (or one
//! of them), the tickets of its occurrences from today to today plus the
//! tenant's window (`tenant.occurrence_window_days`), in the series' time
//! zone; none for the past. Each occurrence is a ticket of the series'
//! project with its summary, type, priority and field values, its date as
//! start and due date, and the rule's date it comes from
//! (`issue.occurrence_date`, one ticket per series and date): a run
//! creates the missing ones only, so it is safe to repeat, and the series
//! row is locked meanwhile so that two workers never create the same one.
//!
//! - The ticket's assignee is the member the series' first resource is, if
//!   any; its reporter, whoever created the series (a series whose creator
//!   is gone creates nothing). History and outbox record it as the system's.
//! - Each resource gets an assignment of the occurrence's whole duration on
//!   its day, provisional when it would overload the resource; none when
//!   the day is not a working day of that resource.
//! - A fixed-time series (L11-US06) gives the assignment the length of the
//!   occurrence's slot, and books the slot for the resource
//!   (`crate::time_slots`). A slot that overlaps another booking of the
//!   resource is not booked (the ticket and its assignment are kept): the
//!   save of the series checked it, only a race gets there; it is logged.
//!
//! [`MATERIALIZE_JOB`] runs it: queued when a series is saved or the window
//! changes, and every day by the worker (`queue_daily`). Each run also
//! refreshes the series' future load (`crate::series_load`).

use domain::assignments::{Mode, Segment};
use domain::audit::{Action, Origin};
use domain::recurrence::{self as rules, NonWorkingDay, Rule};
use sqlx::postgres::PgConnection;
use time::Date;
use uuid::Uuid;

use crate::assignments::{self, AssignmentInput, StoredSegment};
use crate::audit::{self, Author, Entry};
use crate::capacity::{local_date, sql_date};
use crate::issues::{self, NewIssue};
use crate::recurring_series::{self as series_repo, Series, SeriesResource};
use crate::tickets::Content;

/// Creates the missing occurrence tickets of the tenant's series, or of
/// one: payload `{"seriesId": …}` or `{}`.
pub const MATERIALIZE_JOB: &str = "series.materialize";

/// The payload of [`MATERIALIZE_JOB`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterializeJob {
    /// One series; none: all of the tenant's.
    #[serde(default)]
    pub series_id: Option<Uuid>,
}

/// What a run did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Materialized {
    pub series: usize,
    pub tickets: usize,
    pub assignments: usize,
    /// Assignments left provisional: they would overload their resource.
    pub provisional: usize,
    /// Fixed time slots booked (L11-US06)…
    pub slots: usize,
    /// …and those not booked: they overlap another booking.
    pub overlapping: usize,
}

/// The days from `today` to the tenant's window ahead, included.
pub fn window(today: domain::dates::Date, days: i32) -> (domain::dates::Date, domain::dates::Date) {
    (today, today.add_days(days.max(0)))
}

/// The tenant's window, in days.
pub async fn window_days(conn: &mut PgConnection) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar!("SELECT occurrence_window_days FROM tenant WHERE id = app_current_tenant()")
        .fetch_one(conn)
        .await
}

/// Queues [`MATERIALIZE_JOB`] for the current tenant (`series`: one series,
/// else all).
pub async fn queue(conn: &mut PgConnection, series: Option<Uuid>) -> Result<Uuid, sqlx::Error> {
    let payload = serde_json::to_value(MaterializeJob { series_id: series }).unwrap_or_default();
    crate::jobs::enqueue(conn, MATERIALIZE_JOB, &payload).await
}

/// Queues a run for every tenant with series, unless one is waiting; how
/// many were queued. The worker calls it every day.
pub async fn queue_daily(conn: &mut PgConnection) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar!(r#"SELECT app_queue_series_materialization() AS "queued!""#)
        .fetch_one(conn)
        .await
}

/// Creates the missing occurrence tickets of `series` (all the tenant's
/// series when `None`).
pub async fn materialize(conn: &mut PgConnection, series: Option<Uuid>) -> Result<Materialized, sqlx::Error> {
    let days = window_days(conn).await?;
    let ids: Vec<Uuid> = match series {
        Some(id) => vec![id],
        None => {
            sqlx::query_scalar!("SELECT id FROM recurring_series ORDER BY created_at, id")
                .fetch_all(&mut *conn)
                .await?
        }
    };
    let mut done = Materialized::default();
    for id in ids {
        // Locked until the transaction ends: one run at a time per series.
        let locked = sqlx::query_scalar!("SELECT id FROM recurring_series WHERE id = $1 FOR UPDATE", id)
            .fetch_optional(&mut *conn)
            .await?;
        if locked.is_none() {
            continue;
        }
        let Some(found) = series_repo::find(conn, id).await? else {
            continue;
        };
        // Its future load goes while tickets are created (never counted
        // twice, nor against its own occurrences), and comes back for the
        // occurrences left, the horizon rolled on (L11-US03).
        crate::series_load::clear(conn, id).await?;
        let one = materialize_one(conn, &found, days).await?;
        crate::series_load::refresh(conn, id).await?;
        done.series += 1;
        done.tickets += one.tickets;
        done.assignments += one.assignments;
        done.provisional += one.provisional;
        done.slots += one.slots;
        done.overlapping += one.overlapping;
    }
    Ok(done)
}

fn local(date: Date) -> Option<domain::dates::Date> {
    local_date(date)
}

async fn materialize_one(
    conn: &mut PgConnection,
    series: &Series,
    days: i32,
) -> Result<Materialized, sqlx::Error> {
    let mut done = Materialized::default();
    let Some(start) = local(series.starts_on) else {
        return Ok(done);
    };
    let Some(rule) = Rule::parse(&series.rrule, start) else {
        tracing::warn!(series = %series.id, rule = %series.rrule, "recurring series with an unreadable rule");
        return Ok(done);
    };
    let Some(reporter) = series.created_by else {
        return Ok(done);
    };
    let Some(today) = local(series_repo::today_in(conn, &series.time_zone).await?) else {
        return Ok(done);
    };
    let (from, through) = window(today, days);
    let exceptions: Vec<domain::dates::Date> =
        series.exception_dates.iter().filter_map(|d| local(*d)).collect();
    let policy = NonWorkingDay::parse(&series.non_working_day).unwrap_or(NonWorkingDay::Next);
    let resources = series_repo::resources_of(conn, &[series.id]).await?;
    let first = resources.first().map(|r| (r.resource_id, r.calendar_id));
    let (Some(load_from), Some(load_to)) = (
        sql_date(
            rule.start
                .add_days(-rules::MAX_MOVE_DAYS)
                .max(from.add_days(-rules::MAX_MOVE_DAYS)),
        ),
        sql_date(through.add_days(rules::MAX_MOVE_DAYS)),
    ) else {
        return Ok(done);
    };
    let calendars: Vec<(Uuid, Option<Uuid>)> =
        resources.iter().map(|r| (r.resource_id, r.calendar_id)).collect();
    let inputs = crate::day_capacity::load(conn, &calendars, load_from, load_to).await?;
    let occurrences = {
        let levels = match first {
            Some((id, _)) => inputs.levels(id),
            None => inputs.tenant_levels(),
        };
        let calendar = first
            .and_then(|(id, _)| inputs.calendar(id, &levels))
            .unwrap_or_else(|| inputs.default_calendar(&levels));
        rules::schedule(
            &rule,
            &exceptions,
            policy,
            |date| calendar.day(date).scheduled > 0,
            through,
            usize::MAX,
        )
    };
    let existing: Vec<Date> = sqlx::query_scalar!(
        r#"SELECT occurrence_date AS "date!" FROM issue WHERE series_id = $1 AND occurrence_date IS NOT NULL"#,
        series.id
    )
    .fetch_all(&mut *conn)
    .await?;
    let missing: Vec<(Date, Date)> = occurrences
        .iter()
        .filter(|o| o.date >= from)
        .filter_map(|o| Some((sql_date(o.date)?, sql_date(o.planned)?)))
        .filter(|(_, planned)| !existing.contains(planned))
        .collect();
    if missing.is_empty() {
        return Ok(done);
    }

    let content = match Content::of(conn, series.project_id).await {
        Ok(content) => content,
        Err(crate::tickets::ContentError::Database(err)) => return Err(err),
        Err(crate::tickets::ContentError::NotFound) => return Ok(done),
    };
    let Some(issue_type) = content.types.iter().find(|t| t.item_id == series.type_id) else {
        tracing::warn!(series = %series.id, "recurring series of a type its project no longer has");
        return Ok(done);
    };
    let Some(status) = issue_type
        .workflow_id
        .and_then(|w| content.workflows.statuses_of(w).find(|s| s.is_initial))
        .map(|s| s.item_id)
    else {
        return Ok(done);
    };
    let Some(project_key) = sqlx::query_scalar!("SELECT key FROM node WHERE id = $1", series.project_id)
        .fetch_optional(&mut *conn)
        .await?
    else {
        return Ok(done);
    };
    let assignee = assignee_of(conn, &resources).await?;
    // At a fixed time: the slot of each occurrence, and its period.
    let fixed = crate::time_slots::fixed_of(series.fixed_time.as_ref());
    let slots: Vec<Option<domain::time_slot::Slot>> = missing
        .iter()
        .map(|(_, planned)| {
            let fixed = fixed.as_deref()?;
            domain::time_slot::slot_of(fixed, local(*planned)?)
        })
        .collect();
    let periods = {
        let wanted: Vec<(domain::dates::Date, domain::time_slot::Slot)> = missing
            .iter()
            .zip(&slots)
            .filter_map(|((date, _), slot)| Some((local(*date)?, (*slot)?)))
            .collect();
        let mut found = crate::time_slots::periods(conn, &series.time_zone, &wanted)
            .await?
            .into_iter();
        slots
            .iter()
            .map(|slot| slot.and_then(|_| found.next()))
            .collect::<Vec<_>>()
    };
    let system = Author {
        actor_id: None,
        origin: Origin::System,
    };
    for (index, (date, planned)) in missing.into_iter().enumerate() {
        let slot = slots.get(index).copied().flatten();
        let period = periods.get(index).copied().flatten();
        let minutes = slot.map_or(series.duration_minutes, |s| {
            i32::try_from(s.minutes()).unwrap_or(series.duration_minutes)
        });
        let issue = issues::create(
            conn,
            &NewIssue {
                id: crate::id::new_id(),
                project_id: series.project_id,
                project_key: &project_key,
                type_id: series.type_id,
                status_id: status,
                parent_id: None,
                summary: &series.summary,
                description: None,
                priority: &series.priority,
                reporter_id: Some(reporter),
                assignee_id: assignee,
                start_date: Some(date),
                due_date: Some(date),
                fields: &series.fields,
            },
        )
        .await?;
        sqlx::query!(
            "UPDATE issue SET series_id = $2, occurrence_date = $3 WHERE id = $1",
            issue.id,
            series.id,
            planned
        )
        .execute(&mut *conn)
        .await?;
        crate::outbox::record(
            conn,
            &crate::outbox::Event {
                kind: "issue.created",
                aggregate_type: "issue",
                aggregate_id: issue.id,
                payload: serde_json::json!({
                    "key": issue.key,
                    "projectId": series.project_id,
                    "typeId": issue.type_id,
                    "assigneeId": issue.assignee_id,
                    "seriesId": series.id,
                    "occurrenceDate": planned,
                }),
                actor_id: None,
            },
        )
        .await?;
        audit::record(conn, issue.id, system, &[Entry::action(Action::Created)]).await?;
        crate::watchers::watch(conn, issue.id, reporter).await?;
        if let Some(assignee) = assignee {
            crate::watchers::watch(conn, issue.id, assignee).await?;
        }
        done.tickets += 1;
        for resource in &resources {
            match assign(conn, &inputs, issue.id, resource, date, minutes).await? {
                Assigned::No => {}
                Assigned::Yes {
                    provisional,
                    assignment,
                } => {
                    done.assignments += 1;
                    done.provisional += usize::from(provisional);
                    let Some(period) = period else { continue };
                    if crate::time_slots::book(conn, issue.id, resource.resource_id, assignment, period)
                        .await?
                    {
                        done.slots += 1;
                    } else {
                        done.overlapping += 1;
                        tracing::warn!(series = %series.id, issue = %issue.id, resource = %resource.resource_id,
                                       "occurrence slot not booked: it overlaps another booking of the resource");
                    }
                }
            }
        }
    }
    tracing::info!(series = %series.id, tickets = done.tickets, assignments = done.assignments,
                   provisional = done.provisional, slots = done.slots, overlapping = done.overlapping,
                   "recurring occurrences created");
    Ok(done)
}

/// The member the first of `resources` is, if any.
async fn assignee_of(
    conn: &mut PgConnection,
    resources: &[SeriesResource],
) -> Result<Option<Uuid>, sqlx::Error> {
    let Some(first) = resources.first() else {
        return Ok(None);
    };
    let account = sqlx::query_scalar!(
        "SELECT account_id FROM resource WHERE id = $1 AND active",
        first.resource_id
    )
    .fetch_optional(conn)
    .await?;
    Ok(account.flatten())
}

pub(crate) enum Assigned {
    No,
    Yes { provisional: bool, assignment: Uuid },
}

/// Assigns `resource` to the occurrence `issue` for `minutes` on `date`:
/// provisional when it would overload it; not when the day is not one of
/// its working days, or the resource is inactive.
pub(crate) async fn assign(
    conn: &mut PgConnection,
    inputs: &crate::day_capacity::CapacityInputs,
    issue: Uuid,
    resource: &SeriesResource,
    date: Date,
    minutes: i32,
) -> Result<Assigned, sqlx::Error> {
    let (Some(day), Ok(value)) = (local(date), u32::try_from(minutes)) else {
        return Ok(Assigned::No);
    };
    if !resource.active {
        return Ok(Assigned::No);
    }
    let segment = Segment {
        start: day,
        end: day,
        mode: Mode::HoursPerDay,
        value,
    };
    let levels = inputs.levels(resource.resource_id);
    let placeable = inputs
        .calendar(resource.resource_id, &levels)
        .is_none_or(|calendar| domain::assignments::unplaceable(&[segment], &calendar).is_empty());
    if !placeable {
        return Ok(Assigned::No);
    }
    let segments = vec![StoredSegment {
        start: date,
        end: date,
        mode: Mode::HoursPerDay,
        value,
    }];
    crate::overload::lock_resource(conn, resource.resource_id).await?;
    let policy = crate::overload::policy(conn).await?;
    let days = crate::overload::day_loads(
        conn,
        &policy,
        &crate::overload::Candidate {
            assignment_id: None,
            issue_id: issue,
            resource_id: resource.resource_id,
            calendar_id: resource.calendar_id,
            provisional: false,
            segments: &segments,
        },
    )
    .await?;
    let provisional = !domain::overload::overloads(&days, &policy).is_empty();
    let written = assignments::insert(
        conn,
        crate::id::new_id(),
        issue,
        resource.resource_id,
        &AssignmentInput {
            provisional,
            segments,
        },
        None,
    )
    .await?;
    Ok(match written {
        Ok(written) => Assigned::Yes {
            provisional,
            assignment: written.id,
        },
        Err(_) => Assigned::No,
    })
}

/// The series a ticket is an occurrence of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesLink {
    pub series_id: Uuid,
    pub summary: String,
    /// The rule's date the ticket is the occurrence of.
    pub occurrence_date: Date,
    /// Edited on its own: series changes no longer touch it (L11-US04).
    pub detached: bool,
    /// Marked late since this day (L11-US05).
    pub late_since: Option<Date>,
    /// Closed automatically as not done (L11-US05).
    pub not_done: bool,
}

/// The series `issue` is an occurrence of, if any.
pub async fn series_of(conn: &mut PgConnection, issue: Uuid) -> Result<Option<SeriesLink>, sqlx::Error> {
    sqlx::query_as!(
        SeriesLink,
        r#"
        SELECT s.id AS series_id, s.summary, t.occurrence_date AS "occurrence_date!",
               t.series_detached AS detached, t.late_since, t.not_done
        FROM issue t
        JOIN recurring_series s ON s.id = t.series_id
        WHERE t.id = $1
        "#,
        issue
    )
    .fetch_optional(conn)
    .await
}

/// An occurrence ticket of a series.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    pub id: Uuid,
    pub key: String,
    pub summary: String,
    pub status_id: Uuid,
    /// The day it takes place: its start date.
    pub date: Option<Date>,
    pub occurrence_date: Date,
    pub assignee_id: Option<Uuid>,
    pub assignee_name: Option<String>,
    /// Edited on its own (L11-US04).
    pub detached: bool,
    /// Marked late since this day (L11-US05).
    pub late_since: Option<Date>,
    /// Closed automatically as not done (L11-US05).
    pub not_done: bool,
}

/// The occurrence tickets of `series`: from `today` on, soonest first
/// (`upcoming`), else before it, latest first; `limit` at most.
pub async fn of_series(
    conn: &mut PgConnection,
    series: Uuid,
    today: Date,
    upcoming: bool,
    limit: i64,
) -> Result<Vec<Occurrence>, sqlx::Error> {
    sqlx::query_as!(
        Occurrence,
        r#"
        SELECT t.id, t.key, t.summary, t.status_id, t.start_date AS date,
               t.occurrence_date AS "occurrence_date!", t.assignee_id,
               app_member_name(t.assignee_id) AS "assignee_name?", t.series_detached AS detached,
               t.late_since, t.not_done
        FROM issue t
        WHERE t.series_id = $1
          AND (CASE WHEN $3 THEN coalesce(t.start_date, t.occurrence_date) >= $2
                    ELSE coalesce(t.start_date, t.occurrence_date) < $2 END)
        ORDER BY (CASE WHEN $3 THEN coalesce(t.start_date, t.occurrence_date) END) ASC,
                 (CASE WHEN NOT $3 THEN coalesce(t.start_date, t.occurrence_date) END) DESC,
                 t.id
        LIMIT $4
        "#,
        series,
        today,
        upcoming,
        limit
    )
    .fetch_all(conn)
    .await
}

/// The series `resource` is one of the resources of, oldest first.
pub async fn series_of_resource(conn: &mut PgConnection, resource: Uuid) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar!(
        r#"
        SELECT s.id
        FROM recurring_series s
        JOIN series_assignment a ON a.series_id = s.id
        WHERE a.resource_id = $1
        ORDER BY s.created_at, s.id
        "#,
        resource
    )
    .fetch_all(conn)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_runs_from_today_for_its_days() {
        let today = domain::dates::Date::from_ymd(2026, 12, 2).unwrap();
        assert_eq!(
            window(today, 90),
            (today, domain::dates::Date::from_ymd(2027, 3, 2).unwrap())
        );
        assert_eq!(
            window(today, 30).1,
            domain::dates::Date::from_ymd(2027, 1, 1).unwrap()
        );
        assert_eq!(window(today, -5), (today, today));
    }
}
