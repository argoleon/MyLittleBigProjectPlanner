//! Moving a ticket through its workflow (L05-US09): the transitions that
//! leave its status, the fields a transition takes, and what running one
//! does: its condition, the rules of the target status, its validators,
//! its post-functions in order, its comments, history and event.

use std::collections::{BTreeMap, BTreeSet};

use domain::comments::Visibility;
use domain::condition_text::{FieldName, Names, describe};
use domain::conditions::{PersonIs, Test};
use domain::fields::{Kind, Step, Value};
use domain::issues::{Current, IssueChanges, missing_required, validate_changes};
use domain::links::{LinkType, Relation};
use domain::rich_text::{Block, Doc, Inline};
use domain::screens::{FieldRules, resolve};
use domain::transitions::{Actor, Change, Condition, Refusal, Rules, Ticket, apply, evaluate};
use domain::validation::FieldError;
use domain::workflows::Category;
use sqlx::postgres::PgConnection;
use uuid::Uuid;

use super::content::{Content, field_defs, read_fields, stored_values, type_ids_of, unknown_references};
use crate::audit::Author;
use crate::comments::Source;
use crate::issues::{self as repo, Issue};
use crate::workflows::Transition;

/// Who runs transitions on a ticket of `project`: their account, roles
/// reaching the project, groups; `admin`: a tenant admin.
pub async fn actor_of(
    conn: &mut PgConnection,
    account: Uuid,
    project: Uuid,
    admin: bool,
) -> Result<Actor, sqlx::Error> {
    let roles = crate::grants::roles_reaching(conn, account, project).await?;
    let groups = crate::groups::of_members(conn, &[account]).await?;
    Ok(Actor {
        account: account.as_u128(),
        roles: roles.iter().map(Uuid::as_u128).collect(),
        groups: groups.iter().map(|(_, g)| g.id.as_u128()).collect(),
        admin,
    })
}

/// What the conditions of `transitions` read of `issue`: its people and
/// fields, and the status categories of its sub-tasks and linked tickets
/// if one of them asks.
pub async fn ticket_of(
    conn: &mut PgConnection,
    issue: &Issue,
    transitions: &[&Transition],
) -> Result<Ticket, sqlx::Error> {
    let mut ticket = Ticket {
        reporter: issue.reporter_id.map(|id| id.as_u128()),
        assignee: issue.assignee_id.map(|id| id.as_u128()),
        fields: stored_values(&issue.fields),
        ..Ticket::default()
    };
    if transitions.iter().any(|t| t.rules.condition.reads_related()) {
        for related in related(conn, issue.id).await? {
            match related {
                (None, category) => ticket.subtasks.push(category),
                (Some(relation), category) => ticket.links.push((relation, category)),
            }
        }
    }
    Ok(ticket)
}

/// The tickets under the ticket `issue` (no relation) and those linked to
/// it, each with its status category in the published configuration of its
/// project, whoever may see them.
async fn related(
    conn: &mut PgConnection,
    issue: Uuid,
) -> Result<Vec<(Option<Relation>, Category)>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        WITH related AS (
            SELECT status_id, NULL::text AS link_type, true AS from_source
            FROM issue WHERE parent_id = $1
            UNION ALL
            SELECT i.status_id, l.link_type, l.source_id = $1
            FROM issue_link l
            JOIN issue i ON i.id = CASE WHEN l.source_id = $1 THEN l.target_id ELSE l.source_id END
            WHERE l.source_id = $1 OR l.target_id = $1
        )
        SELECT r.link_type, r.from_source AS "from_source!",
               coalesce((
                   SELECT ws.category FROM workflow_status ws
                   JOIN project_config_version v ON v.id = ws.version_id AND v.state = 'published'
                   WHERE ws.item_id = r.status_id
                   LIMIT 1
               ), 'todo') AS "category!"
        FROM related r
        "#,
        issue
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            let relation = match r.link_type {
                Some(link_type) => Some(Relation::of(LinkType::parse(&link_type)?, r.from_source)),
                None => None,
            };
            Some((relation, Category::parse(&r.category)?))
        })
        .collect())
}

/// What `unmet`, a part of the condition of a transition of `content`,
/// asks, in each language of the product (`{"fr": […], "en": […]}`).
pub async fn unmet_texts(
    conn: &mut PgConnection,
    content: &Content,
    unmet: &Condition,
) -> Result<BTreeMap<String, Vec<String>>, sqlx::Error> {
    let named = named_by(unmet, &content.fields);
    let names = Names {
        roles: crate::rule_references::roles(conn, &named.roles)
            .await?
            .into_iter()
            .map(|(id, labels)| (id.as_u128(), labels))
            .collect(),
        groups: crate::rule_references::groups(conn, &named.groups)
            .await?
            .into_iter()
            .map(|(id, name)| (id.as_u128(), name))
            .collect(),
        members: crate::rule_references::members(conn, &named.members)
            .await?
            .into_iter()
            .map(|(id, name)| (id.as_u128(), name))
            .collect(),
        fields: content
            .fields
            .iter()
            .map(|f| {
                (
                    f.item_id.as_u128(),
                    FieldName {
                        labels: &f.label_translations,
                        kind: f.kind,
                        options: &f.options,
                    },
                )
            })
            .collect(),
    };
    Ok(domain::i18n::SUPPORTED_LOCALES
        .into_iter()
        .map(|locale| (locale.to_owned(), describe(unmet, &names, locale == "fr")))
        .collect())
}

/// The roles, groups and members a condition names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Named {
    pub roles: Vec<Uuid>,
    pub groups: Vec<Uuid>,
    pub members: Vec<Uuid>,
}

/// What `condition` names, the values of the user and group fields among
/// `fields` included.
pub fn named_by(condition: &Condition, fields: &[crate::fields::Field]) -> Named {
    let mut named = Named::default();
    let uuids = |ids: &[u128]| ids.iter().map(|id| Uuid::from_u128(*id)).collect::<Vec<_>>();
    for test in condition.tests() {
        match test {
            Test::Roles(ids) => named.roles.extend(uuids(ids)),
            Test::Groups(ids) => named.groups.extend(uuids(ids)),
            Test::Person {
                is: PersonIs::Member(member),
                ..
            } => named.members.push(Uuid::from_u128(*member)),
            Test::Field {
                field,
                value: Value::Text(text),
                ..
            } => {
                let kind = fields
                    .iter()
                    .find(|f| f.item_id.as_u128() == *field)
                    .map(|f| f.kind);
                let id = domain::fields::parse_uuid(text).map(Uuid::from_u128);
                match kind {
                    Some(Kind::User) => named.members.extend(id),
                    Some(Kind::Group) => named.groups.extend(id),
                    _ => {}
                }
            }
            Test::Person { .. } | Test::Field { .. } | Test::Subtasks { .. } | Test::Links { .. } => {}
        }
    }
    named
}

/// The transitions of the workflow of `issue`'s type that leave its status
/// (or any status).
pub fn leaving<'a>(content: &'a Content, issue: &Issue) -> Vec<&'a Transition> {
    let Some(workflow) = content
        .types
        .iter()
        .find(|t| t.item_id == issue.type_id)
        .and_then(|t| t.workflow_id)
    else {
        return Vec::new();
    };
    content
        .workflows
        .transitions_of(workflow)
        .filter(|t| t.from_status_id.is_none_or(|from| from == issue.status_id))
        .collect()
}

/// The fields `transition` lists: those of its transition screen, then its
/// validators.
pub fn wanted(content: &Content, transition: &Transition) -> Vec<u128> {
    let mut wanted: Vec<u128> = transition
        .screen_id
        .and_then(|screen| content.screens.iter().find(|s| s.item_id == screen))
        .map(|s| s.field_ids.iter().map(Uuid::as_u128).collect())
        .unwrap_or_default();
    for validator in &transition.rules.validators {
        if !wanted.contains(validator) {
            wanted.push(*validator);
        }
    }
    wanted
}

/// The fields `transition` takes for `issue`: those it lists and those
/// required at the target status, the rules of the target status applied.
pub fn screen_ids(content: &Content, transition: &Transition, issue: &Issue) -> BTreeSet<u128> {
    let type_ids = type_ids_of(&content.fields);
    let rules: Vec<FieldRules<'_>> = content
        .fields
        .iter()
        .zip(&type_ids)
        .map(|(f, types)| FieldRules {
            id: f.item_id.as_u128(),
            rules: domain::fields::Rules {
                all_types: f.all_types,
                issue_types: types,
                rules: &f.rules,
            },
        })
        .collect();
    resolve(
        &wanted(content, transition),
        &rules,
        issue.type_id.as_u128(),
        Step::Status(transition.to_status_id.as_u128()),
    )
    .into_iter()
    .map(|shown| shown.field)
    .collect()
}

/// Why a transition did not run.
#[derive(Debug, Clone, PartialEq)]
pub enum Refused {
    /// This part of its condition is not met.
    NotMet(Condition),
    /// Field errors: a value refused, a validator's field empty, a field
    /// required at the target status missing.
    Invalid(Vec<FieldError>),
}

/// A transition about to run on a ticket of `project`.
#[derive(Debug, Clone, Copy)]
pub struct Run<'a> {
    pub project: Uuid,
    pub content: &'a Content,
    pub transition: &'a Transition,
    pub actor: &'a Actor,
}

/// Runs `run.transition` on `issue` (locked) as `account`, with the values
/// `fields` of its transition screen: the ticket in its new status, with
/// its comments, history and `issue.transitioned` event; or why not.
pub async fn perform(
    conn: &mut PgConnection,
    author: Author,
    account: Uuid,
    run: &Run<'_>,
    issue: Issue,
    fields: &BTreeMap<Uuid, serde_json::Value>,
) -> Result<Result<Issue, Refused>, sqlx::Error> {
    let Run {
        project,
        content,
        transition,
        actor,
    } = *run;
    // On the ticket as it is, not as its transition screen leaves it.
    let before = ticket_of(conn, &issue, &[transition]).await?;
    if let Some(unmet) = transition.rules.condition.unmet(&before, actor) {
        return Ok(Err(Refused::NotMet(unmet)));
    }
    let rules = Rules {
        condition: Condition::default(),
        ..transition.rules.clone()
    };
    let type_id = issue.type_id.as_u128();
    let to = transition.to_status_id;

    // The values it takes: the fields it lists only, at the target status.
    let mut errors = Vec::new();
    let given = read_fields(fields).unwrap_or_else(|e| {
        errors.extend(e);
        BTreeMap::new()
    });
    let on_screen = screen_ids(content, transition, &issue);
    for id in fields.keys() {
        if !on_screen.contains(&id.as_u128()) {
            errors.push(FieldError::new(format!("fields.{id}"), "not_applicable"));
        }
    }
    let current_values = before.fields.clone();
    let type_ids = type_ids_of(&content.fields);
    let defs = field_defs(&content.fields, &type_ids);
    let changes = IssueChanges {
        summary: None,
        dates_in_order: true,
        milestone_on_one_day: true,
        fields: &given,
    };
    let target = Current {
        type_id,
        status_id: to.as_u128(),
        fields: &current_values,
    };
    if errors.is_empty()
        && let Err(e) = validate_changes(&changes, &target, &defs)
    {
        errors.extend(e);
    }
    let unknown = unknown_references(conn, &content.fields, &given, &errors).await?;
    errors.extend(unknown);
    if !errors.is_empty() {
        return Ok(Err(Refused::Invalid(errors)));
    }

    // The validators and post-functions, on the ticket with its screen values.
    let mut with_screen = current_values.clone();
    for (id, value) in &given {
        if value.is_empty() {
            with_screen.remove(id);
        } else {
            with_screen.insert(*id, value.clone());
        }
    }
    let ticket = Ticket {
        fields: with_screen,
        ..before
    };
    let post = match evaluate(&rules, &ticket, actor) {
        Ok(post) => post,
        Err(refusals) => {
            return Ok(Err(Refused::Invalid(
                refusals
                    .iter()
                    .filter_map(|r| match r {
                        Refusal::FieldRequired(field) => Some(FieldError::new(
                            format!("fields.{}", Uuid::from_u128(*field)),
                            "required",
                        )),
                        Refusal::NotMet(_) => None,
                    })
                    .collect(),
            )));
        }
    };
    let after = apply(&ticket, &post);
    let missing = missing_required(&defs, type_id, Step::Status(to.as_u128()), &after.fields);
    if !missing.is_empty() {
        return Ok(Err(Refused::Invalid(
            missing
                .iter()
                .map(|field| FieldError::new(format!("fields.{}", Uuid::from_u128(*field)), "required"))
                .collect(),
        )));
    }

    // What is stored: the screen values as given, then the post-functions.
    let mut stored = issue.fields.as_object().cloned().unwrap_or_default();
    for (id, json) in fields {
        if given.get(&id.as_u128()).is_some_and(Value::is_empty) {
            stored.remove(&id.to_string());
        } else {
            stored.insert(id.to_string(), json.clone());
        }
    }
    let mut comments = Vec::new();
    for change in &post {
        match change {
            Change::SetField { field, value } => {
                stored.insert(Uuid::from_u128(*field).to_string(), crate::fields::json_of(value));
            }
            Change::ClearField { field } => {
                stored.remove(&Uuid::from_u128(*field).to_string());
            }
            Change::AddComment { text } => comments.push(text.clone()),
            Change::Assign(_) => {}
        }
    }
    let assignee = after.assignee.map(Uuid::from_u128);
    let mut diff = Vec::new();
    if assignee != issue.assignee_id {
        diff.push(serde_json::json!({"field": "assigneeId", "old": issue.assignee_id, "new": assignee}));
    }
    let ids: BTreeSet<&String> = stored
        .keys()
        .chain(issue.fields.as_object().into_iter().flatten().map(|(k, _)| k))
        .collect();
    for id in ids {
        let old = issue.fields.get(id).cloned().unwrap_or_default();
        let new = stored.get(id).cloned().unwrap_or_default();
        if old != new {
            diff.push(serde_json::json!({"field": format!("fields.{id}"), "old": old, "new": new}));
        }
    }
    let stored = serde_json::Value::Object(stored);
    let from = issue.status_id;
    let moved = repo::transition(conn, issue.id, to, assignee, &stored).await?;
    let entries = super::history::changes(
        &super::history::snapshot(&issue, content),
        &super::history::snapshot(&moved, content),
    );
    crate::audit::record(conn, moved.id, author, &entries).await?;
    if let Some(assignee) = moved.assignee_id.filter(|a| Some(*a) != issue.assignee_id) {
        crate::watchers::watch(conn, moved.id, assignee).await?;
    }
    for text in &comments {
        let doc = Doc(vec![Block::Paragraph(vec![Inline::Text {
            text: text.clone(),
            marks: Vec::new(),
        }])]);
        super::comments::write(
            conn,
            &author,
            account,
            &moved,
            Source::Transition,
            Visibility::Internal,
            &doc,
        )
        .await?;
    }
    crate::outbox::record(
        conn,
        &crate::outbox::Event {
            kind: "issue.transitioned",
            aggregate_type: "issue",
            aggregate_id: moved.id,
            payload: serde_json::json!({
                "key": moved.key,
                "projectId": project,
                "transitionId": transition.item_id,
                "fromStatusId": from,
                "toStatusId": to,
                "changes": diff,
                "comments": comments,
            }),
            actor_id: Some(account),
        },
    )
    .await?;
    tracing::info!(target: "audit", actor = %account, issue = %moved.id, key = %moved.key, transition = %transition.item_id, "ticket transitioned");
    Ok(Ok(moved))
}
