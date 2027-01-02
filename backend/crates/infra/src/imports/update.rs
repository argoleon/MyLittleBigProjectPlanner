//! The tickets an import run again finds here (P01-US04): whether the
//! source, someone here or both changed them since the last time, and what
//! becomes of their values. Nobody is notified, as for a first import.

use domain::audit::Origin;
use domain::import::{Compared, ConflictRule, Finding, Loss, Prepared, Settled, settle};
use sqlx::postgres::PgConnection;
use uuid::Uuid;

use super::plan::{Done, PlanError, Planner, day};
use super::{Import, Item, Known};
use crate::audit::Author;
use crate::issues::Issue;
use crate::tickets::history;

/// What becomes of a ticket already here.
#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    pub done: Done,
    /// What its values lose, when they are replaced, or why it stays.
    pub findings: Vec<Finding>,
    /// Its comments, its time, its files and its links come.
    pub follows: bool,
    /// The ticket as it was and as it becomes, if it changes.
    write: Option<Box<(Issue, Issue)>>,
    /// What to remember of the version read.
    mark: Mark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    /// Both sides hold the same.
    Brought,
    /// Seen; what changed here stays known as such.
    Seen,
    /// Not brought: to read again.
    Behind,
}

fn left(findings: Vec<Finding>) -> Update {
    Update {
        done: Done::Skipped,
        findings,
        follows: false,
        write: None,
        mark: Mark::Behind,
    }
}

/// What becomes of the ticket `known` with what was read of it, `item`:
/// `prepared`, and what that loses. Changes nothing.
pub async fn compare(
    conn: &mut PgConnection,
    planner: &Planner,
    import: &Import,
    item: &Item,
    known: &Known,
    prepared: Option<&Prepared>,
    findings: Vec<Finding>,
) -> Result<Update, PlanError> {
    let Some(prepared) = prepared else {
        return Ok(left(findings));
    };
    // Nobody changes it until the transaction ends.
    crate::issues::lock(conn, known.issue_id).await?;
    let issue = crate::issues::find(conn, known.issue_id)
        .await?
        .ok_or(PlanError::Raced)?;
    let project = planner.project(&item.project_external_id);
    if project.and_then(|p| p.project_id) != Some(issue.project_id) {
        // Another project may have another configuration.
        return Ok(left(vec![Finding::new(Loss::MovedHere, "")]));
    }
    let after = after(planner, item, prepared, &issue);
    let content = planner.content();
    let differs = !history::changes(
        &history::snapshot(&issue, content),
        &history::snapshot(&after, content),
    )
    .is_empty();
    let ticket = Compared {
        source_changed: known.source_hash.as_deref() != Some(super::fingerprint(item).as_str()),
        changed_here: known.issue_version != Some(issue.version),
        differs,
    };
    let stays = |done, mark| Update {
        done,
        findings: Vec::new(),
        follows: true,
        write: None,
        mark,
    };
    let conflict = Done::Conflict(issue.key.clone());
    let done = match settle(ticket, import.conflict_rule) {
        // Changed here alone: a later change at the source is a conflict.
        Settled::Same if ticket.differs => return Ok(stays(Done::Unchanged, Mark::Seen)),
        Settled::Same => return Ok(stays(Done::Unchanged, Mark::Brought)),
        Settled::Conflict(ConflictRule::Keep) => return Ok(stays(conflict, Mark::Seen)),
        Settled::Conflict(ConflictRule::Report) => return Ok(stays(conflict, Mark::Behind)),
        Settled::Conflict(ConflictRule::Overwrite) => conflict,
        Settled::Update => Done::Updated,
    };
    if after.type_id != issue.type_id && !keeps_children(conn, planner, &after).await? {
        return Ok(left(vec![Finding::new(Loss::TypeKept, "")]));
    }
    Ok(Update {
        done,
        findings,
        follows: true,
        write: Some(Box::new((issue, after))),
        mark: Mark::Brought,
    })
}

/// `issue` with the values of `prepared`. It keeps what the source does not
/// hold: the other fields, and the start date if no field there is one.
fn after(planner: &Planner, item: &Item, prepared: &Prepared, issue: &Issue) -> Issue {
    let mut after = issue.clone();
    after.type_id = Uuid::from_u128(prepared.type_id);
    after.status_id = Uuid::from_u128(prepared.status_id);
    after.parent_id = item.parent_here.filter(|_| prepared.keeps_parent).map(|p| p.0);
    after.summary.clone_from(&prepared.summary);
    after.description.clone_from(&item.doc.description);
    prepared.priority.as_str().clone_into(&mut after.priority);
    after.reporter_id = prepared.reporter.map(Uuid::from_u128);
    after.assignee_id = prepared.assignee.map(Uuid::from_u128);
    if planner.fills_start_date() {
        after.start_date = day(prepared.start_date.as_deref());
    }
    after.due_date = day(prepared.due_date.as_deref());
    let mut fields = issue.fields.as_object().cloned().unwrap_or_default();
    for id in planner.filled() {
        fields.remove(&id.to_string());
    }
    for (id, value) in &prepared.fields {
        fields.insert(Uuid::from_u128(*id).to_string(), crate::fields::json_of(value));
    }
    after.fields = serde_json::Value::Object(fields);
    after
}

/// Whether the tickets under `after` may stay there with its new type.
async fn keeps_children(
    conn: &mut PgConnection,
    planner: &Planner,
    after: &Issue,
) -> Result<bool, sqlx::Error> {
    let types = planner.content().type_nodes();
    let parent = after.type_id.as_u128();
    Ok(crate::issues::children(conn, after.id)
        .await?
        .iter()
        .all(|child| {
            types
                .iter()
                .any(|t| t.id == child.type_id.as_u128() && t.parents.contains(&parent))
        }))
}

/// Applies `update` to the ticket `known`, read as `item`.
pub async fn apply(
    conn: &mut PgConnection,
    planner: &Planner,
    import: &Import,
    item: &Item,
    known: &Known,
    update: &Update,
) -> Result<(), PlanError> {
    if let Some(write) = &update.write {
        let (before, after) = write.as_ref();
        crate::issues::replace(conn, after).await?;
        let content = planner.content();
        let entries = history::changes(
            &history::snapshot(before, content),
            &history::snapshot(after, content),
        );
        let author = Author {
            actor_id: import.requested_by,
            origin: Origin::Import,
        };
        crate::audit::record(conn, after.id, author, &entries).await?;
        for (old, new) in [
            (before.reporter_id, after.reporter_id),
            (before.assignee_id, after.assignee_id),
        ] {
            if let Some(person) = new.filter(|_| old != new) {
                crate::watchers::watch(conn, after.id, person).await?;
            }
        }
    }
    match update.mark {
        Mark::Brought => super::mark_brought(conn, item, known.issue_id).await?,
        Mark::Seen => super::mark_seen(conn, item, known.issue_id).await?,
        Mark::Behind => super::mark_behind(conn, item, known.issue_id).await?,
    }
    Ok(())
}
