//! Notifications (`notification`, `notification_settings`, L05-US07).
//!
//! Each outbox event queues a [`DISPATCH_JOB`] in its own transaction
//! (`crate::outbox::record`). The worker runs [`dispatch`] in the tenant's
//! transaction: the change becomes its events (`domain::notify`), the rules
//! of the project's published configuration name the recipients
//! (`domain::notifications::resolve`), those who do not see the ticket are
//! left out, the preferences of the others choose the channels; the
//! notifications are written, the emails queued, the event marked
//! processed. Running it twice does nothing more.
//!
//! A member reads the notifications of all their organizations through
//! `app_my_notifications` and the functions next to it, which answer for
//! the signed-in account only. The daily digest gathers them across
//! organizations too ([`due_digests`]).

use std::collections::{BTreeMap, BTreeSet};

use domain::account::TenantRole;
use domain::notifications::{Event, Rule, TicketPeople, resolve};
use domain::notify::{Change, Choice, Notice, Preferences, events_of, one_per_recipient};
use domain::permissions::Permission;
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnection;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::email::{EMAIL_JOB, EmailJob, EmailMessage, NotificationLine};
use crate::pagination::{Keyset, Page, page_from_rows};

/// Job turning an outbox event into notifications.
pub const DISPATCH_JOB: &str = "outbox.dispatch";
/// Months of partitions kept ready ahead of the current one.
pub const MONTHS_AHEAD: i32 = 3;
/// Longest comment excerpt a notification keeps.
const EXCERPT_CHARS: usize = 200;

/// Payload of [`DISPATCH_JOB`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DispatchJob {
    pub event_id: Uuid,
}

/// Creates the partitions of the current month and of the next
/// [`MONTHS_AHEAD`] if missing; the number created.
pub async fn ensure_partitions(conn: &mut PgConnection) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT app_ensure_notification_partitions($1) AS "created!""#,
        MONTHS_AHEAD
    )
    .fetch_one(conn)
    .await
}

// --- From an outbox event to notifications ---------------------------------

/// The ids an outbox payload lists under `name`.
fn ids_in(payload: &serde_json::Value, name: &str) -> BTreeSet<u128> {
    payload
        .get(name)
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str().and_then(|s| Uuid::parse_str(s).ok()))
        .map(|id| id.as_u128())
        .collect()
}

/// The new assignee an outbox payload's `changes` set, if any.
fn assigned_in(payload: &serde_json::Value) -> Option<u128> {
    payload
        .get("changes")?
        .as_array()?
        .iter()
        .find(|change| change.get("field").and_then(serde_json::Value::as_str) == Some("assigneeId"))?
        .get("new")?
        .as_str()
        .and_then(|id| Uuid::parse_str(id).ok())
        .map(|id| id.as_u128())
}

/// The change an outbox event of `kind` tells; none when it notifies
/// nobody. As of the event: the worker may dispatch it after later changes.
pub fn change_of(kind: &str, payload: &serde_json::Value) -> Option<Change> {
    let change = match kind {
        "issue.created" => Change {
            created: true,
            assigned_to: payload
                .get("assigneeId")
                .and_then(serde_json::Value::as_str)
                .and_then(|id| Uuid::parse_str(id).ok())
                .map(|id| id.as_u128()),
            ..Change::default()
        },
        "issue.updated" => Change {
            assigned_to: assigned_in(payload),
            ..Change::default()
        },
        "issue.transitioned" => Change {
            assigned_to: assigned_in(payload),
            status_changed: true,
            ..Change::default()
        },
        "comment.created" => Change {
            commented: true,
            mentioned: ids_in(payload, "mentions"),
            ..Change::default()
        },
        "comment.updated" => Change {
            mentioned: ids_in(payload, "addedMentions"),
            ..Change::default()
        },
        crate::conflicts::CONFLICTS_OPENED => Change {
            absence_conflict: true,
            ..Change::default()
        },
        crate::missed::OCCURRENCE_LATE => Change {
            occurrence_late: true,
            ..Change::default()
        },
        _ => return None,
    };
    Some(change)
}

/// The beginning of a comment, for a notification.
pub fn excerpt(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= EXCERPT_CHARS {
        text
    } else {
        format!(
            "{}…",
            text.chars().take(EXCERPT_CHARS).collect::<String>().trim_end()
        )
    }
}

/// A recipient, as the worker needs them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipient {
    pub account_id: Uuid,
    pub email: String,
    pub display_name: String,
    pub locale: String,
    pub preferences: Preferences,
}

/// The preferences stored as `{"mentioned": {"inApp": true, "email": true}}`.
pub fn preferences_of(stored: &serde_json::Value, daily_digest: bool) -> Preferences {
    let chosen = stored
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(notice, choice)| {
            let notice = Notice::parse(notice)?;
            let flag = |name: &str| choice.get(name).and_then(serde_json::Value::as_bool);
            let default = Preferences::default().choice(notice);
            Some((
                notice,
                Choice {
                    in_app: flag("inApp").unwrap_or(default.in_app),
                    email: flag("email").unwrap_or(default.email),
                },
            ))
        });
    Preferences::with(chosen.collect::<Vec<_>>(), daily_digest)
}

/// `preferences` as stored.
pub fn stored_preferences(preferences: &Preferences) -> serde_json::Value {
    preferences
        .choices()
        .into_iter()
        .map(|(notice, choice)| {
            (
                notice.as_str().to_owned(),
                serde_json::json!({"inApp": choice.in_app, "email": choice.email}),
            )
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// The active members of the current tenant among `accounts`, with their
/// preferences.
pub async fn recipients(conn: &mut PgConnection, accounts: &[Uuid]) -> Result<Vec<Recipient>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT account_id AS "account_id!", email AS "email!", display_name AS "display_name!",
               locale AS "locale!", preferences AS "preferences!", daily_digest AS "daily_digest!"
        FROM app_notification_recipients($1)
        "#,
        accounts
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Recipient {
            preferences: preferences_of(&r.preferences, r.daily_digest),
            account_id: r.account_id,
            email: r.email,
            display_name: r.display_name,
            locale: r.locale,
        })
        .collect())
}

/// Whether `account` sees the project `project`: a member of the internal
/// application, tenant admin or with a role with `view` reaching it. A member
/// made external keeps roles that no longer give anything.
async fn sees(conn: &mut PgConnection, account: Uuid, project: Uuid) -> Result<bool, sqlx::Error> {
    let Some(member) = crate::accounts::find(conn, account).await? else {
        return Ok(false);
    };
    if !member.account_type.reaches_internal_app() {
        return Ok(false);
    }
    if member.tenant_role == TenantRole::TenantAdmin {
        return Ok(true);
    }
    let roles = crate::grants::roles_reaching(conn, account, project).await?;
    Ok(crate::roles::permissions_of(conn, &roles)
        .await?
        .contains(Permission::View))
}

/// The accounts holding `role` on `project` (granted there or above),
/// directly or through a group.
async fn role_holders(
    conn: &mut PgConnection,
    project: Uuid,
    role: Uuid,
) -> Result<BTreeSet<u128>, sqlx::Error> {
    let mut holders = BTreeSet::new();
    for access in crate::grants::access(conn, project).await? {
        if access.role_id != role {
            continue;
        }
        match access.holder {
            crate::grants::Holder::Member { account_id, .. } => {
                holders.insert(account_id.as_u128());
            }
            crate::grants::Holder::Group { id, .. } => {
                holders.extend(group_members(conn, id).await?);
            }
            // Never notified (L15-US04).
            crate::grants::Holder::ServiceAccount { .. } => {}
        }
    }
    Ok(holders)
}

async fn group_members(conn: &mut PgConnection, group: Uuid) -> Result<BTreeSet<u128>, sqlx::Error> {
    Ok(crate::groups::members(conn, group)
        .await?
        .into_iter()
        .map(|m| m.account_id.as_u128())
        .collect())
}

/// An outbox event to dispatch.
struct Pending {
    kind: String,
    aggregate_id: Uuid,
    payload: serde_json::Value,
    actor_id: Option<Uuid>,
}

/// What came of dispatching an event.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dispatched {
    /// Notifications written.
    pub notified: usize,
    /// Emails queued.
    pub emailed: usize,
    /// The members who see a new notification in the application.
    pub in_app: Vec<Uuid>,
    /// The real-time signals queued (`crate::events`).
    pub signals: usize,
}

/// Job appending real-time signals to the tenant's event log, once the
/// dispatch committed (`crate::events`).
pub const PUBLISH_JOB: &str = "events.publish";

/// Payload of [`PUBLISH_JOB`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishJob {
    pub signals: Vec<crate::events::Signal>,
}

/// The tickets an outbox event concerns: its aggregate, and the other end
/// of a link (added, its lag changed, removed: both Gantts see it).
fn issues_of(kind: &str, aggregate: Uuid, payload: &serde_json::Value) -> Vec<Uuid> {
    let mut issues = vec![aggregate];
    if kind == "issue.linked" || kind == "issue.link_changed" || kind == "issue.unlinked" {
        for side in ["sourceId", "targetId"] {
            if let Some(id) = payload
                .get(side)
                .and_then(serde_json::Value::as_str)
                .and_then(|id| Uuid::parse_str(id).ok())
                && !issues.contains(&id)
            {
                issues.push(id);
            }
        }
    }
    issues
}

/// The outbox event of a ticket deleted (an occurrence removed by a series
/// edit): it is gone when the event is dispatched.
const ISSUE_DELETED: &str = "issue.deleted";

/// The key and project an `issue.deleted` event recorded.
fn deleted_of(payload: &serde_json::Value) -> Option<(String, Uuid)> {
    let key = payload.get("key")?.as_str()?.to_owned();
    let project = Uuid::parse_str(payload.get("projectId")?.as_str()?).ok()?;
    Some((key, project))
}

/// Builds the address of a page of the application: from the tenant's slug
/// and the page's path (`issues/PLAT-1`, `exports/<id>`), if the public
/// address is known.
pub type LinkOf<'a> = &'a (dyn Fn(&str, &str) -> Option<String> + Sync);

/// Dispatches the outbox event `event_id` of the current tenant: writes
/// its notifications and queues their emails, then marks it processed.
/// Nothing when it was already.
pub async fn dispatch(
    conn: &mut PgConnection,
    event_id: Uuid,
    link_of: LinkOf<'_>,
) -> Result<Dispatched, sqlx::Error> {
    let pending = sqlx::query_as!(
        Pending,
        r#"
        SELECT kind, aggregate_id, payload, actor_id FROM outbox_event
        WHERE id = $1 AND processed_at IS NULL
        FOR UPDATE
        "#,
        event_id
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(pending) = pending else {
        return Ok(Dispatched::default());
    };
    let mut dispatched = if pending.kind == EXPORT_READY {
        notify_export(conn, event_id, &pending, link_of).await?
    } else if pending.kind == crate::bulk_actions::DONE {
        notify_bulk(conn, event_id, &pending, link_of).await?
    } else if pending.kind == crate::automation_runs::NOTIFIED {
        notify_by_rule(conn, event_id, &pending, link_of).await?
    } else {
        notify(conn, event_id, &pending, link_of).await?
    };
    // The requester of a request sent through a portal (L13-US06).
    dispatched.emailed += crate::portal_emails::notify(
        conn,
        &pending.kind,
        pending.aggregate_id,
        &pending.payload,
        pending.actor_id,
        link_of,
    )
    .await?;
    // The automation rules it starts (P02-US03).
    crate::automation_runs::queue(
        conn,
        event_id,
        &pending.kind,
        pending.aggregate_id,
        &pending.payload,
    )
    .await?;
    // Real time: the tickets changed, and who has new notifications.
    let mut signals = Vec::new();
    if pending.kind.starts_with("issue.")
        || pending.kind.starts_with("comment.")
        || pending.kind.starts_with("attachment.")
        || pending.kind == crate::conflicts::CONFLICTS_OPENED
        || pending.kind == crate::missed::OCCURRENCE_LATE
    {
        for id in issues_of(&pending.kind, pending.aggregate_id, &pending.payload) {
            let found = match crate::issues::find(conn, id).await? {
                Some(issue) => Some((issue.key, issue.project_id)),
                // A ticket deleted: its key and project as the event recorded them.
                None if pending.kind == ISSUE_DELETED && id == pending.aggregate_id => {
                    deleted_of(&pending.payload)
                }
                None => None,
            };
            if let Some((key, project_id)) = found {
                signals.push(crate::events::Signal {
                    topic: crate::events::Topic::Issue,
                    kind: Some(pending.kind.clone()),
                    issue_id: Some(id),
                    issue_key: Some(key),
                    project_id: Some(project_id),
                    actor_id: pending.actor_id,
                    recipients: Vec::new(),
                    dashboard_id: None,
                    bulk_id: None,
                    from: None,
                    until: None,
                });
            }
        }
    }
    if !dispatched.in_app.is_empty() {
        signals.push(crate::events::Signal {
            topic: crate::events::Topic::Notifications,
            kind: None,
            issue_id: None,
            issue_key: None,
            project_id: None,
            actor_id: None,
            recipients: dispatched.in_app.clone(),
            dashboard_id: None,
            bulk_id: None,
            from: None,
            until: None,
        });
    }
    if !signals.is_empty() {
        dispatched.signals = signals.len();
        let payload =
            serde_json::to_value(PublishJob { signals }).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        crate::jobs::enqueue(conn, PUBLISH_JOB, &payload).await?;
    }
    sqlx::query!(
        "UPDATE outbox_event SET processed_at = now() WHERE id = $1",
        event_id
    )
    .execute(&mut *conn)
    .await?;
    Ok(dispatched)
}

async fn notify(
    conn: &mut PgConnection,
    event_id: Uuid,
    pending: &Pending,
    link_of: LinkOf<'_>,
) -> Result<Dispatched, sqlx::Error> {
    if pending.aggregate_type_is_not_issue() {
        return Ok(Dispatched::default());
    }
    let Some(issue) = crate::issues::find(conn, pending.aggregate_id).await? else {
        return Ok(Dispatched::default());
    };
    let Some(change) = change_of(&pending.kind, &pending.payload) else {
        return Ok(Dispatched::default());
    };
    let events = events_of(&change);
    if events.is_empty() {
        return Ok(Dispatched::default());
    }
    let Some(config) = crate::configs::of_project(conn, issue.project_id).await? else {
        return Ok(Dispatched::default());
    };
    let Some(version) = crate::configs::find(conn, config).await?.map(|c| c.published.id) else {
        return Ok(Dispatched::default());
    };
    let rules = crate::notification_rules::list(conn, version).await?;

    // Who each event notifies, by the configuration's rules.
    let people = people_of(conn, &issue, change.mentioned.clone()).await?;
    let named: Vec<&Rule> = rules
        .iter()
        .filter(|r| events.contains(&r.event))
        .map(|r| &r.rule)
        .collect();
    let (holders, members) = holders_of(conn, issue.project_id, &named).await?;
    let author = pending.actor_id.map_or(0, |id| id.as_u128());
    let by_event: Vec<(Event, BTreeSet<u128>)> = events
        .iter()
        .filter_map(|event| {
            let rule = &rules.iter().find(|r| r.event == *event)?.rule;
            let mut people = people.clone();
            if *event != Event::Mentioned && *event != Event::Commented {
                people.mentioned.clear();
            }
            // As of the event: the assignee it set; at creation, nobody
            // watched yet but its reporter and assignee.
            if matches!(event, Event::Created | Event::Assigned) {
                people.assignee = change.assigned_to;
            }
            if *event == Event::Created {
                people.watchers.clear();
            }
            let recipients = resolve(
                rule,
                &people,
                author,
                &|role| holders.get(&role).cloned().unwrap_or_default(),
                &|group| members.get(&group).cloned().unwrap_or_default(),
            );
            Some((*event, recipients))
        })
        .collect();
    let chosen: BTreeMap<u128, Notice> = one_per_recipient(&by_event)
        .into_iter()
        .map(|(recipient, event)| (recipient, Notice::Ticket(event)))
        .collect();
    let status = if change.status_changed {
        crate::workflows::load(conn, version)
            .await?
            .statuses
            .into_iter()
            .find(|s| s.item_id == issue.status_id)
            .map(|s| s.label_translations)
            .unwrap_or_default()
    } else {
        BTreeMap::new()
    };
    deliver(conn, event_id, pending, &issue, &chosen, status, link_of).await
}

/// The people of the ticket `issue`, `mentioned` apart.
async fn people_of(
    conn: &mut PgConnection,
    issue: &crate::issues::Issue,
    mentioned: BTreeSet<u128>,
) -> Result<TicketPeople, sqlx::Error> {
    Ok(TicketPeople {
        reporter: issue.reporter_id.map(|id| id.as_u128()),
        assignee: issue.assignee_id.map(|id| id.as_u128()),
        watchers: crate::watchers::of_issue(conn, issue.id)
            .await?
            .into_iter()
            .map(|id| id.as_u128())
            .collect(),
        mentioned,
    })
}

type Holders = BTreeMap<u128, BTreeSet<u128>>;

/// The holders on `project` of the roles `rules` name, and the members of
/// their groups.
async fn holders_of(
    conn: &mut PgConnection,
    project: Uuid,
    rules: &[&Rule],
) -> Result<(Holders, Holders), sqlx::Error> {
    let mut holders = Holders::new();
    let mut members = Holders::new();
    for rule in rules {
        for role in &rule.roles {
            if !holders.contains_key(role) {
                let found = role_holders(conn, project, Uuid::from_u128(*role)).await?;
                holders.insert(*role, found);
            }
        }
        for group in &rule.groups {
            if !members.contains_key(group) {
                let found = group_members(conn, Uuid::from_u128(*group)).await?;
                members.insert(*group, found);
            }
        }
    }
    Ok((holders, members))
}

/// Notifies those an automation rule names (P02-US03), of what it says.
async fn notify_by_rule(
    conn: &mut PgConnection,
    event_id: Uuid,
    pending: &Pending,
    link_of: LinkOf<'_>,
) -> Result<Dispatched, sqlx::Error> {
    let Some(issue) = crate::issues::find(conn, pending.aggregate_id).await? else {
        return Ok(Dispatched::default());
    };
    let rule = pending
        .payload
        .get("recipients")
        .cloned()
        .and_then(|doc| serde_json::from_value::<crate::automations::RecipientsDoc>(doc).ok())
        .unwrap_or_default()
        .read();
    let people = people_of(conn, &issue, BTreeSet::new()).await?;
    let (holders, members) = holders_of(conn, issue.project_id, &[&rule]).await?;
    let chosen = resolve(
        &rule,
        &people,
        pending.actor_id.map_or(0, |id| id.as_u128()),
        &|role| holders.get(&role).cloned().unwrap_or_default(),
        &|group| members.get(&group).cloned().unwrap_or_default(),
    )
    .into_iter()
    .map(|recipient| (recipient, Notice::Automation))
    .collect();
    deliver(conn, event_id, pending, &issue, &chosen, BTreeMap::new(), link_of).await
}

/// Writes the notifications `chosen` of the event `pending` about `issue`,
/// for those who see it, and queues their emails.
async fn deliver(
    conn: &mut PgConnection,
    event_id: Uuid,
    pending: &Pending,
    issue: &crate::issues::Issue,
    chosen: &BTreeMap<u128, Notice>,
    status: BTreeMap<String, String>,
    link_of: LinkOf<'_>,
) -> Result<Dispatched, sqlx::Error> {
    if chosen.is_empty() {
        return Ok(Dispatched::default());
    }

    // Those who see the ticket, as their preferences say.
    let accounts: Vec<Uuid> = chosen.keys().map(|id| Uuid::from_u128(*id)).collect();
    let mut recipients = Vec::new();
    for recipient in self::recipients(conn, &accounts).await? {
        if sees(conn, recipient.account_id, issue.project_id).await? {
            recipients.push(recipient);
        }
    }
    let tenant = sqlx::query!("SELECT slug, name FROM tenant WHERE id = app_current_tenant()")
        .fetch_one(&mut *conn)
        .await?;
    let actor_name = match pending.actor_id {
        Some(actor) => crate::audit::names(conn, &[actor]).await?.remove(&actor),
        None => None,
    }
    .unwrap_or_default();
    let excerpt = pending
        .payload
        .get("text")
        .and_then(serde_json::Value::as_str)
        .map(excerpt)
        .filter(|text| !text.is_empty());
    let link = link_of(&tenant.slug, &format!("issues/{}", issue.key));
    // The hours to reschedule (`absence_conflict`).
    let conflict = pending
        .payload
        .get("conflict")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    let conflict_line: Option<crate::email::ConflictLine> = serde_json::from_value(conflict.clone()).ok();

    let mut dispatched = Dispatched::default();
    for recipient in recipients {
        let Some(event) = chosen.get(&recipient.account_id.as_u128()).copied() else {
            continue;
        };
        let preferences = &recipient.preferences;
        if !preferences.records(event) {
            continue;
        }
        let details = serde_json::json!({
            "key": issue.key,
            "summary": issue.summary,
            "status": status,
            "excerpt": excerpt,
            "conflict": conflict,
        });
        let emails_now = preferences.emails_now(event);
        sqlx::query!(
            r#"
            INSERT INTO notification (id, tenant_id, account_id, event, issue_id, actor_id, details, outbox_event_id,
                                      in_app, email_wanted, emailed_at)
            VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, $7, $8, $9,
                    CASE WHEN $10 THEN now() END)
            "#,
            crate::id::new_id(),
            recipient.account_id,
            event.as_str(),
            issue.id,
            pending.actor_id,
            details,
            event_id,
            preferences.wants(event, domain::notify::Channel::InApp),
            preferences.wants(event, domain::notify::Channel::Email),
            emails_now
        )
        .execute(&mut *conn)
        .await?;
        dispatched.notified += 1;
        if preferences.wants(event, domain::notify::Channel::InApp) {
            dispatched.in_app.push(recipient.account_id);
        }
        if emails_now {
            let job = EmailJob {
                to: recipient.email.clone(),
                locale: recipient.locale.clone(),
                message: EmailMessage::Notification {
                    tenant_name: tenant.name.clone(),
                    line: NotificationLine {
                        event: event.as_str().to_owned(),
                        actor: actor_name.clone(),
                        key: issue.key.clone(),
                        summary: issue.summary.clone(),
                        status: status.clone(),
                        excerpt: excerpt.clone(),
                        conflict: conflict_line.clone(),
                    },
                    link: link.clone(),
                },
            };
            let payload = serde_json::to_value(&job).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
            crate::jobs::enqueue(conn, EMAIL_JOB, &payload).await?;
            dispatched.emailed += 1;
        }
    }
    Ok(dispatched)
}

/// The outbox event of an export ready: `{accountId, fileName, rows}`.
pub const EXPORT_READY: &str = "export.ready";

/// Notifies the member whose export `pending` is ready, as their
/// preferences say; an active member of the tenant only.
async fn notify_export(
    conn: &mut PgConnection,
    event_id: Uuid,
    pending: &Pending,
    link_of: LinkOf<'_>,
) -> Result<Dispatched, sqlx::Error> {
    let text = |name: &str| pending.payload.get(name).and_then(serde_json::Value::as_str);
    let Some(account) = text("accountId").and_then(|id| Uuid::parse_str(id).ok()) else {
        return Ok(Dispatched::default());
    };
    let file_name = text("fileName").unwrap_or_default().to_owned();
    let rows = pending
        .payload
        .get("rows")
        .and_then(serde_json::Value::as_i64)
        .unwrap_or_default();
    let Some(recipient) = recipients(conn, &[account]).await?.pop() else {
        return Ok(Dispatched::default());
    };
    let notice = Notice::ExportReady;
    let preferences = &recipient.preferences;
    if !preferences.records(notice) {
        return Ok(Dispatched::default());
    }
    let in_app = preferences.wants(notice, domain::notify::Channel::InApp);
    let emails_now = preferences.emails_now(notice);
    let details = serde_json::json!({
        "exportId": pending.aggregate_id,
        "fileName": file_name,
        "rows": rows,
    });
    sqlx::query!(
        r#"
        INSERT INTO notification (id, tenant_id, account_id, event, issue_id, actor_id, details, outbox_event_id,
                                  in_app, email_wanted, emailed_at)
        VALUES ($1, app_current_tenant(), $2, $3, NULL, NULL, $4, $5, $6, $7, CASE WHEN $8 THEN now() END)
        "#,
        crate::id::new_id(),
        account,
        notice.as_str(),
        details,
        event_id,
        in_app,
        preferences.wants(notice, domain::notify::Channel::Email),
        emails_now
    )
    .execute(&mut *conn)
    .await?;
    let mut dispatched = Dispatched {
        notified: 1,
        ..Dispatched::default()
    };
    if in_app {
        dispatched.in_app.push(account);
    }
    if emails_now {
        let tenant = sqlx::query!("SELECT slug, name FROM tenant WHERE id = app_current_tenant()")
            .fetch_one(&mut *conn)
            .await?;
        let job = EmailJob {
            to: recipient.email.clone(),
            locale: recipient.locale.clone(),
            message: EmailMessage::ExportReady {
                tenant_name: tenant.name,
                file_name,
                rows,
                link: link_of(&tenant.slug, &format!("exports/{}", pending.aggregate_id)),
                valid_hours: domain::export::FILE_LIFETIME_HOURS,
            },
        };
        let payload = serde_json::to_value(&job).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        crate::jobs::enqueue(conn, EMAIL_JOB, &payload).await?;
        dispatched.emailed = 1;
    }
    Ok(dispatched)
}

/// Notifies the member whose background bulk action `pending` is done, as
/// their preferences say; an active member of the tenant only.
async fn notify_bulk(
    conn: &mut PgConnection,
    event_id: Uuid,
    pending: &Pending,
    link_of: LinkOf<'_>,
) -> Result<Dispatched, sqlx::Error> {
    let payload = &pending.payload;
    let Some(account) = payload
        .get("accountId")
        .and_then(serde_json::Value::as_str)
        .and_then(|id| Uuid::parse_str(id).ok())
    else {
        return Ok(Dispatched::default());
    };
    let count = |name: &str| {
        payload
            .get(name)
            .and_then(serde_json::Value::as_i64)
            .unwrap_or_default()
    };
    let kind = payload
        .get("kind")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let Some(recipient) = recipients(conn, &[account]).await?.pop() else {
        return Ok(Dispatched::default());
    };
    let notice = Notice::BulkDone;
    let preferences = &recipient.preferences;
    if !preferences.records(notice) {
        return Ok(Dispatched::default());
    }
    let in_app = preferences.wants(notice, domain::notify::Channel::InApp);
    let emails_now = preferences.emails_now(notice);
    let details = serde_json::json!({
        "bulkId": pending.aggregate_id,
        "kind": kind,
        "total": count("total"),
        "changed": count("changed"),
        "unchanged": count("unchanged"),
        "refused": count("refused"),
    });
    sqlx::query!(
        r#"
        INSERT INTO notification (id, tenant_id, account_id, event, issue_id, actor_id, details, outbox_event_id,
                                  in_app, email_wanted, emailed_at)
        VALUES ($1, app_current_tenant(), $2, $3, NULL, NULL, $4, $5, $6, $7, CASE WHEN $8 THEN now() END)
        "#,
        crate::id::new_id(),
        account,
        notice.as_str(),
        details,
        event_id,
        in_app,
        preferences.wants(notice, domain::notify::Channel::Email),
        emails_now
    )
    .execute(&mut *conn)
    .await?;
    let mut dispatched = Dispatched {
        notified: 1,
        ..Dispatched::default()
    };
    if in_app {
        dispatched.in_app.push(account);
    }
    if emails_now {
        let tenant = sqlx::query!("SELECT slug, name FROM tenant WHERE id = app_current_tenant()")
            .fetch_one(&mut *conn)
            .await?;
        let job = EmailJob {
            to: recipient.email.clone(),
            locale: recipient.locale.clone(),
            message: EmailMessage::BulkDone {
                tenant_name: tenant.name,
                kind,
                total: count("total"),
                changed: count("changed"),
                refused: count("refused"),
                link: link_of(&tenant.slug, &format!("bulk-actions/{}", pending.aggregate_id)),
            },
        };
        let payload = serde_json::to_value(&job).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        crate::jobs::enqueue(conn, EMAIL_JOB, &payload).await?;
        dispatched.emailed = 1;
    }
    Ok(dispatched)
}

impl Pending {
    fn aggregate_type_is_not_issue(&self) -> bool {
        !(self.kind.starts_with("issue.")
            || self.kind.starts_with("comment.")
            || self.kind == crate::conflicts::CONFLICTS_OPENED
            || self.kind == crate::missed::OCCURRENCE_LATE)
    }
}

// --- What a member reads -----------------------------------------------------

/// A notification as its recipient reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub tenant_slug: String,
    pub tenant_name: String,
    pub event: Notice,
    /// None for a notice without a ticket (an export ready).
    pub issue_id: Option<Uuid>,
    pub actor_id: Option<Uuid>,
    pub actor_name: Option<String>,
    pub details: serde_json::Value,
    pub read_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

/// The signed-in account's notifications, of every organization or of
/// `tenant`, newest first, `limit` after `before`.
pub async fn mine(
    conn: &mut PgConnection,
    tenant: Option<Uuid>,
    unread_only: bool,
    before: Option<Keyset>,
    limit: usize,
) -> Result<Page<Notification>, sqlx::Error> {
    let fetch = i32::try_from(limit.saturating_add(1)).unwrap_or(i32::MAX);
    let rows = sqlx::query!(
        r#"
        SELECT id AS "id!", tenant_id AS "tenant_id!", tenant_slug AS "tenant_slug!", tenant_name AS "tenant_name!",
               event AS "event!", issue_id, actor_id, actor_name, details AS "details!", read_at,
               created_at AS "created_at!"
        FROM app_my_notifications($1, $2, $3, $4, $5)
        "#,
        tenant,
        unread_only,
        before.map(|k| k.created_at),
        before.map(|k| k.id),
        fetch
    )
    .fetch_all(conn)
    .await?;
    let items: Vec<Notification> = rows
        .into_iter()
        .filter_map(|r| {
            Some(Notification {
                event: Notice::parse(&r.event)?,
                id: r.id,
                tenant_id: r.tenant_id,
                tenant_slug: r.tenant_slug,
                tenant_name: r.tenant_name,
                issue_id: r.issue_id,
                actor_id: r.actor_id,
                actor_name: r.actor_name,
                details: r.details,
                read_at: r.read_at,
                created_at: r.created_at,
            })
        })
        .collect();
    Ok(page_from_rows(items, limit, |n| Keyset {
        created_at: n.created_at,
        id: n.id,
    }))
}

/// The signed-in account's unread notifications, per organization.
pub async fn unread(conn: &mut PgConnection) -> Result<BTreeMap<Uuid, i64>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"SELECT tenant_id AS "tenant_id!", unread AS "unread!" FROM app_my_unread_notifications()"#
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.tenant_id, r.unread)).collect())
}

/// Marks read the signed-in account's notifications `ids` (none: all, of
/// `tenant` if given); how many.
pub async fn mark_read(
    conn: &mut PgConnection,
    ids: Option<&[Uuid]>,
    tenant: Option<Uuid>,
) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT app_mark_my_notifications_read($1, $2) AS "marked!""#,
        ids,
        tenant
    )
    .fetch_one(conn)
    .await
}

/// The signed-in account's preferences.
pub async fn my_preferences(conn: &mut PgConnection, account: Uuid) -> Result<Preferences, sqlx::Error> {
    let row = sqlx::query!(
        "SELECT preferences, daily_digest FROM notification_settings WHERE account_id = $1",
        account
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map_or_else(Preferences::default, |r| {
        preferences_of(&r.preferences, r.daily_digest)
    }))
}

/// Replaces the signed-in account's preferences.
pub async fn set_my_preferences(
    conn: &mut PgConnection,
    account: Uuid,
    preferences: &Preferences,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        INSERT INTO notification_settings (account_id, preferences, daily_digest)
        VALUES ($1, $2, $3)
        ON CONFLICT (account_id) DO UPDATE SET preferences = EXCLUDED.preferences, daily_digest = EXCLUDED.daily_digest
        "#,
        account,
        stored_preferences(preferences),
        preferences.daily_digest
    )
    .execute(conn)
    .await?;
    Ok(())
}

// --- The daily digest ----------------------------------------------------------

/// A member whose digest may be due.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestCandidate {
    pub account_id: Uuid,
    pub email: String,
    pub display_name: String,
    pub locale: String,
    pub local_date: Date,
    /// 1 Monday … 7 Sunday.
    pub local_weekday: u8,
    pub local_hour: u8,
    pub sent_today: bool,
}

/// The members with a digest asked for and notifications waiting for it;
/// `domain::notify::digest_due` tells whose is due.
pub async fn digest_candidates(conn: &mut PgConnection) -> Result<Vec<DigestCandidate>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT account_id AS "account_id!", email AS "email!", display_name AS "display_name!", locale AS "locale!",
               local_date AS "local_date!", local_weekday AS "local_weekday!", local_hour AS "local_hour!",
               sent_today AS "sent_today!"
        FROM app_digest_candidates()
        "#
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| DigestCandidate {
            account_id: r.account_id,
            email: r.email,
            display_name: r.display_name,
            locale: r.locale,
            local_date: r.local_date,
            local_weekday: u8::try_from(r.local_weekday).unwrap_or(0),
            local_hour: u8::try_from(r.local_hour).unwrap_or(0),
            sent_today: r.sent_today,
        })
        .collect())
}

/// A notification waiting for a digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub id: Uuid,
    pub tenant_slug: String,
    pub tenant_name: String,
    pub event: String,
    pub actor_name: Option<String>,
    pub details: serde_json::Value,
}

/// The notifications the digest of `account` gathers, oldest first.
pub async fn waiting_for_digest(conn: &mut PgConnection, account: Uuid) -> Result<Vec<Waiting>, sqlx::Error> {
    sqlx::query_as!(
        Waiting,
        r#"
        SELECT id AS "id!", tenant_slug AS "tenant_slug!", tenant_name AS "tenant_name!", event AS "event!",
               actor_name, details AS "details!"
        FROM app_digest_notifications($1)
        "#,
        account
    )
    .fetch_all(conn)
    .await
}

/// The digest of `account` for its `local_date` went with `ids`.
pub async fn digest_sent(
    conn: &mut PgConnection,
    account: Uuid,
    local_date: Date,
    ids: &[Uuid],
) -> Result<(), sqlx::Error> {
    sqlx::query!("SELECT app_digest_sent($1, $2, $3)", account, local_date, ids)
        .execute(conn)
        .await?;
    Ok(())
}

/// What a waiting notification tells, for the digest.
pub fn line_of(waiting: &Waiting) -> NotificationLine {
    let text = |name: &str| {
        waiting
            .details
            .get(name)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    NotificationLine {
        event: waiting.event.clone(),
        actor: waiting.actor_name.clone().unwrap_or_default(),
        key: text("key"),
        summary: text("summary"),
        status: serde_json::from_value(waiting.details.get("status").cloned().unwrap_or_default())
            .unwrap_or_default(),
        excerpt: waiting
            .details
            .get("excerpt")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        conflict: waiting
            .details
            .get("conflict")
            .and_then(|c| serde_json::from_value(c.clone()).ok()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const LUCAS: &str = "018f0000-0000-7000-8000-000000000001";

    #[test]
    fn outbox_events_become_changes() {
        let lucas = Uuid::parse_str(LUCAS).unwrap();
        assert_eq!(
            change_of("issue.created", &json!({"assigneeId": LUCAS})),
            Some(Change {
                created: true,
                assigned_to: Some(lucas.as_u128()),
                ..Change::default()
            })
        );
        let changes = json!({"changes": [{"field": "summary", "old": "a", "new": "b"}, {"field": "assigneeId", "old": null, "new": LUCAS}]});
        assert_eq!(
            change_of("issue.updated", &changes).unwrap().assigned_to,
            Some(lucas.as_u128())
        );
        let cleared = json!({"changes": [{"field": "assigneeId", "old": LUCAS, "new": null}]});
        assert_eq!(change_of("issue.updated", &cleared).unwrap().assigned_to, None);
        assert!(
            change_of("issue.transitioned", &json!({"changes": []}))
                .unwrap()
                .status_changed
        );
        let comment = change_of("comment.created", &json!({"mentions": [LUCAS]})).unwrap();
        assert!(comment.commented && comment.mentioned.contains(&lucas.as_u128()));
        let edited = change_of(
            "comment.updated",
            &json!({"mentions": [LUCAS], "addedMentions": []}),
        )
        .unwrap();
        assert!(edited.mentioned.is_empty(), "only those newly mentioned");
        assert_eq!(change_of("issue.linked", &json!({})), None);
    }

    #[test]
    fn a_link_added_changed_or_removed_concerns_both_ends() {
        let source = Uuid::now_v7();
        let target = Uuid::now_v7();
        let link = json!({"sourceId": source.to_string(), "targetId": target.to_string()});
        for kind in ["issue.linked", "issue.link_changed", "issue.unlinked"] {
            assert_eq!(issues_of(kind, source, &link), vec![source, target], "{kind}");
        }
        assert_eq!(issues_of("issue.updated", source, &link), vec![source]);
    }

    #[test]
    fn a_ticket_deleted_is_named_by_its_event() {
        let project = Uuid::now_v7();
        assert_eq!(
            deleted_of(
                &json!({"key": "PLAT-7", "projectId": project.to_string(), "reason": "series_edited"})
            ),
            Some(("PLAT-7".to_owned(), project))
        );
        assert_eq!(deleted_of(&json!({"key": "PLAT-7"})), None);
        assert_eq!(deleted_of(&json!({"key": "PLAT-7", "projectId": "nope"})), None);
    }

    #[test]
    fn preferences_round_trip_and_unknown_events_are_ignored() {
        let mine = Preferences::with(
            [(
                Event::Commented,
                Choice {
                    in_app: false,
                    email: true,
                },
            )],
            true,
        );
        let stored = stored_preferences(&mine);
        assert_eq!(stored["commented"], json!({"inApp": false, "email": true}));
        assert_eq!(preferences_of(&stored, true), mine);
        let odd = preferences_of(
            &json!({"teleported": {"inApp": false}, "mentioned": {"email": false}}),
            false,
        );
        assert!(!odd.wants(Event::Mentioned, domain::notify::Channel::Email));
        assert!(
            odd.wants(Event::Mentioned, domain::notify::Channel::InApp),
            "the default where not said"
        );
    }

    #[test]
    fn excerpts_are_short_and_on_one_line() {
        assert_eq!(excerpt("  Ready\n\nto ship "), "Ready to ship");
        let long = "word ".repeat(100);
        let cut = excerpt(&long);
        assert!(cut.ends_with('…') && cut.chars().count() <= EXCERPT_CHARS + 1);
    }
}
