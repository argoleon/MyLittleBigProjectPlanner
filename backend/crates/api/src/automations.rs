//! Automation rules of a project configuration (specification §5,
//! P02-US03): what starts them, the condition on the ticket, what they do.
//!
//! Rules are read from the draft if the configuration has one; a change
//! goes to the draft. Only the switch applies at once, without publishing.
//! The worker runs them (`infra::automation_runs`) and logs each run; here
//! a rule is tried on a ticket, and nothing of it is kept.

use std::collections::{BTreeMap, BTreeSet};

use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::automation::{Action, Assignee, MAX_RULES, Rule, Status, TriggerKind, validate};
use domain::configuration::{Item, ItemKind};
use domain::validation::FieldError;
use infra::automation_runs::{self as engine, Ground};
use infra::automations::{self as repo, ActionDoc, Outcome, People, StoredRule, TriggerDoc, WriteConflict};
use infra::configs as configs_repo;
use infra::uuid::Uuid;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use tracing::instrument::WithSubscriber;
use tracing::subscriber::NoSubscriber;
use utoipa::{IntoParams, ToSchema};

use crate::AppState;
use crate::configs::{TAG, require_config_admin};
use crate::etag::require_if_match;
use crate::extract::{AcceptLanguage, ApiJson, ApiPath, ApiQuery};
use crate::idempotency::{self, Start};
use crate::issues::visible_issue;
use crate::nodes::Sight;
use crate::notification_rules::{RecipientsBody, StageView};
use crate::pagination::{PageParams, encode_cursor};
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::roles::Language;
use crate::tenant::TenantTx;
use crate::transition_rules::{ReferencesView, named_references};
use crate::workflows::draft;

/// What starts a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = AutomationTriggerKind)]
pub enum TriggerKindView {
    Created,
    FieldChanged,
    Transitioned,
    Commented,
    Scheduled,
}

/// How often a scheduled rule runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = AutomationFrequency)]
pub enum FrequencyView {
    Daily,
    Weekly,
    Monthly,
}

/// What starts a rule; each kind takes its own properties.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = AutomationTrigger, example = json!({"kind": "scheduled", "frequency": "weekly", "weekdays": [1], "time": "08:00"}))]
pub struct TriggerBody {
    kind: TriggerKindView,
    /// `field_changed`: `summary`, `description`, `priority`, `assigneeId`,
    /// `startDate`, `dueDate`, or `fields.{id}`; any of them when empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fields: Option<Vec<String>>,
    /// `transitioned`: the statuses reached; any of them when empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status_ids: Option<Vec<Uuid>>,
    /// `scheduled` only, as what follows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    frequency: Option<FrequencyView>,
    /// `weekly`: from 1 (Monday) to 7 (Sunday).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    weekdays: Option<Vec<u8>>,
    /// `monthly`: from 1 to 31, the last day in a shorter month.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    day: Option<u8>,
    /// `HH:MM`, in the time zone of the organization.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    time: Option<String>,
}

/// What a rule does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = AutomationActionKind)]
pub enum ActionKindView {
    /// Gives `field` the value `value`, or the date `inDays` from the run.
    SetField,
    ClearField,
    /// Takes the transition that leads to `statusId`.
    Transition,
    Assign,
    Comment,
    CreateTicket,
    Notify,
}

/// Whom a rule assigns the ticket to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = AutomationAssignee)]
pub enum AssignToView {
    /// Whoever made the change that started the rule.
    Author,
    Reporter,
    /// `accountId`.
    Member,
    Nobody,
}

/// Where a ticket created by a rule goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = AutomationPlace)]
pub enum PlaceView {
    /// Under the ticket of the rule.
    Under,
    /// Linked to it (relates to).
    Linked,
    Alone,
}

/// An action of a rule; each kind takes its own properties. In the texts,
/// `{ticket}` is the key of the ticket and `{title}` its summary.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = AutomationAction, example = json!({"kind": "set_field", "field": "dueDate", "inDays": 7}))]
pub struct ActionBody {
    kind: ActionKindView,
    /// `set_field`, `clear_field`: `priority`, `startDate`, `dueDate` or
    /// `fields.{id}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    field: Option<String>,
    /// `set_field`: a value that fits the field, as on a ticket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<serde_json::Value>,
    /// `set_field` of a date, instead of `value`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    in_days: Option<i32>,
    /// `transition` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status_id: Option<Uuid>,
    /// `assign` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    assign_to: Option<AssignToView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account_id: Option<Uuid>,
    /// `comment` only: 1 to 2000 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    /// `comment`: also for the requester, on the portal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    public: Option<bool>,
    /// `create_ticket` only, as what follows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    type_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    summary: Option<String>,
    /// Plain text, a paragraph per line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<PlaceView>,
    /// `notify` only, like `message`: 1 to 500 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recipients: Option<RecipientsBody>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

/// A rule to add or to replace.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = AutomationBody, example = json!({
    "nameTranslations": {"en": "Urgent tickets", "fr": "Tickets urgents"},
    "trigger": {"kind": "created"},
    "condition": "priority = highest",
    "actions": [
        {"kind": "set_field", "field": "dueDate", "inDays": 7},
        {"kind": "comment", "text": "{ticket} is due in a week.", "public": false}
    ]
}))]
pub struct RuleBody {
    /// By language, 1 to 100 characters, one language at least.
    name_translations: BTreeMap<String, String>,
    trigger: TriggerBody,
    /// A filter of the query language the ticket must match, without
    /// `currentUser()`; empty: none. Required for `scheduled`.
    #[serde(default)]
    condition: String,
    /// 1 to 10, in the order they run.
    actions: Vec<ActionBody>,
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = AutomationRunStatus)]
pub enum StatusView {
    Done,
    /// An action could not be done: none of them was.
    Failed,
    /// Not run: rules were triggering one another, likely a loop.
    Stopped,
    /// Not run: the organization had all its runs of the hour.
    Limited,
}

impl From<Status> for StatusView {
    fn from(status: Status) -> Self {
        match status {
            Status::Done => Self::Done,
            Status::Failed => Self::Failed,
            Status::Stopped => Self::Stopped,
            Status::Limited => Self::Limited,
        }
    }
}

impl From<StatusView> for Status {
    fn from(view: StatusView) -> Self {
        match view {
            StatusView::Done => Self::Done,
            StatusView::Failed => Self::Failed,
            StatusView::Stopped => Self::Stopped,
            StatusView::Limited => Self::Limited,
        }
    }
}

/// The last run of a rule.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AutomationLastRun)]
pub struct LastRunView {
    status: StatusView,
    #[serde(with = "time::serde::rfc3339")]
    at: OffsetDateTime,
}

/// What is wrong in a rule: its configuration cannot be published.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = AutomationRuleProblem)]
pub struct RuleProblemView {
    /// The path in the rule: `actions[0].statusId`.
    #[schema(example = "actions[0].statusId")]
    field: String,
    #[schema(example = "not_found")]
    code: String,
}

impl From<FieldError> for RuleProblemView {
    fn from(error: FieldError) -> Self {
        Self {
            field: error.field,
            code: error.code.to_owned(),
        }
    }
}

/// A rule.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = Automation)]
pub struct RuleView {
    /// The same from one version of the configuration to the next.
    id: Uuid,
    #[schema(required = true)]
    name: Option<String>,
    name_translations: BTreeMap<String, String>,
    trigger: TriggerBody,
    condition: String,
    actions: Vec<ActionBody>,
    /// False: switched off, in every version.
    enabled: bool,
    /// What names something the configuration no longer has.
    problems: Vec<RuleProblemView>,
    /// Within the 30 days the log keeps.
    #[schema(required = true)]
    last_run: Option<LastRunView>,
    #[schema(example = 1)]
    version: i64,
}

/// The rules of a configuration, in the order they run, with the names of
/// the roles, groups and members they name.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AutomationList)]
pub struct RuleList {
    stage: StageView,
    items: Vec<RuleView>,
    references: ReferencesView,
}

/// `value` read as the other form of the same JSON (`infra::automations`).
fn converted<T: DeserializeOwned>(value: impl Serialize) -> Result<T, Problem> {
    serde_json::to_value(value)
        .and_then(serde_json::from_value)
        .map_err(|e| Problem::internal(&e))
}

fn view(
    language: &Language,
    stored: &StoredRule,
    problems: Vec<FieldError>,
    last_run: Option<&(OffsetDateTime, Status)>,
) -> Result<RuleView, Problem> {
    let rule = &stored.rule;
    Ok(RuleView {
        id: stored.item_id,
        name: language.label(&rule.name),
        name_translations: rule.name.clone(),
        trigger: converted(TriggerDoc::of(&rule.trigger))?,
        condition: rule.condition.clone(),
        actions: rule
            .actions
            .iter()
            .map(|action| converted(ActionDoc::of(action)))
            .collect::<Result<_, _>>()?,
        enabled: stored.enabled,
        problems: problems.into_iter().map(RuleProblemView::from).collect(),
        last_run: last_run.map(|(at, status)| LastRunView {
            status: (*status).into(),
            at: *at,
        }),
        version: stored.version,
    })
}

fn not_found(what: &'static str) -> Problem {
    Problem::new(ErrorCode::NotFound).with_detail(what)
}

fn conflict_problem(conflict: WriteConflict) -> Problem {
    match conflict {
        WriteConflict::NotFound => not_found("no such automation"),
        WriteConflict::VersionMismatch => Problem::new(ErrorCode::PreconditionFailed),
    }
}

/// The version the rules are read from: the draft, else the published one.
async fn stage_of(tx: &mut TenantTx, config: Uuid) -> Result<(Uuid, StageView), Problem> {
    let config = configs_repo::find(tx, config)
        .await?
        .ok_or_else(|| not_found("no such configuration"))?;
    Ok(match config.draft {
        Some(draft) => (draft.id, StageView::Draft),
        None => (config.published.id, StageView::Published),
    })
}

/// The errors of each rule of `version`, by rule.
async fn problems_of(
    tx: &mut TenantTx,
    config: Uuid,
    version: Uuid,
) -> Result<BTreeMap<Uuid, Vec<FieldError>>, Problem> {
    Ok(repo::problems(tx, config, version)
        .await?
        .into_iter()
        .map(|(rule, errors)| (rule.item_id, errors))
        .collect())
}

/// What keeps the rules of the draft `version` of `config` from being
/// published, each path starting with its rule (`automations.{id}.…`).
pub(crate) async fn publish_errors(
    tx: &mut TenantTx,
    config: Uuid,
    version: Uuid,
) -> Result<Vec<FieldError>, Problem> {
    Ok(repo::problems(tx, config, version)
        .await?
        .into_iter()
        .flat_map(|(rule, errors)| {
            errors
                .into_iter()
                .map(move |e| FieldError::new(format!("automations.{}.{}", rule.item_id, e.field), e.code))
        })
        .collect())
}

/// The rule `item` of `version`.
async fn rule_of(tx: &mut TenantTx, config: Uuid, version: Uuid, item: Uuid) -> Result<StoredRule, Problem> {
    repo::list(tx, config, version)
        .await?
        .into_iter()
        .find(|rule| rule.item_id == item)
        .ok_or_else(|| not_found("no such automation"))
}

/// The view of the rule `item` of `version`.
async fn rule_view(
    tx: &mut TenantTx,
    language: &Language,
    config: Uuid,
    version: Uuid,
    item: Uuid,
) -> Result<RuleView, Problem> {
    let rule = rule_of(tx, config, version, item).await?;
    let problems = problems_of(tx, config, version)
        .await?
        .remove(&item)
        .unwrap_or_default();
    let last_runs = repo::last_runs(tx, config).await?;
    view(language, &rule, problems, last_runs.get(&item))
}

/// The rule of `body`, checked against the content of `version`.
async fn checked(tx: &mut TenantTx, version: Uuid, body: &RuleBody) -> Result<Rule, Problem> {
    let trigger: TriggerDoc = converted(&body.trigger)?;
    let actions: Vec<ActionDoc> = converted(&body.actions)?;
    let rule = repo::read_rule(&body.name_translations, &trigger, &body.condition, &actions)
        .map_err(Problem::validation)?;
    let fields = infra::fields::list(tx, version).await?;
    let types = infra::issue_types::list(tx, version).await?;
    let workflows = infra::workflows::load(tx, version).await?;
    let refs = People::named_by(tx, &[&rule])
        .await?
        .references(&fields, &types, &workflows);
    validate(&rule, &refs).map_err(Problem::validation)?;
    Ok(rule)
}

/// Counts the change of the rule `item` in the draft.
async fn changed(tx: &mut TenantTx, draft: Uuid, item: Uuid) -> Result<(), Problem> {
    let item = Item {
        kind: ItemKind::Automation,
        id: item.as_u128(),
    };
    configs_repo::record_change(tx, draft, item).await?;
    Ok(())
}

fn path(config: Uuid) -> String {
    format!("/api/v1/project-configs/{config}/automations")
}

/// `GET /api/v1/project-configs/{id}/automations`.
#[utoipa::path(
    get,
    path = "/project-configs/{id}/automations",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "listAutomations",
    summary = "List the automations of a configuration",
    description = "Tenant admins and configuration admins. In the order they run; from the draft if the \
                   configuration has one. `references` names the roles, groups and members they name \
                   (one deleted since is left out).",
    params(
        ("id" = Uuid, Path, description = "Id of the configuration"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    responses(
        (status = 200, description = "Its automations", body = RuleList),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such configuration in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list(
    mut tx: TenantTx,
    accept: AcceptLanguage,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Response, Problem> {
    require_config_admin(&tx)?;
    let (version, stage) = stage_of(&mut tx, id).await?;
    let rules = repo::list(&mut tx, id, version).await?;
    let mut problems = problems_of(&mut tx, id, version).await?;
    let last_runs = repo::last_runs(&mut tx, id).await?;
    let (mut roles, mut groups, mut members) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for action in rules.iter().flat_map(|stored| &stored.rule.actions) {
        match action {
            Action::Notify { recipients, .. } => {
                roles.extend(recipients.roles.iter().map(|id| Uuid::from_u128(*id)));
                groups.extend(recipients.groups.iter().map(|id| Uuid::from_u128(*id)));
                members.extend(recipients.accounts.iter().map(|id| Uuid::from_u128(*id)));
            }
            Action::Assign(Assignee::Member(member)) => {
                members.insert(Uuid::from_u128(*member));
            }
            _ => {}
        }
    }
    let language = Language::of(&tx, &accept);
    let references = named_references(&mut tx, &language, roles, groups, members).await?;
    let items = rules
        .iter()
        .map(|rule| {
            view(
                &language,
                rule,
                problems.remove(&rule.item_id).unwrap_or_default(),
                last_runs.get(&rule.item_id),
            )
        })
        .collect::<Result<_, _>>()?;
    tx.commit().await?;
    let mut response = ApiJson(RuleList {
        stage,
        items,
        references,
    })
    .into_response();
    language.headers(&mut response);
    Ok(response)
}

/// `POST /api/v1/project-configs/{id}/automations`: idempotent with
/// `Idempotency-Key`.
#[utoipa::path(
    post,
    path = "/project-configs/{id}/automations",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "createAutomation",
    summary = "Add an automation to the draft of a configuration",
    description = "Tenant admins and configuration admins. In the draft, opened if needed, after the \
                   others; 50 at most. It runs on the projects of the configuration once the draft is \
                   published, as the \"Automation\" identity of the organization: without any role, it \
                   follows the conditions of the transitions and the required fields.",
    params(
        ("id" = Uuid, Path, description = "Id of the configuration"),
        ("Idempotency-Key" = Option<String>, Header, description = "Unique key of this creation, 1 to 255 visible ASCII characters"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    request_body = RuleBody,
    responses(
        (status = 201, description = "Added", body = RuleView, headers(
            ("Location" = String, description = "URL of the automations of the configuration"),
        )),
        (status = 400, description = "`validation_failed`: `nameTranslations`, `trigger.…`, `condition` (`required`, `invalid_query`, `current_user`, `unknown_field`, `too_long`), `actions` (`required`, `too_many`), `actions[0].…` (`required`, `not_found`, `not_applicable`, `unknown_member`, `out_of_range`, `too_long` or a value code)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such configuration in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`automation.limit_reached`, or `idempotency_key.in_flight`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 422, description = "`Idempotency-Key` already used for another request", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create(
    mut tx: TenantTx,
    accept: AcceptLanguage,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<RuleBody>,
) -> Result<Response, Problem> {
    require_config_admin(&tx)?;
    let key = match idempotency::start(&mut tx, &headers, &format!("POST {}", path(id)), &body).await? {
        Start::Proceed(key) => key,
        Start::Replay(response) => return Ok(response),
    };
    let draft = draft(&mut tx, id).await?;
    let rule = checked(&mut tx, draft, &body).await?;
    if repo::list(&mut tx, id, draft).await?.len() >= MAX_RULES {
        return Err(Problem::new(ErrorCode::AutomationLimitReached));
    }
    let item = infra::id::new_id();
    repo::insert(&mut tx, draft, item, &rule).await?;
    changed(&mut tx, draft, item).await?;
    tracing::info!(target: "audit", actor = %tx.account_id(), config = %id, automation = %item, "automation added");
    let language = Language::of(&tx, &accept);
    let view = rule_view(&mut tx, &language, id, draft, item).await?;
    let version = view.version;
    let mut response = idempotency::created(&mut tx, key.as_deref(), &view, path(id), version).await?;
    tx.commit().await?;
    language.headers(&mut response);
    Ok(response)
}

/// `PUT /api/v1/project-configs/{id}/automations/{automationId}`: requires
/// `If-Match`.
#[utoipa::path(
    put,
    path = "/project-configs/{id}/automations/{automationId}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "updateAutomation",
    summary = "Replace an automation in the draft of a configuration",
    description = "Tenant admins and configuration admins. The published one runs until the draft is \
                   published.",
    params(
        ("id" = Uuid, Path, description = "Id of the configuration"),
        ("automationId" = Uuid, Path, description = "Id of the automation"),
        ("If-Match" = String, Header, description = "ETag of the automation (its `version`), or `*`"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    request_body = RuleBody,
    responses(
        (status = 200, description = "The automation", body = RuleView),
        (status = 400, description = "`validation_failed`, as for its creation", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such configuration or automation", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The automation changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn update(
    mut tx: TenantTx,
    accept: AcceptLanguage,
    headers: HeaderMap,
    ApiPath((id, item)): ApiPath<(Uuid, Uuid)>,
    ApiJson(body): ApiJson<RuleBody>,
) -> Result<ApiJson<RuleView>, Problem> {
    require_config_admin(&tx)?;
    let if_match = require_if_match(&headers)?;
    let draft = draft(&mut tx, id).await?;
    rule_of(&mut tx, id, draft, item).await?;
    let rule = checked(&mut tx, draft, &body).await?;
    repo::update(&mut tx, draft, item, if_match.versions(), &rule)
        .await?
        .map_err(conflict_problem)?;
    changed(&mut tx, draft, item).await?;
    tracing::info!(target: "audit", actor = %tx.account_id(), config = %id, automation = %item, "automation changed");
    let language = Language::of(&tx, &accept);
    let view = rule_view(&mut tx, &language, id, draft, item).await?;
    tx.commit().await?;
    Ok(ApiJson(view))
}

/// `DELETE /api/v1/project-configs/{id}/automations/{automationId}`:
/// requires `If-Match`.
#[utoipa::path(
    delete,
    path = "/project-configs/{id}/automations/{automationId}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "deleteAutomation",
    summary = "Remove an automation from the draft of a configuration",
    description = "Tenant admins and configuration admins. The published one runs until the draft is \
                   published; switch it off to stop it at once. Its runs stay in the log.",
    params(
        ("id" = Uuid, Path, description = "Id of the configuration"),
        ("automationId" = Uuid, Path, description = "Id of the automation"),
        ("If-Match" = String, Header, description = "ETag of the automation (its `version`), or `*`"),
    ),
    responses(
        (status = 204, description = "Removed"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such configuration or automation", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The automation changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn delete(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath((id, item)): ApiPath<(Uuid, Uuid)>,
) -> Result<StatusCode, Problem> {
    require_config_admin(&tx)?;
    let if_match = require_if_match(&headers)?;
    let draft = draft(&mut tx, id).await?;
    repo::delete(&mut tx, draft, item, if_match.versions())
        .await?
        .map_err(conflict_problem)?;
    changed(&mut tx, draft, item).await?;
    tracing::info!(target: "audit", actor = %tx.account_id(), config = %id, automation = %item, "automation removed");
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Whether a rule may run.
#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AutomationSwitch, example = json!({"enabled": false}))]
pub struct SwitchBody {
    enabled: bool,
}

/// `PUT /api/v1/project-configs/{id}/automations/{automationId}/switch`.
#[utoipa::path(
    put,
    path = "/project-configs/{id}/automations/{automationId}/switch",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "switchAutomation",
    summary = "Switch an automation on or off, at once",
    description = "Tenant admins and configuration admins. Applies to the published version too, without \
                   publishing anything: what a rule gone wrong needs. A scheduled automation switched \
                   on again waits for its next time.",
    params(
        ("id" = Uuid, Path, description = "Id of the configuration"),
        ("automationId" = Uuid, Path, description = "Id of the automation"),
    ),
    request_body = SwitchBody,
    responses(
        (status = 204, description = "Done"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such configuration or automation", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn switch(
    mut tx: TenantTx,
    ApiPath((id, item)): ApiPath<(Uuid, Uuid)>,
    ApiJson(body): ApiJson<SwitchBody>,
) -> Result<StatusCode, Problem> {
    require_config_admin(&tx)?;
    let config = configs_repo::find(&mut tx, id)
        .await?
        .ok_or_else(|| not_found("no such configuration"))?;
    // In the draft, or published only: removed from the draft, it still runs.
    let versions = [config.draft.map(|d| d.id), Some(config.published.id)];
    let mut exists = false;
    for version in versions.into_iter().flatten() {
        exists = exists
            || repo::list(&mut tx, id, version)
                .await?
                .iter()
                .any(|r| r.item_id == item);
    }
    if !exists {
        return Err(not_found("no such automation"));
    }
    repo::switch(&mut tx, id, item, body.enabled).await?;
    tracing::info!(target: "audit", actor = %tx.account_id(), config = %id, automation = %item, enabled = body.enabled, "automation switched");
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// What an action did, or would do.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AutomationActionDone)]
pub struct ActionDoneView {
    kind: ActionKindView,
    /// False: the ticket was already so.
    changed: bool,
    /// The ticket created; `null` too when the member does not see it.
    #[schema(required = true)]
    issue_key: Option<String>,
}

/// Why a rule did nothing.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AutomationFailure)]
pub struct FailureView {
    /// The action that could not be done, from 0; `null` for the condition.
    #[schema(required = true)]
    action: Option<usize>,
    /// `condition_invalid`, `no_author`, `no_transition`,
    /// `condition_not_met`, `assigns_taker`, `validation_failed`,
    /// `workflow_invalid` or `unexpected`.
    #[schema(example = "no_transition")]
    code: String,
    /// `validation_failed`: the fields of the ticket at fault.
    errors: Vec<RuleProblemView>,
    /// `condition_not_met`: what the transition asks, as texts.
    conditions: Vec<String>,
}

fn outcome_views(
    language: &Language,
    outcome: Outcome,
    shown: bool,
) -> Result<(Vec<ActionDoneView>, Option<FailureView>), Problem> {
    let actions = outcome
        .actions
        .into_iter()
        .map(|done| {
            Ok(ActionDoneView {
                kind: converted(done.kind)?,
                changed: done.changed,
                issue_key: done.issue_key.filter(|_| shown),
            })
        })
        .collect::<Result<_, Problem>>()?;
    let failure = outcome.failure.map(|failure| FailureView {
        action: failure.action,
        code: failure.code,
        errors: failure
            .errors
            .into_iter()
            .map(|e| RuleProblemView {
                field: e.field,
                code: e.code,
            })
            .collect(),
        conditions: language.texts(failure.conditions),
    });
    Ok((actions, failure))
}

/// The ticket to try a rule on.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AutomationTest, example = json!({"issue": "PLAT-12"}))]
pub struct TestBody {
    /// Its id or key.
    #[schema(example = "PLAT-12")]
    issue: String,
}

/// What a rule would do on a ticket.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AutomationTestResult)]
pub struct TestView {
    issue_key: String,
    /// Whether the ticket meets the condition; false: nothing would be
    /// done.
    condition_met: bool,
    actions: Vec<ActionDoneView>,
    #[schema(required = true)]
    failure: Option<FailureView>,
}

/// `POST /api/v1/project-configs/{id}/automations/{automationId}/test`.
#[utoipa::path(
    post,
    path = "/project-configs/{id}/automations/{automationId}/test",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "testAutomation",
    summary = "Try an automation on a ticket, without effect",
    description = "Tenant admins and configuration admins, on a ticket they see in a project of the \
                   configuration. Runs the rule, whatever starts it and even switched off, then gives \
                   everything up: nothing changes, nobody is notified, nothing is logged. The member \
                   stands for the author of the change. The ticket follows the published \
                   configuration.",
    params(
        ("id" = Uuid, Path, description = "Id of the configuration"),
        ("automationId" = Uuid, Path, description = "Id of the automation"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the texts"),
    ),
    request_body = TestBody,
    responses(
        (status = 200, description = "What it would do", body = TestView),
        (status = 400, description = "`validation_failed`: `issue` `not_found` (no such ticket the member sees), `other_configuration` or `archived`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such configuration or automation", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn test(
    axum::extract::State(state): axum::extract::State<AppState>,
    mut tx: TenantTx,
    accept: AcceptLanguage,
    ApiPath((id, item)): ApiPath<(Uuid, Uuid)>,
    ApiJson(body): ApiJson<TestBody>,
) -> Result<Response, Problem> {
    require_config_admin(&tx)?;
    let (version, _) = stage_of(&mut tx, id).await?;
    let rule = rule_of(&mut tx, id, version, item).await?.rule;
    let refused = |code| Problem::validation(vec![FieldError::new("issue", code)]);
    let (issue, _) = match visible_issue(&state, &mut tx, &body.issue).await {
        Ok(found) => found,
        Err(problem) if problem.code == ErrorCode::NotFound => return Err(refused("not_found")),
        Err(problem) => return Err(problem),
    };
    let ground = Ground::of(&mut tx, &issue)
        .await?
        .ok_or_else(|| refused("archived"))?;
    if ground.config != id {
        return Err(refused("other_configuration"));
    }
    let actor = tx.account_id();
    let language = Language::of(&tx, &accept);
    let issue_key = issue.key.clone();
    let (condition_met, outcome) = match engine::holds(&mut tx, &ground, &rule, &issue).await? {
        Ok(false) => (false, Outcome::default()),
        Err(failure) => (
            false,
            Outcome {
                failure: Some(failure),
                ..Outcome::default()
            },
        ),
        // The audit log of the service says nothing of changes given up.
        Ok(true) => (
            true,
            engine::attempt(&mut tx, &ground, &rule, issue, Some(actor), 0, false)
                .with_subscriber(NoSubscriber::default())
                .await?,
        ),
    };
    let (actions, failure) = outcome_views(&language, outcome, true)?;
    // Never committed: the transaction goes with what it tried.
    drop(tx);
    let mut response = ApiJson(TestView {
        issue_key,
        condition_met,
        actions,
        failure,
    })
    .into_response();
    language.headers(&mut response);
    Ok(response)
}

/// `?automation=&status=&limit=&cursor=` of the log.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RunParams {
    /// Id of an automation: its runs only.
    automation: Option<Uuid>,
    /// The runs that ended so only.
    #[param(inline)]
    status: Option<StatusView>,
    /// Page size, from 1 to 200 (default 50).
    #[param(minimum = 1, maximum = 200)]
    limit: Option<usize>,
    /// `nextCursor` of the previous page.
    cursor: Option<String>,
}

/// A run of an automation on a ticket.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AutomationRun)]
pub struct RunView {
    id: Uuid,
    automation_id: Uuid,
    /// The name it had.
    #[schema(required = true)]
    automation_name: Option<String>,
    trigger: TriggerKindView,
    /// The key of its ticket; `null` when the member does not see it, or
    /// once deleted.
    #[schema(required = true)]
    issue_key: Option<String>,
    status: StatusView,
    actions: Vec<ActionDoneView>,
    #[schema(required = true)]
    failure: Option<FailureView>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
}

/// A page of the log of the automations.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AutomationRunPage)]
pub struct RunPage {
    items: Vec<RunView>,
    /// Cursor of the next (older) page, `null` on the last page.
    #[schema(required = true)]
    next_cursor: Option<String>,
}

fn trigger_kind(kind: TriggerKind) -> TriggerKindView {
    match kind {
        TriggerKind::Created => TriggerKindView::Created,
        TriggerKind::FieldChanged => TriggerKindView::FieldChanged,
        TriggerKind::Transitioned => TriggerKindView::Transitioned,
        TriggerKind::Commented => TriggerKindView::Commented,
        TriggerKind::Scheduled => TriggerKindView::Scheduled,
    }
}

/// `GET /api/v1/project-configs/{id}/automation-runs`.
#[utoipa::path(
    get,
    path = "/project-configs/{id}/automation-runs",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "listAutomationRuns",
    summary = "List the runs of the automations of a configuration",
    description = "Tenant admins and configuration admins, newest first, kept 30 days. A rule whose \
                   condition the ticket does not meet does not run and is not listed.",
    params(
        ("id" = Uuid, Path, description = "Id of the configuration"),
        RunParams,
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    responses(
        (status = 200, description = "A page of runs", body = RunPage),
        (status = 400, description = "Invalid `limit`, `cursor`, `automation` or `status`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such configuration in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn runs(
    mut tx: TenantTx,
    accept: AcceptLanguage,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(params): ApiQuery<RunParams>,
) -> Result<Response, Problem> {
    require_config_admin(&tx)?;
    let (limit, after) = PageParams {
        limit: params.limit,
        cursor: params.cursor,
    }
    .resolve()?;
    stage_of(&mut tx, id).await?;
    let filter = repo::RunFilter {
        rule: params.automation,
        status: params.status.map(Status::from),
    };
    let page = repo::runs(&mut tx, id, filter, after, limit).await?;
    let sight = Sight::of(&mut tx).await?;
    let language = Language::of(&tx, &accept);
    tx.commit().await?;
    let items = page
        .items
        .into_iter()
        .map(|run| {
            let shown = run.project_id.is_some_and(|project| sight.sees(project));
            let (actions, failure) = outcome_views(&language, run.outcome, shown)?;
            Ok(RunView {
                id: run.id,
                automation_id: run.item_id,
                automation_name: language.label(&run.rule_name),
                trigger: trigger_kind(run.trigger_kind),
                issue_key: shown.then_some(run.issue_key),
                status: run.status.into(),
                actions,
                failure,
                created_at: run.created_at,
            })
        })
        .collect::<Result<_, Problem>>()?;
    let mut response = ApiJson(RunPage {
        items,
        next_cursor: page.next.map(encode_cursor),
    })
    .into_response();
    language.headers(&mut response);
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_body_reads_as_the_stored_form_and_back() {
        let json = json!({"kind": "notify", "message": "Look", "recipients": {
            "recipientKinds": ["watchers"], "roleIds": [], "groupIds": [], "accountIds": []}});
        let body: ActionBody = serde_json::from_value(json.clone()).unwrap();
        let doc: ActionDoc = converted(body).unwrap();
        let back: ActionBody = converted(doc).unwrap();
        assert_eq!(serde_json::to_value(back).unwrap(), json);
        assert!(serde_json::from_value::<ActionBody>(json!({"kind": "script"})).is_err());
    }

    #[test]
    fn statuses_and_triggers_keep_their_names() {
        for status in Status::ALL {
            let view = StatusView::from(status);
            assert_eq!(serde_json::to_value(view).unwrap(), status.as_str());
            assert_eq!(Status::from(view), status);
        }
        for kind in TriggerKind::ALL {
            assert_eq!(serde_json::to_value(trigger_kind(kind)).unwrap(), kind.as_str());
        }
    }
}
