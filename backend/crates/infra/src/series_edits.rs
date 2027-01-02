//! Applying a recurring series' edit to its occurrence tickets
//! (specification §9, L11-US04; plan in `domain::series_edit`).
//!
//! - [`tickets_of`] reads the occurrence tickets of a series as the plan
//!   sees them: their rule date and day, done, detached, worked on (a
//!   comment, time logged, an attachment, a link, a sub-task, a sprint, or
//!   a status other than the first).
//! - [`update`] gives a ticket the series' values: type (its status mapped
//!   when the workflow differs), summary, priority, assignee, day, and its
//!   assignments, one per resource of the whole duration (provisional when
//!   overloading, as on creation), with its history and events.
//! - [`detach`] detaches a ticket edited on its own (history entry
//!   `series_detached`); [`remove`] deletes one nobody worked on.

use domain::audit::Action;
use domain::series_edit::Ticket;
use sqlx::postgres::PgConnection;
use time::Date;
use uuid::Uuid;

use crate::audit::{Author, Entry};
use crate::capacity::local_date;
use crate::issues::{self as repo, Issue};
use crate::recurring_series::SeriesResource;
use crate::tickets::Content;

/// An occurrence ticket of a series.
#[derive(Debug, Clone)]
pub struct OccurrenceTicket {
    pub issue: Issue,
    pub ticket: Ticket,
}

/// The occurrence tickets of `series` (its project's configuration
/// `content`), by rule date.
pub async fn tickets_of(
    conn: &mut PgConnection,
    series: Uuid,
    content: &Content,
) -> Result<Vec<OccurrenceTicket>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT i.id, i.occurrence_date AS "planned!", i.series_detached,
               (EXISTS (SELECT 1 FROM comment c WHERE c.issue_id = i.id)
                OR EXISTS (SELECT 1 FROM time_entry t WHERE t.issue_id = i.id)
                OR EXISTS (SELECT 1 FROM attachment a WHERE a.issue_id = i.id)
                OR EXISTS (SELECT 1 FROM issue_link l WHERE l.source_id = i.id OR l.target_id = i.id)
                OR EXISTS (SELECT 1 FROM issue c WHERE c.parent_id = i.id)
                OR EXISTS (SELECT 1 FROM sprint_issue s WHERE s.issue_id = i.id)) AS "worked!"
        FROM issue i
        WHERE i.series_id = $1 AND i.occurrence_date IS NOT NULL
        ORDER BY i.occurrence_date
        "#,
        series
    )
    .fetch_all(&mut *conn)
    .await?;
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let issues = repo::find_many(conn, &ids).await?;
    let mut found = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(issue) = issues.iter().find(|i| i.id == row.id).cloned() else {
            continue;
        };
        let status = content
            .workflows
            .statuses
            .iter()
            .find(|s| s.item_id == issue.status_id);
        let done = status.is_some_and(|s| s.category == "done");
        let initial = status.is_none_or(|s| s.is_initial);
        let Some(planned) = local_date(row.planned) else {
            continue;
        };
        let date = issue
            .due_date
            .or(issue.start_date)
            .and_then(local_date)
            .unwrap_or(planned);
        found.push(OccurrenceTicket {
            ticket: Ticket {
                planned,
                date,
                done,
                detached: row.series_detached,
                worked: row.worked || !initial,
            },
            issue,
        });
    }
    Ok(found)
}

/// Whether the ticket `issue` is an attached occurrence of a series: its
/// series and summary.
pub async fn attached_series(
    conn: &mut PgConnection,
    issue: Uuid,
) -> Result<Option<(Uuid, String)>, sqlx::Error> {
    let row = sqlx::query!(
        r#"
        SELECT s.id, s.summary FROM issue i JOIN recurring_series s ON s.id = i.series_id
        WHERE i.id = $1 AND NOT i.series_detached
        "#,
        issue
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|r| (r.id, r.summary)))
}

/// Detaches the occurrence `issue` from its series, if attached, as
/// `author`; whether it was.
pub async fn detach(conn: &mut PgConnection, issue: Uuid, author: Author) -> Result<bool, sqlx::Error> {
    let Some((series, summary)) = attached_series(conn, issue).await? else {
        return Ok(false);
    };
    sqlx::query!(
        "UPDATE issue SET series_detached = true, version = version + 1 WHERE id = $1",
        issue
    )
    .execute(&mut *conn)
    .await?;
    crate::audit::record(
        conn,
        issue,
        author,
        &[Entry {
            new: Some(serde_json::json!({"seriesId": series, "summary": summary})),
            ..Entry::action(Action::SeriesDetached)
        }],
    )
    .await?;
    Ok(true)
}

/// Deletes the occurrence ticket `issue` nobody worked on (its assignments,
/// watchers and history go with it), as `actor`.
pub async fn remove(conn: &mut PgConnection, issue: &Issue, actor: Option<Uuid>) -> Result<(), sqlx::Error> {
    // Its assignments first: their load and aggregates follow.
    for assignment in crate::assignments::of_issue(conn, issue.id).await? {
        let _ = crate::assignments::delete(conn, assignment.id, None, actor).await?;
    }
    sqlx::query!("DELETE FROM issue WHERE id = $1", issue.id)
        .execute(&mut *conn)
        .await?;
    crate::aggregates::mark_tickets_stale(conn, &[issue.project_id]).await?;
    crate::outbox::record(
        conn,
        &crate::outbox::Event {
            kind: "issue.deleted",
            aggregate_type: "issue",
            aggregate_id: issue.id,
            payload: serde_json::json!({"key": issue.key, "projectId": issue.project_id, "reason": "series_edited"}),
            actor_id: actor,
        },
    )
    .await?;
    tracing::info!(target: "audit", actor = ?actor, issue = %issue.id, key = %issue.key, "occurrence ticket removed with its series' edit");
    Ok(())
}

/// The values a series gives its occurrences.
#[derive(Debug, Clone, Copy)]
pub struct Values<'a> {
    pub summary: &'a str,
    pub type_id: Uuid,
    pub priority: domain::issues::Priority,
    /// The member of the first resource, if any.
    pub assignee: Option<Uuid>,
    /// Its resources, in order.
    pub resources: &'a [SeriesResource],
    pub minutes: i32,
    /// At a fixed time (L11-US06): the occurrence's slot, local to
    /// `time_zone`, booked for each resource assigned; its length is the
    /// assignments' minutes.
    pub slot: Option<domain::time_slot::Slot>,
    pub time_zone: &'a str,
}

/// What [`update`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Updated {
    pub assignments: usize,
    pub provisional: usize,
    /// A resource whose slot was not booked: it overlaps another booking.
    pub overlapping: Option<(Uuid, domain::time_slot::Period)>,
}

/// Gives the occurrence `issue` (locked, of `content`'s project) `values`
/// on `date`, as `author` (`account` acting), moved to `series` when given
/// (a split): history and events as any edit.
#[allow(clippy::too_many_arguments)]
pub async fn update(
    conn: &mut PgConnection,
    author: Author,
    account: Uuid,
    content: &Content,
    issue: Issue,
    values: &Values<'_>,
    date: Date,
    series: Option<Uuid>,
) -> Result<Updated, sqlx::Error> {
    let mut issue = issue;
    if issue.type_id != values.type_id {
        issue = retype(conn, author, content, issue, values.type_id).await?;
    }
    let edit = crate::tickets::edit::Edit {
        summary: Some(values.summary),
        priority: Some(values.priority),
        assignee: Some(values.assignee),
        start_date: Some(Some(date)),
        due_date: Some(Some(date)),
        ..crate::tickets::edit::Edit::default()
    };
    let project = issue.project_id;
    let issue_id = issue.id;
    // The series' values are valid ones: a refusal leaves the ticket as is.
    let _ = crate::tickets::edit::apply(conn, author, account, project, issue, content, &edit).await?;
    if let Some(series) = series {
        sqlx::query!("UPDATE issue SET series_id = $2 WHERE id = $1", issue_id, series)
            .execute(&mut *conn)
            .await?;
    }
    for assignment in crate::assignments::of_issue(conn, issue_id).await? {
        let _ = crate::assignments::delete(conn, assignment.id, None, Some(account)).await?;
    }
    let (Some(load_from), Some(load_to)) = (
        date.checked_sub(time::Duration::days(1)),
        date.checked_add(time::Duration::days(1)),
    ) else {
        return Ok(Updated::default());
    };
    let calendars: Vec<(Uuid, Option<Uuid>)> = values
        .resources
        .iter()
        .map(|r| (r.resource_id, r.calendar_id))
        .collect();
    let inputs = crate::day_capacity::load(conn, &calendars, load_from, load_to).await?;
    let mut done = Updated::default();
    let minutes = values.slot.map_or(values.minutes, |s| {
        i32::try_from(s.minutes()).unwrap_or(values.minutes)
    });
    let period = match (values.slot, local_date(date)) {
        (Some(slot), Some(day)) => crate::time_slots::periods(conn, values.time_zone, &[(day, slot)])
            .await?
            .pop(),
        _ => None,
    };
    for resource in values.resources {
        if let crate::occurrences::Assigned::Yes {
            provisional,
            assignment,
        } = crate::occurrences::assign(conn, &inputs, issue_id, resource, date, minutes).await?
        {
            done.assignments += 1;
            done.provisional += usize::from(provisional);
            if let Some(period) = period
                && !crate::time_slots::book(conn, issue_id, resource.resource_id, assignment, period).await?
                && done.overlapping.is_none()
            {
                done.overlapping = Some((resource.resource_id, period));
            }
        }
    }
    Ok(done)
}

/// Gives `issue` the type `type_id` of the same project: its status kept
/// when the new type's workflow has it, else one of the same category,
/// else its first; history entries for both.
async fn retype(
    conn: &mut PgConnection,
    author: Author,
    content: &Content,
    issue: Issue,
    type_id: Uuid,
) -> Result<Issue, sqlx::Error> {
    let Some(workflow) = content
        .types
        .iter()
        .find(|t| t.item_id == type_id)
        .and_then(|t| t.workflow_id)
    else {
        return Ok(issue);
    };
    let statuses: Vec<_> = content.workflows.statuses_of(workflow).collect();
    let category = content
        .workflows
        .statuses
        .iter()
        .find(|s| s.item_id == issue.status_id)
        .map(|s| s.category.as_str());
    let Some(status) = statuses
        .iter()
        .find(|s| s.item_id == issue.status_id)
        .or_else(|| statuses.iter().find(|s| Some(s.category.as_str()) == category))
        .or_else(|| statuses.iter().find(|s| s.is_initial))
        .map(|s| s.item_id)
    else {
        return Ok(issue);
    };
    sqlx::query!(
        "UPDATE issue SET type_id = $2, status_id = $3, version = version + 1, updated_at = now() WHERE id = $1",
        issue.id,
        type_id,
        status
    )
    .execute(&mut *conn)
    .await?;
    crate::calculated::refresh(conn, &[issue.id]).await?;
    crate::aggregates::mark_tickets_stale(conn, &[issue.project_id]).await?;
    let Some(updated) = repo::find(conn, issue.id).await? else {
        return Ok(issue);
    };
    let entries = crate::tickets::history::changes(
        &crate::tickets::history::snapshot(&issue, content),
        &crate::tickets::history::snapshot(&updated, content),
    );
    crate::audit::record(conn, updated.id, author, &entries).await?;
    Ok(updated)
}
