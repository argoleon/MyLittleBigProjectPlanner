//! Creating a ticket (L05-US01): by a member, on a portal or by an
//! automation rule. Checked against the rules of its project's
//! configuration; its key, history, watchers and `issue.created` event
//! follow.

use std::collections::{BTreeMap, BTreeSet};

use domain::issues::{NewIssue, Parent, Priority, validate_new};
use domain::validation::FieldError;
use sqlx::postgres::PgConnection;
use time::Date;
use uuid::Uuid;

use super::content::{Content, field_defs, read_fields, type_ids_of, unknown_references};
use super::one_day;
use crate::issues::{self as repo, Issue};

/// Why a ticket was not created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotCreated {
    Invalid(Vec<FieldError>),
    /// Its type has no workflow with an initial status.
    NoInitialStatus,
}

/// A new ticket, as its request gives it: what [`insert`] creates.
#[derive(Debug)]
pub struct Creation<'a> {
    pub project_id: Uuid,
    pub project_key: &'a str,
    pub type_id: Uuid,
    pub summary: &'a str,
    /// The rich text document (Tiptap JSON), already read.
    pub description: Option<&'a serde_json::Value>,
    pub priority: Priority,
    pub parent_id: Option<Uuid>,
    /// The parent found for `parent_id`; None also when there is none.
    pub parent: Option<Parent>,
    /// None: a request sent without an account on a portal (L13-US05).
    pub reporter_id: Option<Uuid>,
    pub assignee_id: Option<Uuid>,
    pub start_date: Option<Date>,
    pub due_date: Option<Date>,
    /// Custom field values, by field `item_id`, as the request gives them.
    pub fields: &'a BTreeMap<Uuid, serde_json::Value>,
}

/// Creates the ticket `new` in its project, whose published configuration
/// is `content`, on behalf of `author`, the field errors `errors` already
/// found by the caller included: checks its type, summary, parent, dates
/// and custom fields at creation, gives it the next key and the initial
/// status of its type's workflow, writes `issue.created` to the event
/// outbox, records it in its history and has its reporter and assignee
/// follow it. The caller checks who may create it.
pub async fn insert(
    conn: &mut PgConnection,
    content: &Content,
    author: crate::audit::Author,
    new: &Creation<'_>,
    mut errors: Vec<FieldError>,
) -> Result<Result<Issue, NotCreated>, sqlx::Error> {
    let values = read_fields(new.fields).unwrap_or_else(|e| {
        errors.extend(e);
        BTreeMap::new()
    });
    let type_ids = type_ids_of(&content.fields);
    let defs = field_defs(&content.fields, &type_ids);
    errors.extend(crate::capacity::unplannable(new.start_date, new.due_date));
    let dates_in_order = match (new.start_date, new.due_date) {
        (Some(start), Some(due)) => start <= due,
        _ => true,
    };
    let milestone = content
        .types
        .iter()
        .any(|t| t.item_id == new.type_id && t.is_milestone);
    let checked = NewIssue {
        type_id: new.type_id.as_u128(),
        summary: new.summary,
        parent: new.parent,
        dates_in_order,
        milestone_on_one_day: !milestone || one_day(new.start_date, new.due_date),
        fields: &values,
    };
    if let Err(e) = validate_new(&checked, &content.type_nodes(), &defs) {
        // An unknown parent is already named; it is not missing too.
        let parent_named = errors.iter().any(|e| e.field == "parentId");
        errors.extend(e.into_iter().filter(|e| !(parent_named && e.field == "parentId")));
    }
    let unknown = unknown_references(conn, &content.fields, &values, &errors).await?;
    errors.extend(unknown);
    if !errors.is_empty() {
        // A field the caller found missing may be missing for the ticket too.
        let mut seen = BTreeSet::new();
        errors.retain(|e| seen.insert((e.field.clone(), e.code)));
        return Ok(Err(NotCreated::Invalid(errors)));
    }
    let status = content
        .types
        .iter()
        .find(|t| t.item_id == new.type_id)
        .and_then(|t| t.workflow_id)
        .and_then(|w| content.workflows.statuses_of(w).find(|s| s.is_initial))
        .map(|s| s.item_id);
    let Some(status) = status else {
        return Ok(Err(NotCreated::NoInitialStatus));
    };
    // Only the values given, by field id.
    let stored: serde_json::Map<String, serde_json::Value> = new
        .fields
        .iter()
        .filter(|(id, _)| values.get(&id.as_u128()).is_some_and(|v| !v.is_empty()))
        .map(|(id, json)| (id.to_string(), json.clone()))
        .collect();
    let stored = serde_json::Value::Object(stored);
    let issue = repo::create(
        conn,
        &repo::NewIssue {
            id: crate::id::new_id(),
            project_id: new.project_id,
            project_key: new.project_key,
            type_id: new.type_id,
            status_id: status,
            parent_id: new.parent_id,
            summary: new.summary,
            description: new.description,
            priority: new.priority.as_str(),
            reporter_id: new.reporter_id,
            assignee_id: new.assignee_id,
            start_date: new.start_date,
            due_date: new.due_date,
            fields: &stored,
        },
    )
    .await?;
    crate::outbox::record(
        conn,
        &crate::outbox::Event {
            kind: "issue.created",
            aggregate_type: "issue",
            aggregate_id: issue.id,
            payload: serde_json::json!({
                "key": issue.key,
                "projectId": new.project_id,
                "typeId": issue.type_id,
                "assigneeId": issue.assignee_id,
            }),
            actor_id: author.actor_id,
        },
    )
    .await?;
    crate::audit::record(
        conn,
        issue.id,
        author,
        &[crate::audit::Entry::action(domain::audit::Action::Created)],
    )
    .await?;
    // Its reporter and its assignee follow it.
    if let Some(reporter) = new.reporter_id {
        crate::watchers::watch(conn, issue.id, reporter).await?;
    }
    if let Some(assignee) = issue.assignee_id {
        crate::watchers::watch(conn, issue.id, assignee).await?;
    }
    Ok(Ok(issue))
}
