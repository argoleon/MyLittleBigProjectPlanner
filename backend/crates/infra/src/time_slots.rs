//! Time slot bookings (specification §9, L11-US06; rules in
//! `domain::time_slot`).
//!
//! A fixed-time series books, for each occurrence ticket and each resource
//! assigned to it, the occurrence's slot in `time_slot`: an interval of
//! instants, the slot's local times read in the series' time zone. The
//! exclusion constraint of the table refuses two overlapping slots of a
//! resource, even written at once by two transactions; [`book`] tells it
//! instead of failing. A slot goes with its assignment (removed with it)
//! and its ticket.
//!
//! Saving a series checks its slots before ([`conflicts`]): against the
//! slots booked, and against the occurrences of the other fixed-time
//! series of its resources that are not tickets yet, computed from their
//! rule over their horizon as their future load is (`crate::series_load`).
//!
//! The time zone's UTC offsets come from PostgreSQL ([`periods`]), the one
//! time zone database of the application.

use std::collections::HashMap;

use domain::dates::Date as LocalDate;
use domain::recurrence::{parse_weekday, weekday_code};
use domain::time_slot::{self as rules, DaySlot, Offsets, Period, Slot};
use serde_json::{Value, json};
use sqlx::postgres::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::series_load::Planned;

/// The fixed time of a series as stored (`recurring_series.fixed_time`),
/// `None` without one or when unreadable.
pub fn fixed_of(value: Option<&Value>) -> Option<Vec<DaySlot>> {
    let items = value?.as_array()?;
    let slots: Option<Vec<DaySlot>> = items
        .iter()
        .map(|item| {
            let weekday = match item.get("weekday") {
                None | Some(Value::Null) => None,
                Some(code) => Some(parse_weekday(code.as_str()?)?),
            };
            let minutes = |name: &str| item.get(name)?.as_u64().and_then(|m| u32::try_from(m).ok());
            Some(DaySlot {
                weekday,
                slot: Slot {
                    start: minutes("start")?,
                    end: minutes("end")?,
                },
            })
        })
        .collect();
    slots.filter(|s| !s.is_empty())
}

/// `slots` as stored.
pub fn fixed_json(slots: &[DaySlot]) -> Value {
    slots
        .iter()
        .map(|d| {
            json!({
                "weekday": d.weekday.map(weekday_code),
                "start": d.slot.start,
                "end": d.slot.end,
            })
        })
        .collect()
}

/// The periods of `slots` (each a local date and a slot) in `time_zone`,
/// in order.
pub async fn periods(
    conn: &mut PgConnection,
    time_zone: &str,
    slots: &[(LocalDate, Slot)],
) -> Result<Vec<Period>, sqlx::Error> {
    if slots.is_empty() {
        return Ok(Vec::new());
    }
    let locals: Vec<i64> = slots
        .iter()
        .flat_map(|(date, slot)| {
            [
                rules::local_seconds(*date, slot.start),
                rules::local_seconds(*date, slot.end),
            ]
        })
        .collect();
    // The offset of the zone at an instant: its local time less UTC's.
    let rows = sqlx::query!(
        r#"
        WITH given AS (
            SELECT ord, local FROM unnest($2::bigint[]) WITH ORDINALITY AS t (local, ord)
        ), probed AS (
            SELECT ord, local,
                   extract(epoch FROM (to_timestamp((local - $3)::double precision) AT TIME ZONE $1)
                                    - (to_timestamp((local - $3)::double precision) AT TIME ZONE 'UTC'))::integer AS before,
                   extract(epoch FROM (to_timestamp((local + $3)::double precision) AT TIME ZONE $1)
                                    - (to_timestamp((local + $3)::double precision) AT TIME ZONE 'UTC'))::integer AS after
            FROM given
        )
        SELECT local AS "local!", before AS "before!", after AS "after!",
               extract(epoch FROM (to_timestamp((local - before)::double precision) AT TIME ZONE $1)
                                - (to_timestamp((local - before)::double precision) AT TIME ZONE 'UTC'))::integer
                   AS "at_before!",
               extract(epoch FROM (to_timestamp((local - after)::double precision) AT TIME ZONE $1)
                                - (to_timestamp((local - after)::double precision) AT TIME ZONE 'UTC'))::integer
                   AS "at_after!"
        FROM probed
        ORDER BY ord
        "#,
        time_zone,
        &locals,
        rules::PROBE_SECONDS
    )
    .fetch_all(conn)
    .await?;
    let instants: Vec<i64> = rows
        .iter()
        .map(|r| {
            rules::instant(
                r.local,
                Offsets {
                    before: r.before,
                    after: r.after,
                    at_before: r.at_before,
                    at_after: r.at_after,
                },
            )
        })
        .collect();
    Ok(instants
        .chunks(2)
        .map(|pair| Period {
            start: pair[0],
            end: pair.get(1).copied().unwrap_or(pair[0]),
        })
        .collect())
}

/// Books `period` for `resource` on the ticket `issue`, with its
/// assignment `assignment`: `false` when it overlaps another slot of the
/// resource (or the ticket has one for it already), nothing written.
pub async fn book(
    conn: &mut PgConnection,
    issue: Uuid,
    resource: Uuid,
    assignment: Uuid,
    period: Period,
) -> Result<bool, sqlx::Error> {
    let booked = sqlx::query_scalar!(
        r#"
        INSERT INTO time_slot (id, tenant_id, resource_id, issue_id, assignment_id, period)
        VALUES ($1, app_current_tenant(), $2, $3, $4,
                tstzrange(to_timestamp($5::double precision), to_timestamp($6::double precision), '[)'))
        ON CONFLICT DO NOTHING
        RETURNING id
        "#,
        crate::id::new_id(),
        resource,
        issue,
        assignment,
        period.start as f64,
        period.end as f64
    )
    .fetch_optional(conn)
    .await?;
    Ok(booked.is_some())
}

/// Removes the slots of the ticket `issue` (its dates changed: it is no
/// longer at its series' time); how many.
pub async fn release(conn: &mut PgConnection, issue: Uuid) -> Result<u64, sqlx::Error> {
    Ok(sqlx::query!("DELETE FROM time_slot WHERE issue_id = $1", issue)
        .execute(conn)
        .await?
        .rows_affected())
}

/// Removes the slot that goes with the assignment `assignment` (its period
/// changed).
pub async fn release_assignment(conn: &mut PgConnection, assignment: Uuid) -> Result<u64, sqlx::Error> {
    Ok(
        sqlx::query!("DELETE FROM time_slot WHERE assignment_id = $1", assignment)
            .execute(conn)
            .await?
            .rows_affected(),
    )
}

/// A slot of a resource, booked or to come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Booking {
    pub resource_id: Uuid,
    /// The project of its ticket or series: who does not see it only learns
    /// that the resource is busy.
    pub project_id: Uuid,
    pub period: Period,
    /// What takes it: the ticket's or the series' summary.
    pub summary: String,
    /// A booked slot: its ticket.
    pub issue_id: Option<Uuid>,
    pub issue_key: Option<String>,
    /// The series it comes from, if any…
    pub series_id: Option<Uuid>,
    /// …and whether the ticket is detached from it (L11-US04): a booking
    /// of its own, no longer the series'.
    pub detached: bool,
}

impl Booking {
    /// Its start as an instant.
    pub fn starts_at(&self) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(self.period.start).unwrap_or(OffsetDateTime::UNIX_EPOCH)
    }

    /// Its end as an instant.
    pub fn ends_at(&self) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(self.period.end).unwrap_or(OffsetDateTime::UNIX_EPOCH)
    }
}

/// The slots of the tickets the `issue` has booked, by resource.
pub async fn of_issue(conn: &mut PgConnection, issue: Uuid) -> Result<Vec<(Uuid, Period)>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT resource_id, extract(epoch FROM lower(period))::bigint AS "start!",
               extract(epoch FROM upper(period))::bigint AS "end!"
        FROM time_slot WHERE issue_id = $1 ORDER BY lower(period), resource_id
        "#,
        issue
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            (
                r.resource_id,
                Period {
                    start: r.start,
                    end: r.end,
                },
            )
        })
        .collect())
}

/// The slots booked for `resources` overlapping `within`.
pub async fn booked(
    conn: &mut PgConnection,
    resources: &[Uuid],
    within: Period,
) -> Result<Vec<Booking>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT s.resource_id, s.issue_id, i.project_id, i.key, i.summary, i.series_id, i.series_detached,
               extract(epoch FROM lower(s.period))::bigint AS "start!",
               extract(epoch FROM upper(s.period))::bigint AS "end!"
        FROM time_slot s
        JOIN issue i ON i.id = s.issue_id
        WHERE s.resource_id = ANY($1)
          AND s.period && tstzrange(to_timestamp($2::double precision), to_timestamp($3::double precision), '[)')
        ORDER BY lower(s.period), s.resource_id
        "#,
        resources,
        within.start as f64,
        within.end as f64
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Booking {
            resource_id: r.resource_id,
            project_id: r.project_id,
            period: Period {
                start: r.start,
                end: r.end,
            },
            summary: r.summary,
            issue_id: Some(r.issue_id),
            issue_key: Some(r.key),
            series_id: r.series_id,
            detached: r.series_detached,
        })
        .collect())
}

/// The slots a planned series takes: for each of its resources, each day
/// its occurrences load it, the occurrence's slot in `time_zone`.
pub async fn planned_slots(
    conn: &mut PgConnection,
    planned: &Planned,
    fixed: &[DaySlot],
    time_zone: &str,
) -> Result<Vec<(Uuid, LocalDate, Slot, Period)>, sqlx::Error> {
    let by_date: HashMap<LocalDate, LocalDate> =
        planned.occurrences.iter().map(|o| (o.date, o.planned)).collect();
    let mut wanted: Vec<(Uuid, LocalDate, Slot)> = Vec::new();
    for (resource, days) in &planned.loads {
        for (date, _) in days {
            let Some(slot) = by_date.get(date).and_then(|p| rules::slot_of(fixed, *p)) else {
                continue;
            };
            wanted.push((*resource, *date, slot));
        }
    }
    let periods = periods(
        conn,
        time_zone,
        &wanted.iter().map(|(_, d, s)| (*d, *s)).collect::<Vec<_>>(),
    )
    .await?;
    Ok(wanted
        .into_iter()
        .zip(periods)
        .map(|((resource, date, slot), period)| (resource, date, slot, period))
        .collect())
}

/// The slots to come of the other fixed-time series of `resources` (not
/// `except`) within `within`: their occurrences not tickets yet, as their
/// future load counts them.
pub async fn series_slots(
    conn: &mut PgConnection,
    resources: &[Uuid],
    within: Period,
    except: Option<Uuid>,
) -> Result<Vec<Booking>, sqlx::Error> {
    let others = sqlx::query!(
        r#"
        SELECT DISTINCT s.id, s.project_id, s.summary, s.time_zone, s.fixed_time AS "fixed_time!"
        FROM recurring_series s
        JOIN series_assignment a ON a.series_id = s.id
        WHERE s.fixed_time IS NOT NULL AND a.resource_id = ANY($1)
          AND ($2::uuid IS NULL OR s.id <> $2)
        ORDER BY s.id
        "#,
        resources,
        except
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut found = Vec::new();
    for other in others {
        let Some(fixed) = fixed_of(Some(&other.fixed_time)) else {
            continue;
        };
        let Some(planned) = crate::series_load::plan_of(conn, other.id).await? else {
            continue;
        };
        for (resource, _, _, period) in planned_slots(conn, &planned, &fixed, &other.time_zone).await? {
            if resources.contains(&resource) && period.overlaps(within) {
                found.push(Booking {
                    resource_id: resource,
                    project_id: other.project_id,
                    period,
                    summary: other.summary.clone(),
                    issue_id: None,
                    issue_key: None,
                    series_id: Some(other.id),
                    detached: false,
                });
            }
        }
    }
    Ok(found)
}

/// A slot of a series that overlaps another booking of its resource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotConflict {
    /// The occurrence's day and slot, local to the series.
    pub date: LocalDate,
    pub slot: Slot,
    pub resource_id: Uuid,
    /// What it overlaps.
    pub with: Booking,
}

/// The slots of `planned` (a series at the fixed time `fixed` in
/// `time_zone`) that overlap a booked slot or one to come of another
/// series, by date. `except` is the series being changed: its own slots
/// to come are left out, and those of its occurrence tickets (they take
/// its new time), but not those of its detached ones.
pub async fn conflicts(
    conn: &mut PgConnection,
    planned: &Planned,
    fixed: &[DaySlot],
    time_zone: &str,
    except: Option<Uuid>,
) -> Result<Vec<SlotConflict>, sqlx::Error> {
    let mine = planned_slots(conn, planned, fixed, time_zone).await?;
    let (Some(first), Some(last)) = (
        mine.iter().map(|(_, _, _, p)| p.start).min(),
        mine.iter().map(|(_, _, _, p)| p.end).max(),
    ) else {
        return Ok(Vec::new());
    };
    let within = Period {
        start: first,
        end: last,
    };
    let mut resources: Vec<Uuid> = mine.iter().map(|(r, _, _, _)| *r).collect();
    resources.sort_unstable();
    resources.dedup();
    let mut others = booked(conn, &resources, within).await?;
    others.retain(|o| except.is_none() || o.series_id != except || o.detached);
    others.extend(series_slots(conn, &resources, within, except).await?);
    let mut found: Vec<SlotConflict> = Vec::new();
    for (resource, date, slot, period) in &mine {
        for other in others
            .iter()
            .filter(|o| o.resource_id == *resource && o.period.overlaps(*period))
        {
            found.push(SlotConflict {
                date: *date,
                slot: *slot,
                resource_id: *resource,
                with: other.clone(),
            });
        }
    }
    found.sort_by_key(|c| (c.date, c.with.period.start));
    Ok(found)
}

#[cfg(test)]
mod tests {
    use domain::dates::Weekday;

    use super::*;

    #[test]
    fn the_fixed_time_reads_back_as_written() {
        let slots = vec![
            DaySlot {
                weekday: Some(Weekday::Monday),
                slot: Slot { start: 540, end: 720 },
            },
            DaySlot {
                weekday: Some(Weekday::Thursday),
                slot: Slot {
                    start: 840,
                    end: 1080,
                },
            },
        ];
        let stored = fixed_json(&slots);
        assert_eq!(
            stored,
            json!([
                {"weekday": "MO", "start": 540, "end": 720},
                {"weekday": "TH", "start": 840, "end": 1080},
            ])
        );
        assert_eq!(fixed_of(Some(&stored)), Some(slots));
        let every = json!([{"weekday": null, "start": 480, "end": 510}]);
        assert_eq!(
            fixed_of(Some(&every)),
            Some(vec![DaySlot {
                weekday: None,
                slot: Slot { start: 480, end: 510 },
            }])
        );
        // None, empty or unreadable: no fixed time.
        assert_eq!(fixed_of(None), None);
        assert_eq!(fixed_of(Some(&json!([]))), None);
        assert_eq!(
            fixed_of(Some(&json!([{"weekday": "XX", "start": 1, "end": 2}]))),
            None
        );
        assert_eq!(fixed_of(Some(&json!([{"start": "9:00", "end": 2}]))), None);
    }
}
