//! Time logged on tickets (specification §10, L10-US01).
//!
//! A member with `log_time` on a ticket's project (tenant admins always)
//! logs the time they spent on it, for themselves: a local work date (at
//! most their today), a duration (`1h30`, `1.5`, `90m`… or minutes), a
//! comment and a billable flag. The entries of a person on one date add up
//! to at most 24 h (`domain::time_tracking`). Whoever sees the ticket reads
//! its entries and their total.
//!
//! Logging may re-estimate the ticket's remaining work in the same
//! transaction (L10-US02, `api::remaining_work`): to the value given, or
//! else lowered by the time logged when the ticket holds some.
//!
//! Its author changes and deletes an entry while they may log time there;
//! those who administer the project change and delete anyone's. Logging
//! records `time_logged` in the ticket's history (the Activity tab); every
//! change writes its event to the outbox (`time.entry_created`, `.updated`,
//! `.deleted`) and an audit log line, with where it came from.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use domain::audit::Action;
use domain::permissions::Permission;
use domain::time_tracking::{self as rules, Acting};
use domain::validation::FieldError;
use infra::issues::Issue;
use infra::nodes::Node;
use infra::time_entries::{self as repo, TimeEntry, Written};
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{Date, OffsetDateTime};
use utoipa::{IntoParams, ToSchema};

use crate::etag::{etag, require_if_match};
use crate::extract::{ApiJson, ApiPath, ApiQuery};
use crate::idempotency::{self, Start};
use crate::issue_changes::locked as locked_issue;
use crate::issue_history::OriginView;
use crate::issues::{PersonView, TAG, person, visible_issue};
use crate::nodes::{Sight, ensure_changeable, is_tenant_admin, visible_node};
use crate::pagination::{PageParams, encode_cursor};
use crate::permissions;
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::remaining_work;
use crate::tenant::{AppState, TenantTx};

/// The longest period `GET /me/time-entries` lists, in days.
const MAX_PERIOD_DAYS: i64 = 366;

/// The ticket of an entry.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TimeEntryIssue)]
pub struct IssueRefView {
    id: Uuid,
    #[schema(example = "PLAT-142")]
    key: String,
    summary: String,
}

/// Time a member spent on a ticket.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TimeEntry)]
pub struct TimeEntryView {
    id: Uuid,
    issue: IssueRefView,
    /// Who logged it, for themselves; `null`: no longer a member. Erased
    /// members show as "Deleted user #N".
    #[schema(required = true)]
    author: Option<PersonView>,
    /// Who logged it at the source of an import, without an account here: their name.
    /// Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(required = false, nullable = false, example = "Camille Martin")]
    external_author: Option<String>,
    /// The day the time was spent: a local date.
    #[schema(value_type = String, format = Date, example = "2026-11-06")]
    work_date: Date,
    #[schema(example = 90)]
    minutes: i32,
    #[schema(required = true, example = "OIDC client set up in staging")]
    comment: Option<String>,
    billable: bool,
    /// Where it was logged from.
    origin: OriginView,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    updated_at: OffsetDateTime,
    version: i64,
    /// The member reading may change and delete it.
    can_change: bool,
}

/// A page of the entries of a ticket, with its totals.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = IssueTimeEntryPage)]
pub struct IssuePage {
    /// Newest work date first.
    items: Vec<TimeEntryView>,
    /// Cursor of the next page, `null` on the last page.
    #[schema(required = true)]
    next_cursor: Option<String>,
    /// The time spent on the ticket: all its entries, in minutes.
    total_minutes: i64,
    /// The billable part of it.
    billable_minutes: i64,
    /// The member reading may log time on the ticket.
    can_log: bool,
    /// The ticket's remaining work in minutes (its field `remaining`);
    /// `null`: not estimated.
    #[schema(required = true)]
    remaining_minutes: Option<i64>,
    /// The member reading may re-estimate it (`log_time` or `edit`).
    can_estimate: bool,
}

/// A page of the signed-in member's entries over a period.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TimeEntryPage)]
pub struct MinePage {
    /// Oldest work date first.
    items: Vec<TimeEntryView>,
    /// Cursor of the next page, `null` on the last page.
    #[schema(required = true)]
    next_cursor: Option<String>,
    /// The time of each day of the period with time logged, oldest first,
    /// whatever the page.
    days: Vec<DayTotal>,
    /// The time of each ISO week (Monday to Sunday) with time logged, oldest
    /// first; a week only partly in the period counts its days in it.
    weeks: Vec<WeekTotal>,
    /// The time logged over the period, in minutes.
    total_minutes: i64,
    /// The billable part of it.
    billable_minutes: i64,
}

/// The time logged on a day.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TimeDayTotal)]
pub struct DayTotal {
    #[schema(value_type = String, format = Date)]
    date: Date,
    minutes: i64,
    billable_minutes: i64,
}

/// The time logged over an ISO week.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TimeWeekTotal)]
pub struct WeekTotal {
    /// Its Monday.
    #[schema(value_type = String, format = Date)]
    start: Date,
    minutes: i64,
    billable_minutes: i64,
}

/// Time to log, or what a change makes of an entry.
#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    as = TimeEntryBody,
    example = json!({"workDate": "2026-11-06", "duration": "3h", "comment": "OIDC client set up in staging", "billable": true})
)]
pub struct TimeEntryBody {
    /// The day the time was spent, at most today in the member's time zone.
    #[schema(value_type = String, format = Date)]
    work_date: Date,
    /// The duration as typed: `1h30`, `1.5` or `1,5` (hours), `90m`, `1:30`.
    /// Give it or `minutes`, not both.
    #[serde(default)]
    duration: Option<String>,
    /// The duration in minutes, instead of `duration`.
    #[serde(default)]
    minutes: Option<i64>,
    #[serde(default)]
    comment: Option<String>,
    /// `false` when left out.
    #[serde(default)]
    billable: bool,
    /// The ticket's remaining work once logged, as typed (`7h`, `1.5`…; `""`
    /// clears it). Left out with `remainingMinutes` when logging: lowered by
    /// the time logged, never below zero, if the ticket holds some.
    #[serde(default)]
    remaining: Option<String>,
    /// The remaining work in minutes, instead of `remaining`.
    #[serde(default)]
    remaining_minutes: Option<i64>,
}

/// `from`, `to` and the page of `GET /me/time-entries`.
#[derive(Debug, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct MineParams {
    /// First work date, included.
    #[param(value_type = String, format = Date)]
    from: Date,
    /// Last work date, included: a year at most after `from`.
    #[param(value_type = String, format = Date)]
    to: Date,
    /// Page size, 1 to 200 (50 by default).
    limit: Option<usize>,
    /// `nextCursor` of the previous page.
    cursor: Option<String>,
}

/// The page of `GET /issues/{idOrKey}/time-entries`.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct IssueParams {
    /// Page size, 1 to 200 (50 by default).
    limit: Option<usize>,
    /// `nextCursor` of the previous page.
    cursor: Option<String>,
}

/// What the member acting may do with time entries on `project`.
pub(crate) async fn acting(state: &AppState, tx: &mut TenantTx, project: Uuid) -> Result<Acting, Problem> {
    let account = tx.account_id().as_u128();
    if is_tenant_admin(tx) {
        return Ok(Acting {
            account,
            logs_time: true,
            edits: true,
            administers: true,
        });
    }
    let permissions = permissions::effective(state, tx, Some(project)).await?;
    Ok(Acting {
        account,
        logs_time: permissions.contains(Permission::LogTime),
        edits: permissions.contains(Permission::Edit),
        administers: permissions.contains(Permission::AdministerNode),
    })
}

fn view(entry: TimeEntry, acting: &Acting) -> TimeEntryView {
    TimeEntryView {
        can_change: rules::can_change(entry.account_id.map(|id| id.as_u128()), acting),
        author: person(entry.account_id, entry.author_name.as_ref()),
        external_author: entry.external_author,
        issue: IssueRefView {
            id: entry.issue_id,
            key: entry.issue_key,
            summary: entry.issue_summary,
        },
        id: entry.id,
        work_date: entry.work_date,
        minutes: entry.minutes,
        comment: entry.comment,
        billable: entry.billable,
        origin: entry.origin.into(),
        created_at: entry.created_at,
        updated_at: entry.updated_at,
        version: entry.version,
    }
}

/// The minutes of `body` and the field they were given in; the errors of
/// both missing, both given, or a duration that does not read.
fn minutes_of(body: &TimeEntryBody) -> Result<(i64, &'static str), Problem> {
    let refused = |field: &str, code| Problem::validation(vec![FieldError::new(field, code)]);
    match (body.duration.as_deref(), body.minutes) {
        (Some(_), Some(_)) => Err(refused("minutes", "not_allowed")),
        (None, None) => Err(refused("duration", "required")),
        (None, Some(minutes)) => Ok((minutes, "minutes")),
        (Some(raw), None) => rules::parse_duration(raw)
            .map(|minutes| (minutes, "duration"))
            .map_err(|e| refused("duration", e.code())),
    }
}

/// `body` checked for the day of `person` (who logged the entry), `except`
/// the entry it changes: its duration, its work date, their day under 24 h
/// (locked until the transaction ends), its comment. Whoever changes the
/// entry of someone else checks that day on the projects they see: a refusal
/// must not tell what the person logged elsewhere.
async fn checked(
    tx: &mut TenantTx,
    body: &TimeEntryBody,
    person: Uuid,
    except: Option<Uuid>,
) -> Result<(i32, Option<String>), Problem> {
    let (minutes, field) = minutes_of(body)?;
    let comment = rules::comment(body.comment.as_deref());
    repo::lock_day(tx, person, body.work_date).await?;
    let local = |date| infra::capacity::local_date(date).ok_or_else(|| Problem::new(ErrorCode::Internal));
    let projects = if person == tx.account_id() {
        None
    } else {
        Sight::of(tx).await?.visible()
    };
    let day = rules::Day {
        today: local(repo::today_of(tx, person).await?)?,
        logged_minutes: repo::logged_on(tx, person, body.work_date, except, projects.as_deref()).await?,
    };
    let entry = rules::Entry {
        work_date: local(body.work_date)
            .map_err(|_| Problem::validation(vec![FieldError::new("workDate", "invalid")]))?,
        minutes,
        comment: comment.as_deref(),
    };
    rules::check(&entry, &day, field).map_err(Problem::validation)?;
    // In range once checked: at most a day.
    let minutes = i32::try_from(minutes).unwrap_or(rules::DAY_MINUTES);
    Ok((minutes, comment))
}

fn event_payload(entry: &TimeEntry, issue: &Issue) -> serde_json::Value {
    json!({
        "timeEntryId": entry.id,
        "key": issue.key,
        "projectId": issue.project_id,
        "accountId": entry.account_id,
        "workDate": entry.work_date,
        "minutes": entry.minutes,
        "billable": entry.billable,
    })
}

async fn record_event(
    tx: &mut TenantTx,
    kind: &'static str,
    issue: &Issue,
    payload: serde_json::Value,
) -> Result<(), Problem> {
    let actor = tx.account_id();
    infra::outbox::record(
        tx,
        &infra::outbox::Event {
            kind,
            aggregate_type: "issue",
            aggregate_id: issue.id,
            payload,
            actor_id: Some(actor),
        },
    )
    .await?;
    Ok(())
}

/// `GET /api/v1/issues/{idOrKey}/time-entries`.
#[utoipa::path(
    get,
    path = "/issues/{idOrKey}/time-entries",
    tag = TAG,
    security(("session" = []), ("bearer" = ["time:read"])),
    operation_id = "listIssueTimeEntries",
    summary = "The time logged on a ticket",
    description = "Whoever sees its project: the entries, newest work date first, with the time \
                   spent on the ticket (all its entries) and its billable part.",
    params(
        ("idOrKey" = String, Path, description = "Id, key or former key of the ticket"),
        IssueParams,
    ),
    responses(
        (status = 200, description = "A page of entries", body = IssuePage),
        (status = 400, description = "`invalid_query`: `limit` or `cursor`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such ticket visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiPath(id_or_key): ApiPath<String>,
    ApiQuery(params): ApiQuery<IssueParams>,
) -> Result<ApiJson<IssuePage>, Problem> {
    let (limit, after) = PageParams {
        limit: params.limit,
        cursor: params.cursor,
    }
    .resolve()?;
    let (issue, project) = visible_issue(&state, &mut tx, &id_or_key).await?;
    let acting = acting(&state, &mut tx, project.id).await?;
    let page = repo::of_issue(&mut tx, issue.id, limit, after).await?;
    let totals = repo::totals_of_issue(&mut tx, issue.id).await?;
    let content = infra::tickets::content::Content::of(&mut tx, project.id).await?;
    let remaining_minutes = remaining_work::minutes_in(&issue, &content);
    tx.commit().await?;
    Ok(ApiJson(IssuePage {
        items: page.items.into_iter().map(|e| view(e, &acting)).collect(),
        next_cursor: page.next.map(encode_cursor),
        total_minutes: totals.minutes,
        billable_minutes: totals.billable_minutes,
        can_log: rules::can_log(&acting) && !project.archived,
        remaining_minutes,
        can_estimate: rules::can_estimate(&acting) && !project.archived,
    }))
}

/// `POST /api/v1/issues/{idOrKey}/time-entries`: idempotent with `Idempotency-Key`.
#[utoipa::path(
    post,
    path = "/issues/{idOrKey}/time-entries",
    tag = TAG,
    security(("session" = []), ("bearer" = ["time:write"])),
    operation_id = "createIssueTimeEntry",
    summary = "Log time on a ticket",
    description = "Members with `log_time` on its project (tenant admins always), for themselves. \
                   Records `time_logged` in the ticket's history and writes `time.entry_created` \
                   to the event outbox. In the same transaction, the ticket's remaining work is set \
                   to `remaining` or `remainingMinutes`; without either, lowered by the time logged \
                   (never below zero) when the ticket holds some.",
    params(
        ("idOrKey" = String, Path, description = "Id, key or former key of the ticket"),
        ("Idempotency-Key" = Option<String>, Header, description = "Unique key of this creation, 1 to 255 visible ASCII characters"),
    ),
    request_body = TimeEntryBody,
    responses(
        (status = 201, description = "The entry", body = TimeEntryView, headers(
            ("ETag" = String, description = "Version of the entry"),
            ("Location" = String, description = "URL of the entry"),
        )),
        (status = 400, description = "`validation_failed`: `duration` or `minutes` (`required`, `invalid`, `out_of_range`: not more than nothing and at most 24 h, `day_limit`: the member's day past 24 h, `not_allowed`: both given), `workDate` (`in_future`), `comment` (`too_long`); `idempotency_key.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`permission.denied`, `csrf.invalid`; `service_account.not_allowed`: a service account's token", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such ticket visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`node.archived`, or `idempotency_key.in_flight`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 422, description = "`idempotency_key.reused`: the key came with another request", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id_or_key): ApiPath<String>,
    ApiJson(body): ApiJson<TimeEntryBody>,
) -> Result<Response, Problem> {
    let account = tx.person()?;
    let (issue, project) = visible_issue(&state, &mut tx, &id_or_key).await?;
    let operation = format!("POST /api/v1/issues/{}/time-entries", issue.id);
    let acting = acting(&state, &mut tx, project.id).await?;
    if !rules::can_log(&acting) {
        return Err(Problem::new(ErrorCode::PermissionDenied).with_detail("missing permission: log_time"));
    }
    let key = match idempotency::start(&mut tx, &headers, &operation, &body).await? {
        Start::Proceed(key) => key,
        Start::Replay(response) => return Ok(response),
    };
    ensure_changeable(&project)?;
    let remaining = remaining_work::asked(body.remaining.as_deref(), body.remaining_minutes)?;
    let (minutes, comment) = checked(&mut tx, &body, account, None).await?;
    // Before the insertion, whose foreign key shares the ticket's lock: the
    // remaining work, below, needs it alone, and two members logging time at
    // once would wait for each other. After the day's, as in `update`.
    locked_issue(&mut tx, issue.id, None).await?;
    let author = tx.author();
    let resource = infra::resources::find_by_account(&mut tx, account)
        .await?
        .map(|r| r.id);
    let entry = repo::insert(
        &mut tx,
        infra::id::new_id(),
        issue.id,
        account,
        resource,
        author.origin,
        &Written {
            work_date: body.work_date,
            minutes,
            comment: comment.as_deref(),
            billable: body.billable,
        },
    )
    .await?;
    crate::issue_history::record(
        &mut tx,
        issue.id,
        &[infra::audit::Entry {
            new: Some(json!({
                "timeEntryId": entry.id,
                "workDate": entry.work_date,
                "minutes": entry.minutes,
            })),
            ..infra::audit::Entry::action(Action::TimeLogged)
        }],
    )
    .await?;
    record_event(
        &mut tx,
        "time.entry_created",
        &issue,
        event_payload(&entry, &issue),
    )
    .await?;
    match remaining {
        Some(remaining) => {
            remaining_work::set(&mut tx, project.id, issue.id, remaining).await?;
        }
        None => remaining_work::adjust(&mut tx, project.id, issue.id, i64::from(entry.minutes)).await?,
    }
    tracing::info!(target: "audit", actor = %account, origin = author.origin.as_str(), issue = %issue.id, time_entry = %entry.id, minutes = entry.minutes, "time logged");
    let (id, version) = (entry.id, entry.version);
    let response = idempotency::created(
        &mut tx,
        key.as_deref(),
        &view(entry, &acting),
        format!("/api/v1/time-entries/{id}"),
        version,
    )
    .await?;
    tx.commit().await?;
    Ok(response)
}

/// The entry `id`, locked, with its ticket and project, if the member sees
/// the ticket and its version is one of `versions`; else 404 or 412.
async fn locked(
    state: &AppState,
    tx: &mut TenantTx,
    id: Uuid,
    versions: Option<&[i64]>,
) -> Result<(TimeEntry, Issue, Node), Problem> {
    let not_found = || Problem::new(ErrorCode::NotFound).with_detail("no such time entry");
    let version = repo::lock(tx, id).await?.ok_or_else(not_found)?;
    let entry = repo::find(tx, id).await?.ok_or_else(not_found)?;
    let issue = infra::issues::find(tx, entry.issue_id)
        .await?
        .ok_or_else(not_found)?;
    let project = visible_node(state, tx, issue.project_id, "no such time entry").await?;
    if versions.is_some_and(|v| !v.contains(&version)) {
        return Err(Problem::new(ErrorCode::PreconditionFailed)
            .with_detail("the time entry changed since this version"));
    }
    Ok((entry, issue, project))
}

/// `PUT /api/v1/time-entries/{id}`: requires `If-Match`.
#[utoipa::path(
    put,
    path = "/time-entries/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["time:write"])),
    operation_id = "updateTimeEntry",
    summary = "Change a time entry",
    description = "Its author while they hold `log_time` on the project, or those who administer \
                   it. The same rules as logging apply, the entry's own time left out of its \
                   author's day. Writes `time.entry_updated` to the event outbox with the values \
                   before. `remaining` or `remainingMinutes` also sets the ticket's remaining work; \
                   left out, it stays as it is.",
    params(
        ("id" = Uuid, Path, description = "Id of the entry"),
        ("If-Match" = String, Header, description = "ETag of the version changed, or `*`"),
    ),
    request_body = TimeEntryBody,
    responses(
        (status = 200, description = "The entry", body = TimeEntryView, headers(
            ("ETag" = String, description = "Version of the entry"),
        )),
        (status = 400, description = "`validation_failed`, as when logging", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`permission.denied`: neither its author nor administering the project, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such entry on a ticket visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`node.archived`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "`precondition_failed`: the entry changed since this version", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`precondition_required`: `If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<TimeEntryBody>,
) -> Result<Response, Problem> {
    let if_match = require_if_match(&headers)?;
    let (entry, issue, project) = locked(&state, &mut tx, id, if_match.versions()).await?;
    let acting = acting(&state, &mut tx, project.id).await?;
    if !rules::can_change(entry.account_id.map(|id| id.as_u128()), &acting) {
        return Err(Problem::new(ErrorCode::PermissionDenied)
            .with_detail("only its author or a project administrator changes a time entry"));
    }
    ensure_changeable(&project)?;
    let remaining = remaining_work::asked(body.remaining.as_deref(), body.remaining_minutes)?;
    if remaining.is_some() && !rules::can_estimate(&acting) {
        return Err(
            Problem::new(ErrorCode::PermissionDenied).with_detail("missing permission: log_time or edit")
        );
    }
    // Checked in the day of the entry's author: an administrator changing
    // someone else's entry checks it there; an erased account has none.
    let person = entry.account_id.unwrap_or(Uuid::nil());
    let (minutes, comment) = checked(&mut tx, &body, person, Some(entry.id)).await?;
    let changed = repo::update(
        &mut tx,
        entry.id,
        &Written {
            work_date: body.work_date,
            minutes,
            comment: comment.as_deref(),
            billable: body.billable,
        },
    )
    .await?;
    let mut payload = event_payload(&changed, &issue);
    payload["before"] = json!({
        "workDate": entry.work_date,
        "minutes": entry.minutes,
        "billable": entry.billable,
    });
    record_event(&mut tx, "time.entry_updated", &issue, payload).await?;
    if let Some(remaining) = remaining {
        remaining_work::set(&mut tx, project.id, issue.id, remaining).await?;
    }
    let actor = tx.account_id();
    let origin = tx.author().origin;
    tracing::info!(target: "audit", actor = %actor, origin = origin.as_str(), issue = %issue.id, time_entry = %changed.id, minutes_before = entry.minutes, minutes = changed.minutes, "time entry changed");
    tx.commit().await?;
    let version = changed.version;
    let mut response = ApiJson(view(changed, &acting)).into_response();
    response.headers_mut().insert(header::ETAG, etag(version));
    Ok(response)
}

/// `DELETE /api/v1/time-entries/{id}`: requires `If-Match`.
#[utoipa::path(
    delete,
    path = "/time-entries/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["time:write"])),
    operation_id = "deleteTimeEntry",
    summary = "Delete a time entry",
    description = "Its author while they hold `log_time` on the project, or those who administer \
                   it. Writes `time.entry_deleted` to the event outbox.",
    params(
        ("id" = Uuid, Path, description = "Id of the entry"),
        ("If-Match" = String, Header, description = "ETag of the version deleted, or `*`"),
    ),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`permission.denied`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such entry on a ticket visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`node.archived`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "`precondition_failed`: the entry changed since this version", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`precondition_required`: `If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<StatusCode, Problem> {
    let if_match = require_if_match(&headers)?;
    let (entry, issue, project) = locked(&state, &mut tx, id, if_match.versions()).await?;
    let acting = acting(&state, &mut tx, project.id).await?;
    if !rules::can_change(entry.account_id.map(|id| id.as_u128()), &acting) {
        return Err(Problem::new(ErrorCode::PermissionDenied)
            .with_detail("only its author or a project administrator deletes a time entry"));
    }
    ensure_changeable(&project)?;
    repo::delete(&mut tx, entry.id).await?;
    record_event(
        &mut tx,
        "time.entry_deleted",
        &issue,
        event_payload(&entry, &issue),
    )
    .await?;
    let actor = tx.account_id();
    let origin = tx.author().origin;
    tracing::info!(target: "audit", actor = %actor, origin = origin.as_str(), issue = %issue.id, time_entry = %entry.id, minutes = entry.minutes, "time entry deleted");
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/v1/me/time-entries`.
#[utoipa::path(
    get,
    path = "/me/time-entries",
    tag = TAG,
    security(("session" = []), ("bearer" = ["time:read"])),
    operation_id = "listMyTimeEntries",
    summary = "The time the signed-in member logged over a period",
    description = "Their entries with a work date from `from` to `to` (local dates), oldest \
                   first, on the tickets they still see; with the time logged per day, per ISO \
                   week and over the period, billable time apart.",
    params(MineParams),
    responses(
        (status = 200, description = "A page of entries", body = MinePage),
        (status = 400, description = "`invalid_query`: `to` before `from`, a period over a year, `limit` or `cursor`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn mine(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiQuery(params): ApiQuery<MineParams>,
) -> Result<ApiJson<MinePage>, Problem> {
    let (limit, after) = PageParams {
        limit: params.limit,
        cursor: params.cursor,
    }
    .resolve()?;
    if params.to < params.from || (params.to - params.from).whole_days() >= MAX_PERIOD_DAYS {
        return Err(
            Problem::new(ErrorCode::InvalidQuery).with_detail("from and to must span one day to a year")
        );
    }
    let account = tx.account_id();
    let visible = Sight::of(&mut tx).await?.visible();
    let page = repo::of_account(
        &mut tx,
        account,
        params.from,
        params.to,
        visible.as_deref(),
        limit,
        after,
    )
    .await?;
    let totals =
        repo::totals_of_account(&mut tx, account, params.from, params.to, visible.as_deref()).await?;
    // What the member may do with the entries, per project.
    let mut actings: Vec<(Uuid, Acting)> = Vec::new();
    let mut items = Vec::with_capacity(page.items.len());
    for entry in page.items {
        let acting = match actings.iter().find(|(p, _)| *p == entry.project_id) {
            Some((_, acting)) => *acting,
            None => {
                let acting = acting(&state, &mut tx, entry.project_id).await?;
                actings.push((entry.project_id, acting));
                acting
            }
        };
        items.push(view(entry, &acting));
    }
    tx.commit().await?;
    let date = |day: domain::dates::Date| infra::capacity::sql_date(day).ok_or(ErrorCode::Internal);
    let days = totals
        .days
        .iter()
        .map(|day| {
            Ok(DayTotal {
                date: date(day.date)?,
                minutes: day.spent.minutes,
                billable_minutes: day.spent.billable_minutes,
            })
        })
        .collect::<Result<_, ErrorCode>>()?;
    let weeks = totals
        .weeks
        .iter()
        .map(|week| {
            Ok(WeekTotal {
                start: date(week.date)?,
                minutes: week.spent.minutes,
                billable_minutes: week.spent.billable_minutes,
            })
        })
        .collect::<Result<_, ErrorCode>>()?;
    Ok(ApiJson(MinePage {
        items,
        next_cursor: page.next.map(encode_cursor),
        days,
        weeks,
        total_minutes: totals.period.minutes,
        billable_minutes: totals.period.billable_minutes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(duration: Option<&str>, minutes: Option<i64>) -> TimeEntryBody {
        TimeEntryBody {
            work_date: time::macros::date!(2026 - 11 - 06),
            duration: duration.map(str::to_owned),
            minutes,
            comment: None,
            billable: false,
            remaining: None,
            remaining_minutes: None,
        }
    }

    fn code(result: Result<(i64, &'static str), Problem>) -> &'static str {
        result.unwrap_err().errors[0].code
    }

    #[test]
    fn a_duration_is_typed_or_given_in_minutes_not_both() {
        assert_eq!(minutes_of(&body(Some("1h30"), None)).unwrap(), (90, "duration"));
        assert_eq!(minutes_of(&body(None, Some(45))).unwrap(), (45, "minutes"));
        assert_eq!(code(minutes_of(&body(None, None))), "required");
        assert_eq!(code(minutes_of(&body(Some("1h"), Some(60)))), "not_allowed");
        assert_eq!(code(minutes_of(&body(Some("soon"), None))), "invalid");
    }
}
