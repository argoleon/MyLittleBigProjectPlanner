//! Running the automation rules (P02-US03, specification §5).
//!
//! An event of a ticket whose configuration has enabled rules for it queues
//! one job ([`queue`], [`EVENT_JOB`]); the time of a scheduled rule queues
//! one that queues a job per ticket ([`queue_due`], [`SCHEDULE_JOB`]). Each
//! job locks its ticket and runs its rules in order, as the "Automation"
//! identity of the tenant: it holds no role, signs in nowhere, acts on the
//! projects of the configuration only, and follows the conditions and the
//! required fields of the ticket like anyone.
//!
//! The actions of a rule are done together or not at all: they run in a
//! savepoint, given up at the first one refused. The run is logged in the
//! same transaction, so that a job tried again does nothing twice.

use std::collections::BTreeMap;

use domain::audit::Origin;
use domain::automation::{
    Action, Assignee, Happened, MAX_SCHEDULED_TICKETS, NewValue, Place, Rule, Status, TicketField, Verdict,
    fill, verdict,
};
use domain::comments::Visibility;
use domain::dates::Date as LocalDate;
use domain::issues::{Parent, Priority};
use domain::links::{Link, LinkType};
use domain::query::{
    Clause, CompareOp, Condition, Expr, Field, Query, Span, SystemField, Value as QueryValue,
};
use domain::rich_text::{Block, Doc, Inline};
use domain::transitions::{Actor, AssignTo, PostFunction};
use domain::validation::FieldError;
use serde::{Deserialize, Serialize};
use sqlx::Connection;
use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use time::Date;
use uuid::Uuid;

use crate::audit::Author;
use crate::automations::{
    self, ActionDone, ErrorDoc, Failure, NewRun, Outcome, RecipientsDoc, StoredRule, TriggerDoc, field_of,
};
use crate::issues::Issue;
use crate::nodes::Node;
use crate::search::{Context, SearchError};
use crate::tickets::content::{Content, ContentError};
use crate::tickets::create::{Creation, NotCreated};
use crate::tickets::transition::{Refused, Run as TransitionRun};

/// Job running the rules an outbox event starts.
pub const EVENT_JOB: &str = "automation.run";
/// Job running a scheduled rule: on its tickets, each in a job of its own.
pub const SCHEDULE_JOB: &str = "automation.schedule";
/// The outbox event of a rule notifying people.
pub const NOTIFIED: &str = "automation.notified";

/// Payload of [`EVENT_JOB`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventJob {
    pub event_id: Uuid,
}

/// Payload of [`SCHEDULE_JOB`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleJob {
    pub config_id: Uuid,
    pub rule_id: Uuid,
    /// The day it runs for, in the time zone of the tenant.
    pub day: String,
    /// None: find its tickets.
    #[serde(default)]
    pub issue_id: Option<Uuid>,
}

/// Why a rule did nothing ([`Failure::code`]).
pub mod reason {
    /// Its condition cannot be read or names what no longer exists.
    pub const CONDITION_INVALID: &str = "condition_invalid";
    /// Nobody active made the change.
    pub const NO_AUTHOR: &str = "no_author";
    /// No transition leads there from the ticket's status.
    pub const NO_TRANSITION: &str = "no_transition";
    /// The transition has a condition the ticket, or a rule, does not meet.
    pub const CONDITION_NOT_MET: &str = "condition_not_met";
    /// The transition assigns the ticket to whoever takes it: a rule is
    /// nobody.
    pub const ASSIGNS_TAKER: &str = "assigns_taker";
    /// Field errors.
    pub const VALIDATION_FAILED: &str = "validation_failed";
    /// The type created has no usable workflow.
    pub const WORKFLOW_INVALID: &str = "workflow_invalid";
    /// The database refused it.
    pub const UNEXPECTED: &str = "unexpected";
}

fn json_error(e: serde_json::Error) -> sqlx::Error {
    sqlx::Error::Encode(Box::new(e))
}

// --- From an event to a job -------------------------------------------------

/// What the outbox event of `kind` tells happened to its ticket; none when
/// no rule can start from it.
fn happened_of(kind: &str, payload: &serde_json::Value) -> Option<Happened> {
    let fields = || {
        payload
            .get("changes")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|change| field_of(change.get("field")?.as_str()?))
            .collect()
    };
    match kind {
        "issue.created" => Some(Happened::Created),
        "comment.created" => Some(Happened::Commented),
        "issue.updated" => Some(Happened::Changed {
            fields: fields(),
            status: None,
        }),
        "issue.transitioned" => Some(Happened::Changed {
            fields: fields(),
            status: payload
                .get("toStatusId")
                .and_then(serde_json::Value::as_str)
                .and_then(|id| Uuid::parse_str(id).ok())
                .map(|id| id.as_u128()),
        }),
        _ => None,
    }
}

/// Queues the run of the rules that the event `event_id` starts, if the
/// published configuration of its ticket has some enabled; whether it did.
pub async fn queue(
    conn: &mut PgConnection,
    event_id: Uuid,
    kind: &str,
    issue: Uuid,
    payload: &serde_json::Value,
) -> Result<bool, sqlx::Error> {
    let Some(happened) = happened_of(kind, payload) else {
        return Ok(false);
    };
    let triggers = sqlx::query_scalar!(
        r#"
        SELECT r.trigger AS "trigger: Json<TriggerDoc>"
        FROM issue i
        JOIN node n ON n.id = i.project_id AND n.archived_at IS NULL
        JOIN project_config_version v ON v.config_id = n.config_id AND v.state = 'published'
        JOIN automation_rule r ON r.version_id = v.id AND r.trigger_kind <> 'scheduled'
        WHERE i.id = $1
          AND NOT EXISTS (SELECT 1 FROM automation_off o
                          WHERE o.config_id = v.config_id AND o.item_id = r.item_id)
        "#,
        issue
    )
    .fetch_all(&mut *conn)
    .await?;
    if !triggers
        .iter()
        .any(|doc| doc.0.read().is_ok_and(|trigger| trigger.matches(&happened)))
    {
        return Ok(false);
    }
    let payload = serde_json::to_value(EventJob { event_id }).map_err(json_error)?;
    crate::jobs::enqueue(conn, EVENT_JOB, &payload).await?;
    Ok(true)
}

/// Queues the scheduled rules whose time came, in every tenant, each once a
/// day; how many. Between tenants: only the functions of the migration read
/// and write there.
pub async fn queue_due(conn: &mut PgConnection) -> Result<usize, sqlx::Error> {
    let scheduled = sqlx::query!(
        r#"
        SELECT tenant_id AS "tenant_id!", config_id AS "config_id!", item_id AS "item_id!",
               trigger AS "trigger!: Json<TriggerDoc>", is_off AS "is_off!", local_now AS "local_now!",
               published_at AS "published_at!"
        FROM app_scheduled_automations()
        "#
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut queued = 0;
    for rule in scheduled {
        let Ok(domain::automation::Trigger::Scheduled(schedule)) = rule.trigger.0.read() else {
            continue;
        };
        let now = rule.local_now;
        let minute = u16::from(now.hour()) * 60 + u16::from(now.minute());
        let due = LocalDate::parse(&now.date().to_string())
            .and_then(|today| schedule.due(today, minute))
            .and_then(crate::capacity::sql_date);
        let Some(day) = due else {
            continue;
        };
        // Not for a time that had passed when it was published.
        let time = day.midnight() + time::Duration::minutes(i64::from(schedule.minute));
        if time <= rule.published_at {
            continue;
        }
        let run = sqlx::query_scalar!(
            r#"SELECT app_queue_scheduled_automation($1, $2, $3, $4, $5) AS "queued!""#,
            rule.tenant_id,
            rule.config_id,
            rule.item_id,
            day,
            !rule.is_off
        )
        .fetch_one(&mut *conn)
        .await?;
        queued += usize::from(run);
    }
    Ok(queued)
}

// --- Running ----------------------------------------------------------------

/// The identity the rules of the current tenant act as, created at first
/// use.
pub async fn identity(conn: &mut PgConnection) -> Result<Uuid, sqlx::Error> {
    let find = "SELECT id FROM automation_identity WHERE tenant_id = app_current_tenant()";
    if let Some(id) = sqlx::query_scalar(find).fetch_optional(&mut *conn).await? {
        return Ok(id);
    }
    sqlx::query!(
        r#"
        INSERT INTO automation_identity (id, tenant_id) VALUES ($1, app_current_tenant())
        ON CONFLICT (tenant_id) DO NOTHING
        "#,
        crate::id::new_id()
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query_scalar(find).fetch_one(conn).await
}

/// The day it is in the time zone of the tenant, and that time zone.
async fn today(conn: &mut PgConnection) -> Result<(Date, String), sqlx::Error> {
    let row = sqlx::query!(
        r#"
        SELECT (now() AT TIME ZONE time_zone)::date AS "today!", time_zone
        FROM tenant WHERE id = app_current_tenant()
        "#
    )
    .fetch_one(conn)
    .await?;
    Ok((row.today, row.time_zone))
}

/// What a rule runs in.
#[derive(Debug)]
pub struct Ground {
    pub config: Uuid,
    pub content: Content,
    pub project: Node,
    identity: Uuid,
    today: Date,
    time_zone: String,
}

impl Ground {
    /// Around the ticket `issue`; none when no rule runs there: its project
    /// is archived or has no published configuration.
    pub async fn of(conn: &mut PgConnection, issue: &Issue) -> Result<Option<Self>, sqlx::Error> {
        let Some(project) = crate::nodes::find(conn, issue.project_id).await? else {
            return Ok(None);
        };
        if project.archived {
            return Ok(None);
        }
        let Some(config) = crate::configs::of_project(conn, project.id).await? else {
            return Ok(None);
        };
        let content = match Content::of_config(conn, config).await {
            Ok(content) => content,
            Err(ContentError::NotFound) => return Ok(None),
            Err(ContentError::Database(e)) => return Err(e),
        };
        let (today, time_zone) = today(conn).await?;
        Ok(Some(Self {
            config,
            content,
            project,
            identity: identity(conn).await?,
            today,
            time_zone,
        }))
    }
}

/// The tickets matching the condition `text` in `projects`, `limit` of them
/// at most; `only`: that ticket alone.
async fn matching(
    conn: &mut PgConnection,
    identity: Uuid,
    time_zone: &str,
    projects: &[Uuid],
    text: &str,
    only: Option<&Issue>,
    limit: usize,
) -> Result<Result<Vec<Issue>, Failure>, sqlx::Error> {
    let invalid = || Failure {
        code: reason::CONDITION_INVALID.to_owned(),
        ..Failure::default()
    };
    let Ok(mut query) = domain::query::parse(text) else {
        return Ok(Err(invalid()));
    };
    if let Some(issue) = only {
        let this = Expr::Clause(Clause {
            field: Field::System(SystemField::Key),
            condition: Condition::Compare(CompareOp::Eq, QueryValue::Text(issue.key.clone())),
            span: Span::new(0, 0),
        });
        query = Query {
            filter: Some(match query.filter {
                Some(filter) => Expr::And(Box::new(this), Box::new(filter)),
                None => this,
            }),
            order_by: Vec::new(),
        };
    }
    let context = Context {
        account_id: identity,
        time_zone,
        visible_projects: Some(projects),
        audience: crate::full_text::Audience::Members,
    };
    match crate::search::search(conn, &query, &context, None, limit, false).await {
        Ok(page) => Ok(Ok(page.items)),
        Err(SearchError::Query(_) | SearchError::Cursor) => Ok(Err(invalid())),
        Err(SearchError::Database(e)) => Err(e),
    }
}

/// Whether `issue` meets the condition of `rule`.
pub async fn holds(
    conn: &mut PgConnection,
    ground: &Ground,
    rule: &Rule,
    issue: &Issue,
) -> Result<Result<bool, Failure>, sqlx::Error> {
    if rule.condition.is_empty() {
        return Ok(Ok(true));
    }
    let found = matching(
        conn,
        ground.identity,
        &ground.time_zone,
        &[ground.project.id],
        &rule.condition,
        Some(issue),
        1,
    )
    .await?;
    Ok(found.map(|issues| !issues.is_empty()))
}

/// Sets what the events and the history written next say of their origin
/// (`outbox_event.automation_depth`, `audit_log.rule_name`), until the end
/// of the transaction or the next call.
async fn mark(conn: &mut PgConnection, depth: &str, rule: &str) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        SELECT set_config('app.automation_depth', $1, true) AS "depth!",
               set_config('app.automation_rule', $2, true) AS "rule!"
        "#,
        depth,
        rule
    )
    .fetch_one(conn)
    .await?;
    Ok(())
}

/// Whether trying again could help: a conflict between transactions or a
/// lost connection, not a row the database refuses.
fn is_transient(error: &sqlx::Error) -> bool {
    error.as_database_error().is_none_or(|e| {
        e.code()
            .is_none_or(|code| !code.starts_with("23") && !code.starts_with("22"))
    })
}

/// Does the actions of `rule` on `issue` (locked), all or none, as started
/// by a change of `starter` `depth` rules away from a person's. With
/// `keep` false, nothing is kept: what they would do.
pub async fn attempt(
    conn: &mut PgConnection,
    ground: &Ground,
    rule: &Rule,
    issue: Issue,
    starter: Option<Uuid>,
    depth: i32,
    keep: bool,
) -> Result<Outcome, sqlx::Error> {
    let name = serde_json::to_string(&rule.name).map_err(json_error)?;
    let mut savepoint = conn.begin().await?;
    mark(&mut savepoint, &(depth + 1).to_string(), &name).await?;
    let mut outcome = Outcome::default();
    let mut issue = issue;
    for (index, action) in rule.actions.iter().enumerate() {
        let failure = match act(&mut savepoint, ground, action, &issue, starter).await {
            Ok(Ok(done)) => {
                outcome.actions.push(ActionDone {
                    kind: action.kind().to_owned(),
                    changed: done.changed,
                    issue_key: done.created,
                });
                if let Some(after) = done.issue {
                    issue = after;
                }
                continue;
            }
            Ok(Err(failure)) => failure,
            Err(error) if is_transient(&error) => return Err(error),
            Err(error) => {
                tracing::warn!(error = %error, action = action.kind(), "automation action refused by the database");
                failed(reason::UNEXPECTED)
            }
        };
        savepoint.rollback().await?;
        return Ok(Outcome {
            actions: Vec::new(),
            failure: Some(Failure {
                action: Some(index),
                ..failure
            }),
        });
    }
    if keep {
        mark(&mut savepoint, "", "").await?;
        savepoint.commit().await?;
    } else {
        savepoint.rollback().await?;
    }
    Ok(outcome)
}

fn failed(code: &str) -> Failure {
    Failure {
        code: code.to_owned(),
        ..Failure::default()
    }
}

fn refused(errors: Vec<FieldError>) -> Failure {
    Failure {
        errors: errors
            .into_iter()
            .map(|e| ErrorDoc {
                field: e.field,
                code: e.code.to_owned(),
            })
            .collect(),
        ..failed(reason::VALIDATION_FAILED)
    }
}

/// What an action did.
#[derive(Debug, Default)]
struct Done {
    changed: bool,
    /// The ticket since.
    issue: Option<Issue>,
    /// The key of the ticket created.
    created: Option<String>,
}

/// Plain text as a document, a paragraph per line.
fn paragraphs(text: &str) -> Doc {
    Doc(text
        .trim()
        .lines()
        .map(|line| {
            Block::Paragraph(if line.trim().is_empty() {
                Vec::new()
            } else {
                vec![Inline::Text {
                    text: line.trim_end().to_owned(),
                    marks: Vec::new(),
                }]
            })
        })
        .collect())
}

/// The first `max` characters of `text`: a summary filled with another may
/// be too long.
fn shortened(text: &str, max: usize) -> String {
    text.trim().chars().take(max).collect()
}

async fn act(
    conn: &mut PgConnection,
    ground: &Ground,
    action: &Action,
    issue: &Issue,
    starter: Option<Uuid>,
) -> Result<Result<Done, Failure>, sqlx::Error> {
    let author = Author {
        actor_id: Some(ground.identity),
        origin: Origin::Automation,
    };
    match action {
        Action::SetField { field, value } => set_field(conn, ground, author, *field, value, issue).await,
        Action::Assign(assignee) => {
            let member = match assignee {
                Assignee::Nobody => None,
                Assignee::Member(id) => Some(Uuid::from_u128(*id)),
                Assignee::Reporter => issue.reporter_id,
                Assignee::Author => match starter {
                    Some(starter) => Some(starter),
                    None => return Ok(Err(failed(reason::NO_AUTHOR))),
                },
            };
            // A rule or a service account made the change: nobody to assign.
            if *assignee == Assignee::Author
                && let Some(member) = member
                && crate::rule_references::members(conn, &[member]).await?.is_empty()
            {
                return Ok(Err(failed(reason::NO_AUTHOR)));
            }
            let edit = crate::tickets::edit::Edit {
                assignee: Some(member),
                ..Default::default()
            };
            edited(conn, ground, author, issue, &edit).await
        }
        Action::Transition { to } => transition(conn, ground, author, Uuid::from_u128(*to), issue).await,
        Action::Comment { text, public } => {
            let doc = paragraphs(&fill(text, &issue.key, &issue.summary));
            crate::tickets::comments::write(
                conn,
                &author,
                ground.identity,
                issue,
                crate::comments::Source::Automation,
                if *public {
                    Visibility::Public
                } else {
                    Visibility::Internal
                },
                &doc,
            )
            .await?;
            Ok(Ok(Done {
                changed: true,
                ..Done::default()
            }))
        }
        Action::CreateTicket {
            issue_type,
            summary,
            description,
            place,
        } => {
            let new = NewTicket {
                issue_type: Uuid::from_u128(*issue_type),
                summary,
                description: description.as_deref(),
                place: *place,
            };
            create(conn, ground, author, &new, issue).await
        }
        Action::Notify { recipients, message } => {
            crate::outbox::record(
                conn,
                &crate::outbox::Event {
                    kind: NOTIFIED,
                    aggregate_type: "issue",
                    aggregate_id: issue.id,
                    payload: serde_json::json!({
                        "key": issue.key,
                        "projectId": issue.project_id,
                        "recipients": RecipientsDoc::of(recipients),
                        "text": fill(message, &issue.key, &issue.summary),
                    }),
                    actor_id: Some(ground.identity),
                },
            )
            .await?;
            Ok(Ok(Done {
                changed: true,
                ..Done::default()
            }))
        }
    }
}

async fn edited(
    conn: &mut PgConnection,
    ground: &Ground,
    author: Author,
    issue: &Issue,
    edit: &crate::tickets::edit::Edit<'_>,
) -> Result<Result<Done, Failure>, sqlx::Error> {
    let edited = crate::tickets::edit::apply(
        conn,
        author,
        ground.identity,
        ground.project.id,
        issue.clone(),
        &ground.content,
        edit,
    )
    .await?;
    Ok(match edited {
        Ok(edited) => Ok(Done {
            changed: edited.changed,
            issue: Some(edited.issue),
            created: None,
        }),
        Err(errors) => Err(refused(errors)),
    })
}

async fn set_field(
    conn: &mut PgConnection,
    ground: &Ground,
    author: Author,
    field: TicketField,
    value: &NewValue,
    issue: &Issue,
) -> Result<Result<Done, Failure>, sqlx::Error> {
    let name = automations::field_name(field);
    let invalid = || refused(vec![FieldError::new(name.clone(), "invalid")]);
    let json = match value {
        NewValue::Clear => serde_json::Value::Null,
        NewValue::Value(value) => crate::fields::json_of(value),
        NewValue::InDays(days) => match ground.today.checked_add(time::Duration::days(i64::from(*days))) {
            Some(date) => date.to_string().into(),
            None => return Ok(Err(invalid())),
        },
    };
    let mut edit = crate::tickets::edit::Edit::default();
    match field {
        TicketField::Priority => match json.as_str().and_then(Priority::parse) {
            Some(priority) => edit.priority = Some(priority),
            None => return Ok(Err(invalid())),
        },
        TicketField::StartDate | TicketField::DueDate => {
            let date = match json.as_str() {
                None => None,
                Some(text) => match LocalDate::parse(text).and_then(crate::capacity::sql_date) {
                    Some(date) => Some(date),
                    None => return Ok(Err(invalid())),
                },
            };
            if field == TicketField::StartDate {
                edit.start_date = Some(date);
            } else {
                edit.due_date = Some(date);
            }
        }
        TicketField::Custom(id) => {
            edit.fields = BTreeMap::from([(Uuid::from_u128(id), json)]);
        }
        TicketField::Summary | TicketField::Description | TicketField::Assignee => {
            return Ok(Err(invalid()));
        }
    }
    edited(conn, ground, author, issue, &edit).await
}

/// Takes the first transition to `to` whose condition the ticket meets.
async fn transition(
    conn: &mut PgConnection,
    ground: &Ground,
    author: Author,
    to: Uuid,
    issue: &Issue,
) -> Result<Result<Done, Failure>, sqlx::Error> {
    if issue.status_id == to {
        return Ok(Ok(Done::default()));
    }
    // Nobody: no role, no group, and conditions apply to it.
    let actor = Actor {
        account: ground.identity.as_u128(),
        ..Actor::default()
    };
    let mut why = failed(reason::NO_TRANSITION);
    for transition in crate::tickets::transition::leaving(&ground.content, issue) {
        if transition.to_status_id != to {
            continue;
        }
        if transition
            .rules
            .post_functions
            .contains(&PostFunction::Assign(AssignTo::CurrentUser))
        {
            why = failed(reason::ASSIGNS_TAKER);
            continue;
        }
        let run = TransitionRun {
            project: ground.project.id,
            content: &ground.content,
            transition,
            actor: &actor,
        };
        match crate::tickets::transition::perform(
            conn,
            author,
            ground.identity,
            &run,
            issue.clone(),
            &BTreeMap::new(),
        )
        .await?
        {
            Ok(moved) => {
                return Ok(Ok(Done {
                    changed: true,
                    issue: Some(moved),
                    created: None,
                }));
            }
            Err(Refused::NotMet(unmet)) => {
                why = Failure {
                    conditions: crate::tickets::transition::unmet_texts(conn, &ground.content, &unmet)
                        .await?,
                    ..failed(reason::CONDITION_NOT_MET)
                };
            }
            Err(Refused::Invalid(errors)) => why = refused(errors),
        }
    }
    Ok(Err(why))
}

/// A ticket a rule creates.
struct NewTicket<'a> {
    issue_type: Uuid,
    summary: &'a str,
    description: Option<&'a str>,
    place: Place,
}

async fn create(
    conn: &mut PgConnection,
    ground: &Ground,
    author: Author,
    new: &NewTicket<'_>,
    issue: &Issue,
) -> Result<Result<Done, Failure>, sqlx::Error> {
    let summary = shortened(
        &fill(new.summary, &issue.key, &issue.summary),
        domain::issues::SUMMARY_MAX_CHARS,
    );
    let description = new
        .description
        .map(|text| crate::rich_text::to_json(&paragraphs(&fill(text, &issue.key, &issue.summary))));
    let under = new.place == Place::Under;
    let created = crate::tickets::create::insert(
        conn,
        &ground.content,
        author,
        &Creation {
            project_id: ground.project.id,
            project_key: &ground.project.key,
            type_id: new.issue_type,
            summary: &summary,
            description: description.as_ref(),
            priority: Priority::default(),
            parent_id: under.then_some(issue.id),
            parent: under.then(|| Parent {
                type_id: issue.type_id.as_u128(),
                same_project: true,
            }),
            reporter_id: Some(ground.identity),
            assignee_id: None,
            start_date: None,
            due_date: None,
            fields: &BTreeMap::new(),
        },
        Vec::new(),
    )
    .await?;
    let created = match created {
        Ok(created) => created,
        Err(NotCreated::Invalid(errors)) => return Ok(Err(refused(errors))),
        Err(NotCreated::NoInitialStatus) => return Ok(Err(failed(reason::WORKFLOW_INVALID))),
    };
    if new.place == Place::Linked {
        let link = Link {
            source: created.id.as_u128(),
            target: issue.id.as_u128(),
            link_type: LinkType::RelatesTo,
        };
        // New, it has no link yet.
        let _ = crate::tickets::links::add(conn, author, ground.identity, &link, 0, &created, issue).await?;
    }
    Ok(Ok(Done {
        changed: true,
        issue: None,
        created: Some(created.key),
    }))
}

// --- The jobs ---------------------------------------------------------------

/// What a job ran.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Ran {
    pub done: usize,
    pub failed: usize,
    /// Stopped (a likely loop) or over the limit of the tenant.
    pub held_back: usize,
}

/// What starts the rules of a job on a ticket.
struct Cause<'a> {
    /// The event or the day.
    run_of: &'a str,
    starter: Option<Uuid>,
    depth: i32,
}

/// Runs the rules the event of `job` starts, at most `limit` runs per hour
/// in the tenant.
pub async fn run_event(conn: &mut PgConnection, job: &EventJob, limit: u32) -> Result<Ran, sqlx::Error> {
    let event = sqlx::query!(
        "SELECT kind, aggregate_id, payload, actor_id, automation_depth FROM outbox_event WHERE id = $1",
        job.event_id
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(event) = event else {
        return Ok(Ran::default());
    };
    let Some(happened) = happened_of(&event.kind, &event.payload) else {
        return Ok(Ran::default());
    };
    let cause = Cause {
        run_of: &job.event_id.to_string(),
        starter: event.actor_id,
        depth: event.automation_depth,
    };
    run_rules(conn, event.aggregate_id, &cause, limit, None, &|rule| {
        rule.rule.trigger.matches(&happened)
    })
    .await
}

/// Runs the scheduled rule of `job` on its ticket, or queues a job for each
/// ticket that meets its condition.
pub async fn run_schedule(
    conn: &mut PgConnection,
    job: &ScheduleJob,
    limit: u32,
) -> Result<Ran, sqlx::Error> {
    if let Some(issue) = job.issue_id {
        let cause = Cause {
            run_of: &job.day,
            starter: None,
            depth: 0,
        };
        return run_rules(conn, issue, &cause, limit, Some(job.config_id), &|rule| {
            rule.item_id == job.rule_id
        })
        .await;
    }
    let Some(config) = crate::configs::find(conn, job.config_id).await? else {
        return Ok(Ran::default());
    };
    let rules = automations::list(conn, config.id, config.published.id).await?;
    let Some(rule) = rules.iter().find(|r| r.item_id == job.rule_id && r.enabled) else {
        return Ok(Ran::default());
    };
    let projects: Vec<Uuid> = crate::configs::projects(conn, config.id)
        .await?
        .into_iter()
        .filter(|p| !p.archived)
        .map(|p| p.id)
        .collect();
    let (_, time_zone) = today(conn).await?;
    let identity = identity(conn).await?;
    let found = matching(
        conn,
        identity,
        &time_zone,
        &projects,
        &rule.rule.condition,
        None,
        MAX_SCHEDULED_TICKETS,
    )
    .await?;
    let Ok(issues) = found else {
        // Checked at publication; what it names outside the configuration
        // (a version, a node) may be gone since.
        tracing::warn!(rule = %job.rule_id, config = %job.config_id, "condition of a scheduled automation not readable");
        return Ok(Ran {
            failed: 1,
            ..Ran::default()
        });
    };
    if issues.len() == MAX_SCHEDULED_TICKETS {
        tracing::warn!(rule = %job.rule_id, config = %job.config_id, limit = MAX_SCHEDULED_TICKETS, "scheduled automation limited to its first tickets");
    }
    for issue in issues {
        let one = ScheduleJob {
            issue_id: Some(issue.id),
            ..job.clone()
        };
        let payload = serde_json::to_value(one).map_err(json_error)?;
        crate::jobs::enqueue(conn, SCHEDULE_JOB, &payload).await?;
    }
    Ok(Ran::default())
}

/// Runs on the ticket `issue_id` the enabled rules of its configuration
/// that `started` picks, in order. Their conditions are all judged first,
/// on the ticket as the change left it: what a rule does then starts others
/// as a change of its own, one step further in the chain, and never lets
/// them run twice for it. `config`: only if it is still its configuration.
async fn run_rules(
    conn: &mut PgConnection,
    issue_id: Uuid,
    cause: &Cause<'_>,
    limit: u32,
    config: Option<Uuid>,
    started: &(dyn Fn(&StoredRule) -> bool + Sync),
) -> Result<Ran, sqlx::Error> {
    let mut ran = Ran::default();
    if crate::issues::lock(conn, issue_id).await?.is_none() {
        return Ok(ran);
    }
    let Some(mut issue) = crate::issues::find(conn, issue_id).await? else {
        return Ok(ran);
    };
    let Some(ground) = Ground::of(conn, &issue).await? else {
        return Ok(ran);
    };
    if config.is_some_and(|config| config != ground.config) {
        return Ok(ran);
    }
    let Some(version) = crate::configs::find(conn, ground.config)
        .await?
        .map(|c| c.published.id)
    else {
        return Ok(ran);
    };
    let mut held = Vec::new();
    for rule in automations::list(conn, ground.config, version).await? {
        if !rule.enabled || !started(&rule) || already_ran(conn, &ground, &rule, cause, issue_id).await? {
            continue;
        }
        match holds(conn, &ground, &rule.rule, &issue).await? {
            Ok(false) => {}
            Ok(true) => held.push((rule, None)),
            Err(failure) => held.push((rule, Some(failure))),
        }
    }
    for (rule, unreadable) in held {
        let run = |status, outcome| NewRun {
            config: ground.config,
            rule: &rule,
            run_of: cause.run_of,
            issue: issue_id,
            issue_key: &issue.key,
            depth: cause.depth,
            status,
            outcome,
        };
        if unreadable.is_some() {
            let outcome = Outcome {
                failure: unreadable,
                ..Outcome::default()
            };
            automations::log(conn, &run(Status::Failed, &outcome)).await?;
            ran.failed += 1;
            continue;
        }
        let nothing = Outcome::default();
        match verdict(cause.depth, runs_this_hour(conn).await?, limit) {
            Verdict::Run => {}
            Verdict::Looping => {
                automations::log(conn, &run(Status::Stopped, &nothing)).await?;
                tracing::warn!(rule = %rule.item_id, issue = %issue_id, depth = cause.depth, "automations stopped: likely a loop");
                ran.held_back += 1;
                continue;
            }
            Verdict::OverLimit => {
                // Said once an hour per rule, not for every change.
                if !limited_this_hour(conn, &ground, &rule).await? {
                    automations::log(conn, &run(Status::Limited, &nothing)).await?;
                    tracing::warn!(rule = %rule.item_id, limit, "automations over the hourly limit of the tenant");
                }
                ran.held_back += 1;
                continue;
            }
        }
        let outcome = attempt(
            conn,
            &ground,
            &rule.rule,
            issue.clone(),
            cause.starter,
            cause.depth,
            true,
        )
        .await?;
        let status = if outcome.failure.is_some() {
            ran.failed += 1;
            Status::Failed
        } else {
            ran.done += 1;
            Status::Done
        };
        automations::log(conn, &run(status, &outcome)).await?;
        match crate::issues::find(conn, issue_id).await? {
            Some(after) => issue = after,
            None => break,
        }
    }
    Ok(ran)
}

/// Whether `rule` already ran on the ticket for `cause`: the job may be
/// tried again.
async fn already_ran(
    conn: &mut PgConnection,
    ground: &Ground,
    rule: &StoredRule,
    cause: &Cause<'_>,
    issue: Uuid,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"
        SELECT EXISTS (SELECT 1 FROM automation_run
                       WHERE config_id = $1 AND item_id = $2 AND run_of = $3 AND issue_id = $4) AS "ran!"
        "#,
        ground.config,
        rule.item_id,
        cause.run_of,
        issue
    )
    .fetch_one(conn)
    .await
}

/// The runs of the tenant in the last hour.
async fn runs_this_hour(conn: &mut PgConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(
        r#"
        SELECT count(*) AS "runs!" FROM automation_run
        WHERE tenant_id = app_current_tenant() AND created_at > now() - interval '1 hour'
          AND status IN ('done', 'failed')
        "#
    )
    .fetch_one(conn)
    .await
}

async fn limited_this_hour(
    conn: &mut PgConnection,
    ground: &Ground,
    rule: &StoredRule,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"
        SELECT EXISTS (SELECT 1 FROM automation_run
                       WHERE config_id = $1 AND item_id = $2 AND status = 'limited'
                         AND created_at > now() - interval '1 hour') AS "limited!"
        "#,
        ground.config,
        rule.item_id
    )
    .fetch_one(conn)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_event_tells_what_happened_to_its_ticket() {
        let status = Uuid::from_u128(3);
        let field = Uuid::from_u128(4);
        let changes =
            json!([{"field": "priority"}, {"field": format!("fields.{field}")}, {"field": "typeId"}]);
        let fields = vec![TicketField::Priority, TicketField::Custom(4)];
        assert_eq!(
            happened_of("issue.updated", &json!({"changes": changes})),
            Some(Happened::Changed {
                fields: fields.clone(),
                status: None
            })
        );
        assert_eq!(
            happened_of(
                "issue.transitioned",
                &json!({"changes": changes, "toStatusId": status})
            ),
            Some(Happened::Changed {
                fields,
                status: Some(3)
            })
        );
        assert_eq!(happened_of("issue.created", &json!({})), Some(Happened::Created));
        assert_eq!(
            happened_of("comment.created", &json!({})),
            Some(Happened::Commented)
        );
        for kind in ["issue.linked", "comment.updated", NOTIFIED, "issue.moved"] {
            assert_eq!(happened_of(kind, &json!({})), None, "{kind}");
        }
    }

    #[test]
    fn a_text_is_a_paragraph_per_line() {
        let doc = paragraphs(" First\n\nSecond \n");
        assert_eq!(doc.0.len(), 3);
        assert_eq!(doc.0[1], Block::Paragraph(Vec::new()));
        assert!(doc.plain_text().contains("Second"));
        assert!(doc.validate().is_ok());
    }

    #[test]
    fn a_summary_filled_stays_within_its_length() {
        assert_eq!(shortened(" abc ", 2), "ab");
        assert_eq!(shortened("é", 2), "é");
    }
}
