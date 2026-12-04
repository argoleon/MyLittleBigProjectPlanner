//! Missed occurrences of recurring series (specification §9, L11-US05;
//! rules in `domain::missed`).
//!
//! [`run`] goes over the occurrence tickets of the current tenant whose day
//! has come, each series in its own time zone:
//!
//! - an open one whose day has passed is marked late (`issue.late_since`,
//!   the day after its day) and an [`OCCURRENCE_LATE`] event is written:
//!   the project's notification rules alert its assignee (once: a ticket
//!   already marked is not again);
//! - an open one of a series closing its missed occurrences
//!   (`recurring_series.missed = 'close'`) whose next occurrence's day has
//!   come is closed: its workflow's first done status, `issue.not_done`,
//!   its history (`closed_not_done`) and `issue.transitioned`, as the
//!   system; a detached occurrence is its own and stays open;
//! - a done one still marked late is no longer.
//!
//! The materialization job runs it after creating the occurrences, so the
//! worker's twice-daily round covers every tenant; running it twice does
//! nothing more.

use std::collections::{HashMap, HashSet};

use domain::audit::{Action, Origin};
use domain::missed::{self as rules, Missed, Occurrence};
use sqlx::postgres::PgConnection;
use time::Date;
use uuid::Uuid;

use crate::audit::{Author, Entry};
use crate::capacity::{local_date, sql_date};
use crate::tickets::Content;

/// Outbox event of an occurrence newly late: notifies through the rules of
/// its project (`occurrence_late`).
pub const OCCURRENCE_LATE: &str = "occurrence.late";

/// What a run did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Detected {
    /// Occurrences newly marked late.
    pub late: usize,
    /// Missed occurrences closed as not done.
    pub closed: usize,
    /// Done occurrences no longer marked late.
    pub cleared: usize,
}

/// An occurrence ticket whose day has come.
struct Row {
    id: Uuid,
    key: String,
    project_id: Uuid,
    series_id: Uuid,
    missed: Missed,
    detached: bool,
    day: Date,
    today: Date,
    late_since: Option<Date>,
    done: bool,
}

const SYSTEM: Author = Author {
    actor_id: None,
    origin: Origin::System,
};

/// The tickets among `ids` marked late (whether still open is the
/// caller's: a done ticket is not late, whatever its mark).
pub async fn marked_late(conn: &mut PgConnection, ids: &[Uuid]) -> Result<HashSet<Uuid>, sqlx::Error> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM issue WHERE id = ANY($1) AND late_since IS NOT NULL",
        ids
    )
    .fetch_all(conn)
    .await?
    .into_iter()
    .collect())
}

/// Marks the missed occurrences of the current tenant late, closes those
/// their series closes, and unmarks the done ones.
pub async fn run(conn: &mut PgConnection) -> Result<Detected, sqlx::Error> {
    let rows: Vec<Row> = sqlx::query!(
        r#"
        SELECT i.id, i.key, i.project_id, i.series_id AS "series_id!", s.missed, i.series_detached,
               coalesce(i.due_date, i.start_date, i.occurrence_date) AS "day!",
               (now() AT TIME ZONE s.time_zone)::date AS "today!",
               i.late_since,
               EXISTS (
                   SELECT 1 FROM workflow_status ws
                   JOIN project_config_version v ON v.id = ws.version_id AND v.state = 'published'
                   WHERE ws.item_id = i.status_id AND ws.category = 'done'
               ) AS "done!"
        FROM issue i
        JOIN recurring_series s ON s.id = i.series_id
        WHERE i.occurrence_date IS NOT NULL
          AND coalesce(i.due_date, i.start_date, i.occurrence_date) <= (now() AT TIME ZONE s.time_zone)::date
        ORDER BY i.series_id, 7, i.id
        "#
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| Row {
        id: r.id,
        key: r.key,
        project_id: r.project_id,
        series_id: r.series_id,
        missed: Missed::parse(&r.missed).unwrap_or_default(),
        detached: r.series_detached,
        day: r.day,
        today: r.today,
        late_since: r.late_since,
        done: r.done,
    })
    .collect();

    let mut done = Detected::default();
    let mut contents: HashMap<Uuid, Option<Content>> = HashMap::new();
    let mut by_series: HashMap<Uuid, Vec<&Row>> = HashMap::new();
    for row in &rows {
        by_series.entry(row.series_id).or_default().push(row);
    }
    let mut series_ids: Vec<Uuid> = by_series.keys().copied().collect();
    series_ids.sort_unstable();
    for series in series_ids {
        let tickets = &by_series[&series];
        let to_close: Vec<Uuid> = match tickets.first() {
            Some(first) if first.missed == Missed::Close => {
                let (Some(today), occurrences) = (
                    local_date(first.today),
                    tickets
                        .iter()
                        .filter_map(|t| {
                            Some(Occurrence {
                                date: local_date(t.day)?,
                                done: t.done,
                            })
                        })
                        .collect::<Vec<_>>(),
                ) else {
                    continue;
                };
                rules::to_close(&occurrences, today)
                    .into_iter()
                    .filter_map(|index| tickets.get(index))
                    .filter(|t| !t.detached)
                    .map(|t| t.id)
                    .collect()
            }
            _ => Vec::new(),
        };
        for row in tickets {
            if row.done {
                if row.late_since.is_some() {
                    sqlx::query!("UPDATE issue SET late_since = NULL WHERE id = $1", row.id)
                        .execute(&mut *conn)
                        .await?;
                    done.cleared += 1;
                }
                continue;
            }
            if to_close.contains(&row.id) {
                if let std::collections::hash_map::Entry::Vacant(entry) = contents.entry(row.project_id) {
                    entry.insert(Content::of(conn, row.project_id).await.ok());
                }
                if let Some(Some(content)) = contents.get(&row.project_id)
                    && close(conn, content, row).await?
                {
                    done.closed += 1;
                }
                continue;
            }
            let (Some(day), Some(today)) = (local_date(row.day), local_date(row.today)) else {
                continue;
            };
            let occurrence = Occurrence {
                date: day,
                done: false,
            };
            if row.late_since.is_none() && rules::is_late(&occurrence, today) {
                mark_late(conn, row, rules::late_from(day)).await?;
                done.late += 1;
            }
        }
    }
    if done != Detected::default() {
        tracing::info!(
            late = done.late,
            closed = done.closed,
            cleared = done.cleared,
            "missed occurrences"
        );
    }
    Ok(done)
}

async fn mark_late(conn: &mut PgConnection, row: &Row, from: domain::dates::Date) -> Result<(), sqlx::Error> {
    let Some(from) = sql_date(from) else {
        return Ok(());
    };
    sqlx::query!("UPDATE issue SET late_since = $2 WHERE id = $1", row.id, from)
        .execute(&mut *conn)
        .await?;
    crate::outbox::record(
        conn,
        &crate::outbox::Event {
            kind: OCCURRENCE_LATE,
            aggregate_type: "issue",
            aggregate_id: row.id,
            payload: serde_json::json!({
                "key": row.key,
                "projectId": row.project_id,
                "seriesId": row.series_id,
                "date": row.day,
                "lateSince": from,
            }),
            actor_id: None,
        },
    )
    .await?;
    Ok(())
}

/// Closes the missed occurrence of `row` as not done: the first done
/// status of its type's workflow; whether it was.
async fn close(conn: &mut PgConnection, content: &Content, row: &Row) -> Result<bool, sqlx::Error> {
    let Some(before) = crate::issues::find(conn, row.id).await? else {
        return Ok(false);
    };
    let Some(status) = content
        .types
        .iter()
        .find(|t| t.item_id == before.type_id)
        .and_then(|t| t.workflow_id)
        .and_then(|w| {
            content
                .workflows
                .statuses_of(w)
                .filter(|s| s.category == "done")
                .min_by_key(|s| s.position)
        })
        .map(|s| s.item_id)
    else {
        return Ok(false);
    };
    let after = crate::issues::transition(conn, row.id, status, before.assignee_id, &before.fields).await?;
    sqlx::query!(
        "UPDATE issue SET not_done = true, late_since = NULL WHERE id = $1",
        row.id
    )
    .execute(&mut *conn)
    .await?;
    let mut entries = crate::tickets::history::changes(
        &crate::tickets::history::snapshot(&before, content),
        &crate::tickets::history::snapshot(&after, content),
    );
    entries.push(Entry::action(Action::ClosedNotDone));
    crate::audit::record(conn, row.id, SYSTEM, &entries).await?;
    crate::outbox::record(
        conn,
        &crate::outbox::Event {
            kind: "issue.transitioned",
            aggregate_type: "issue",
            aggregate_id: row.id,
            payload: serde_json::json!({
                "key": after.key,
                "projectId": after.project_id,
                "fromStatusId": before.status_id,
                "toStatusId": status,
                "notDone": true,
            }),
            actor_id: None,
        },
    )
    .await?;
    Ok(true)
}
