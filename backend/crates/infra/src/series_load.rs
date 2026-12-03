//! Future load of recurring series in `resource_day_load` (specification
//! §9, L11-US03; rules in `domain::recurring_load`).
//!
//! The occurrences of a series not yet tickets, from today to the
//! series' horizon (its end, 12 months for an endless one), load each of
//! its active resources as their assignments will: rows of the series in
//! `resource_day_load` (`series_id` set, no assignment), which the
//! heatmap, the aggregates, the availability search and the overload
//! check read as any other load. An occurrence that is a ticket loads
//! through its assignments only.
//!
//! - [`plan`] computes a series' load, stored or not; [`conflicts`] checks
//!   it against the resources' capacity left, as saving a series does.
//! - [`refresh`] replaces a stored series' rows, under its row lock: when
//!   it is created, by every materialization run (`crate::occurrences`,
//!   which [`clear`]s them first so that an occurrence becoming a ticket
//!   is never counted twice; the daily run rolls the horizon on), and
//!   when a capacity, calendar or absence of one of its resources changes
//!   (`crate::day_load::run`).
//!
//! Every change marks the weeks and months it touches
//! (`crate::load_aggregates`).

use std::collections::HashMap;

use domain::dates::Date as LocalDate;
use domain::overload::{Overload, Policy};
use domain::recurrence::{self as rules, NonWorkingDay, Occurrence, Rule};
use domain::recurring_load;
use domain::time_slot::{DaySlot, Slot, slot_of};
use sqlx::postgres::PgConnection;
use time::Date;
use uuid::Uuid;

use crate::capacity::{local_date, sql_date};
use crate::day_capacity::CapacityInputs;
use crate::recurring_series as series_repo;

/// What a series' load is computed from.
#[derive(Debug, Clone, Copy)]
pub struct Plan<'a> {
    pub rule: &'a Rule,
    pub exceptions: &'a [LocalDate],
    pub policy: NonWorkingDay,
    /// Its active resources, each with its site calendar, in order: the
    /// first one's calendar decides the working days (the tenant's without
    /// any).
    pub resources: &'a [(Uuid, Option<Uuid>)],
    /// The duration of an occurrence…
    pub minutes: u32,
    /// …or, at a fixed time, the length of its slot (L11-US06).
    pub fixed: Option<&'a [DaySlot]>,
    /// Today in the series' time zone: nothing before is counted.
    pub today: LocalDate,
    /// The rule's dates of the occurrences that are tickets.
    pub materialized: &'a [LocalDate],
}

/// A series' load over its horizon.
#[derive(Debug, Clone)]
pub struct Planned {
    /// The first day counted: today, or the series' start.
    pub from: LocalDate,
    /// The last day counted: the series' horizon.
    pub through: LocalDate,
    /// The occurrences counted, by date.
    pub occurrences: Vec<Occurrence>,
    /// The minutes on each day, by resource, in the order of the plan.
    pub loads: Vec<(Uuid, Vec<(LocalDate, u32)>)>,
    inputs: CapacityInputs,
}

impl Planned {
    /// Whether the series loads nothing.
    pub fn is_empty(&self) -> bool {
        self.loads.iter().all(|(_, days)| days.is_empty())
    }
}

/// The load of the series `plan` describes over its horizon, on each of
/// its resources' calendars.
pub async fn plan(conn: &mut PgConnection, plan: &Plan<'_>) -> Result<Planned, sqlx::Error> {
    let from = plan.today.max(plan.rule.start);
    let through = recurring_load::horizon(plan.rule, plan.today);
    let empty = |inputs| Planned {
        from,
        through,
        occurrences: Vec::new(),
        loads: Vec::new(),
        inputs,
    };
    let span = (
        sql_date(from.add_days(-rules::MAX_MOVE_DAYS)),
        sql_date(through.add_days(rules::MAX_MOVE_DAYS)),
    );
    let (Some(load_from), Some(load_to)) = span else {
        return Ok(empty(CapacityInputs {
            default: crate::day_capacity::FALLBACK_WEEK,
            tenant: None,
            sites: HashMap::new(),
            resources: HashMap::new(),
        }));
    };
    let inputs = crate::day_capacity::load(conn, plan.resources, load_from, load_to).await?;
    if through < from {
        return Ok(empty(inputs));
    }
    let first = plan.resources.first().map(|(id, _)| *id);
    let all = {
        let levels = match first {
            Some(id) => inputs.levels(id),
            None => inputs.tenant_levels(),
        };
        let calendar = first
            .and_then(|id| inputs.calendar(id, &levels))
            .unwrap_or_else(|| inputs.default_calendar(&levels));
        rules::schedule(
            plan.rule,
            plan.exceptions,
            plan.policy,
            |date| calendar.day(date).scheduled > 0,
            through,
            usize::MAX,
        )
    };
    let occurrences = recurring_load::pending(&all, from, through, plan.materialized);
    let loads = plan
        .resources
        .iter()
        .map(|(id, _)| {
            let levels = inputs.levels(*id);
            let days = inputs
                .calendar(*id, &levels)
                .map(|calendar| {
                    recurring_load::occurrence_load_by(&occurrences, |o| minutes_of(plan, o), &calendar)
                })
                .unwrap_or_default();
            (*id, days)
        })
        .collect();
    Ok(Planned {
        from,
        through,
        occurrences,
        loads,
        inputs,
    })
}

/// The minutes `occurrence` of the series `plan` loads: its slot's length
/// at a fixed time, the series' duration otherwise.
pub fn minutes_of(plan: &Plan<'_>, occurrence: &Occurrence) -> u32 {
    match plan.fixed {
        Some(fixed) => slot_of(fixed, occurrence.planned).map_or(0, Slot::minutes),
        None => plan.minutes,
    }
}

/// The overloads of a resource the series would take part in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceConflicts {
    pub resource_id: Uuid,
    /// By date.
    pub overloads: Vec<Overload>,
}

/// The days `planned` takes its resources over the limit of `policy`,
/// given the load they already have (counted by `policy`), that of the
/// series `except` left out (the series changed), and that of the tickets
/// `except_issues` (those the change rewrites, when it is only previewed):
/// resources without any are left out. The caller holds the resources'
/// locks (`crate::overload::lock_resource`) when it goes on to write.
pub async fn conflicts(
    conn: &mut PgConnection,
    planned: &Planned,
    policy: &Policy,
    except: Option<Uuid>,
    except_issues: &[Uuid],
) -> Result<Vec<ResourceConflicts>, sqlx::Error> {
    let (Some(from), Some(through)) = (sql_date(planned.from), sql_date(planned.through)) else {
        return Ok(Vec::new());
    };
    let mut found = Vec::new();
    for (resource_id, load) in &planned.loads {
        if load.is_empty() {
            continue;
        }
        let rows = sqlx::query!(
            r#"
            SELECT day, sum(minutes)::integer AS "minutes!"
            FROM resource_day_load
            WHERE resource_id = $1 AND day BETWEEN $2 AND $3 AND ($4 OR NOT provisional)
              AND ($5::uuid IS NULL OR series_id IS DISTINCT FROM $5)
              AND (issue_id IS NULL OR NOT issue_id = ANY($6))
            GROUP BY day
            "#,
            resource_id,
            from,
            through,
            policy.count_provisional,
            except,
            except_issues
        )
        .fetch_all(&mut *conn)
        .await?;
        let existing: HashMap<LocalDate, u32> = rows
            .into_iter()
            .filter_map(|r| Some((local_date(r.day)?, u32::try_from(r.minutes).unwrap_or(0))))
            .collect();
        let levels = planned.inputs.levels(*resource_id);
        let Some(calendar) = planned.inputs.calendar(*resource_id, &levels) else {
            continue;
        };
        let (Some(first), Some(last)) = (load.first(), load.last()) else {
            continue;
        };
        let days = calendar.days(first.0, last.0);
        let overloads = recurring_load::conflicts(&days, &existing, load, policy);
        if !overloads.is_empty() {
            found.push(ResourceConflicts {
                resource_id: *resource_id,
                overloads,
            });
        }
    }
    Ok(found)
}

/// Removes the rows of `series`; the number removed.
pub async fn clear(conn: &mut PgConnection, series: Uuid) -> Result<usize, sqlx::Error> {
    let removed = sqlx::query!(
        "DELETE FROM resource_day_load WHERE series_id = $1 RETURNING resource_id, day",
        series
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut spans: HashMap<Uuid, (Date, Date)> = HashMap::new();
    for row in &removed {
        let span = spans.entry(row.resource_id).or_insert((row.day, row.day));
        *span = (span.0.min(row.day), span.1.max(row.day));
    }
    for (resource, (first, last)) in spans {
        crate::load_aggregates::mark_stale(conn, &[resource], Some(first), Some(last)).await?;
    }
    Ok(removed.len())
}

/// Writes the rows of `planned` as the load of `series`, which has none;
/// the number written.
pub async fn write(conn: &mut PgConnection, series: Uuid, planned: &Planned) -> Result<usize, sqlx::Error> {
    let (mut resource_ids, mut days, mut minutes) = (Vec::new(), Vec::new(), Vec::new());
    for (resource, load) in &planned.loads {
        for (day, value) in load {
            let Some(day) = sql_date(*day) else { continue };
            resource_ids.push(*resource);
            days.push(day);
            minutes.push(i32::try_from(*value).unwrap_or(i32::MAX));
        }
    }
    let (Some(first), Some(last)) = (days.iter().min().copied(), days.iter().max().copied()) else {
        return Ok(0);
    };
    crate::day_load::ensure_partitions(conn, first, last).await?;
    sqlx::query!(
        r#"
        INSERT INTO resource_day_load (tenant_id, resource_id, day, series_id, minutes, provisional)
        SELECT app_current_tenant(), l.resource_id, l.day, $1, l.minutes, false
        FROM unnest($2::uuid[], $3::date[], $4::integer[]) AS l (resource_id, day, minutes)
        "#,
        series,
        &resource_ids,
        &days,
        &minutes
    )
    .execute(&mut *conn)
    .await?;
    for (resource, load) in &planned.loads {
        let (Some(first), Some(last)) = (
            load.first().and_then(|(d, _)| sql_date(*d)),
            load.last().and_then(|(d, _)| sql_date(*d)),
        ) else {
            continue;
        };
        crate::load_aggregates::mark_stale(conn, &[*resource], Some(first), Some(last)).await?;
    }
    Ok(days.len())
}

/// The load of the stored series `id` as it stands: its rule, exceptions,
/// policy, active resources and the occurrences that are tickets; `None`
/// when it is gone or its rule unreadable.
pub async fn plan_of(conn: &mut PgConnection, id: Uuid) -> Result<Option<Planned>, sqlx::Error> {
    let Some(series) = series_repo::find(conn, id).await? else {
        return Ok(None);
    };
    let Some(rule) = local_date(series.starts_on).and_then(|start| Rule::parse(&series.rrule, start)) else {
        return Ok(None);
    };
    let Some(today) = local_date(series_repo::today_in(conn, &series.time_zone).await?) else {
        return Ok(None);
    };
    let exceptions: Vec<LocalDate> = series
        .exception_dates
        .iter()
        .filter_map(|d| local_date(*d))
        .collect();
    let resources: Vec<(Uuid, Option<Uuid>)> = series_repo::resources_of(conn, &[series.id])
        .await?
        .into_iter()
        .filter(|r| r.active)
        .map(|r| (r.resource_id, r.calendar_id))
        .collect();
    let materialized: Vec<LocalDate> = sqlx::query_scalar!(
        r#"SELECT occurrence_date AS "date!" FROM issue WHERE series_id = $1 AND occurrence_date IS NOT NULL"#,
        series.id
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .filter_map(local_date)
    .collect();
    let fixed = crate::time_slots::fixed_of(series.fixed_time.as_ref());
    let planned = plan(
        conn,
        &Plan {
            rule: &rule,
            exceptions: &exceptions,
            policy: NonWorkingDay::parse(&series.non_working_day).unwrap_or(NonWorkingDay::Next),
            resources: &resources,
            minutes: u32::try_from(series.duration_minutes).unwrap_or(0),
            fixed: fixed.as_deref(),
            today,
            materialized: &materialized,
        },
    )
    .await?;
    Ok(Some(planned))
}

/// Replaces the rows of the series `id` with its load as it stands, under
/// its row lock; the number written.
pub async fn refresh(conn: &mut PgConnection, id: Uuid) -> Result<usize, sqlx::Error> {
    let locked = sqlx::query_scalar!("SELECT id FROM recurring_series WHERE id = $1 FOR UPDATE", id)
        .fetch_optional(&mut *conn)
        .await?;
    if locked.is_none() {
        return Ok(0);
    }
    clear(conn, id).await?;
    match plan_of(conn, id).await? {
        Some(planned) => write(conn, id, &planned).await,
        None => Ok(0),
    }
}

/// The series a resource of `resources` takes part in (all of the
/// tenant's when `None`), by id.
pub async fn series_of_resources(
    conn: &mut PgConnection,
    resources: Option<&[Uuid]>,
) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar!(
        r#"
        SELECT DISTINCT series_id AS "id!" FROM series_assignment
        WHERE $1::uuid[] IS NULL OR resource_id = ANY($1)
        ORDER BY 1
        "#,
        resources
    )
    .fetch_all(conn)
    .await
}
