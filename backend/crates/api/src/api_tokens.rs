//! Personal API tokens of the signed-in member (specification §15,
//! L15-US01): scripts send one as `Authorization: Bearer <value>` instead of
//! a session, in its tenant only, with its owner's permissions narrowed to
//! its scopes ([`crate::scopes`]). Rules in `domain::api_tokens`.
//!
//! These endpoints are for the web front end only: a token neither lists,
//! creates nor revokes tokens. The list shows the account's tokens of every
//! tenant, as its sessions; a token is created in the tenant of the request.

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use domain::account::{AccountType, TenantRole};
use domain::api_tokens::{MAX_ACTIVE_TOKENS, NewToken, Scope, validate_new};
use domain::validation::FieldError;
use infra::api_tokens::{MyToken, Owner};
use infra::capacity::local_date;
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use utoipa::ToSchema;

use crate::extract::{ApiJson, ApiPath};
use crate::me::TAG;
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::tenant::TenantTx;

/// A scope of the API: what a token may do. A write scope also gives the
/// read scope of its family; `admin` gives tenant administration only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = ApiScope)]
pub enum ScopeView {
    /// Tickets, comments, attachments, links, history, search, saved
    /// filters, boards, sprints, versions, exports.
    #[serde(rename = "tickets:read")]
    TicketsRead,
    #[serde(rename = "tickets:write")]
    TicketsWrite,
    /// Portfolios, programs, projects and their aggregates.
    #[serde(rename = "projects:read")]
    ProjectsRead,
    #[serde(rename = "projects:write")]
    ProjectsWrite,
    /// Resources, teams, calendars, capacities, absences, assignments,
    /// load, recurring series, the Gantt chart.
    #[serde(rename = "workload:read")]
    WorkloadRead,
    #[serde(rename = "workload:write")]
    WorkloadWrite,
    /// Time entries.
    #[serde(rename = "time:read")]
    TimeRead,
    #[serde(rename = "time:write")]
    TimeWrite,
    /// Dashboards and their gadgets.
    #[serde(rename = "dashboards:read")]
    DashboardsRead,
    #[serde(rename = "dashboards:write")]
    DashboardsWrite,
    /// Notifications, their preferences, watching tickets.
    #[serde(rename = "notifications:read")]
    NotificationsRead,
    #[serde(rename = "notifications:write")]
    NotificationsWrite,
    /// Tenant administration: members, groups, roles, access grants, project
    /// configurations, portals, authentication policy. Tenant and
    /// configuration admins only.
    #[serde(rename = "admin")]
    Admin,
}

impl From<ScopeView> for Scope {
    fn from(view: ScopeView) -> Self {
        match view {
            ScopeView::TicketsRead => Self::TicketsRead,
            ScopeView::TicketsWrite => Self::TicketsWrite,
            ScopeView::ProjectsRead => Self::ProjectsRead,
            ScopeView::ProjectsWrite => Self::ProjectsWrite,
            ScopeView::WorkloadRead => Self::WorkloadRead,
            ScopeView::WorkloadWrite => Self::WorkloadWrite,
            ScopeView::TimeRead => Self::TimeRead,
            ScopeView::TimeWrite => Self::TimeWrite,
            ScopeView::DashboardsRead => Self::DashboardsRead,
            ScopeView::DashboardsWrite => Self::DashboardsWrite,
            ScopeView::NotificationsRead => Self::NotificationsRead,
            ScopeView::NotificationsWrite => Self::NotificationsWrite,
            ScopeView::Admin => Self::Admin,
        }
    }
}

impl From<Scope> for ScopeView {
    fn from(scope: Scope) -> Self {
        match scope {
            Scope::TicketsRead => Self::TicketsRead,
            Scope::TicketsWrite => Self::TicketsWrite,
            Scope::ProjectsRead => Self::ProjectsRead,
            Scope::ProjectsWrite => Self::ProjectsWrite,
            Scope::WorkloadRead => Self::WorkloadRead,
            Scope::WorkloadWrite => Self::WorkloadWrite,
            Scope::TimeRead => Self::TimeRead,
            Scope::TimeWrite => Self::TimeWrite,
            Scope::DashboardsRead => Self::DashboardsRead,
            Scope::DashboardsWrite => Self::DashboardsWrite,
            Scope::NotificationsRead => Self::NotificationsRead,
            Scope::NotificationsWrite => Self::NotificationsWrite,
            Scope::Admin => Self::Admin,
        }
    }
}

/// A token of the signed-in account. Its value is never shown again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ApiToken)]
pub struct TokenView {
    id: Uuid,
    /// The tenant it works in, only.
    tenant_id: Uuid,
    #[schema(example = "acme")]
    tenant_slug: String,
    #[schema(example = "Acme Industrie")]
    tenant_name: String,
    #[schema(example = "ERP sync")]
    name: String,
    scopes: Vec<ScopeView>,
    /// Last day it works, in its owner's time zone at creation.
    #[schema(value_type = String, format = Date, example = "2027-03-31")]
    expires_on: Date,
    /// The end of that day: refused from then on.
    #[serde(with = "time::serde::rfc3339")]
    expires_at: OffsetDateTime,
    /// Expired: kept in the list until revoked.
    expired: bool,
    /// Last call made with it, to the minute; `null`: never used.
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    last_used_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
}

impl TokenView {
    pub(crate) fn new(token: MyToken, now: OffsetDateTime) -> Self {
        Self {
            id: token.id,
            tenant_id: token.tenant_id,
            tenant_slug: token.tenant_slug,
            tenant_name: token.tenant_name,
            name: token.name,
            scopes: token.scopes.into_iter().map(ScopeView::from).collect(),
            expires_on: token.expires_on,
            expired: token.expires_at <= now,
            expires_at: token.expires_at,
            last_used_at: token.last_used_at,
            created_at: token.created_at,
        }
    }
}

/// A token just created, with its value: shown this once.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = CreatedApiToken)]
pub struct CreatedView {
    token: TokenView,
    /// Send it as `Authorization: Bearer <value>`. Never shown again: only
    /// a hash of it is kept.
    #[schema(example = "mlbpp_pat_Q2xhdWRlLW1scHBfX2V4YW1wbGVfc2VjcmV0X3ZhbHVlX29ubHk")]
    value: String,
}

/// `POST /me/api-tokens` body.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ApiTokenInput, example = json!({
    "name": "ERP sync",
    "scopes": ["tickets:read", "time:write"],
    "expiresOn": "2027-03-31"
}))]
pub struct CreateBody {
    /// 1 to 100 characters.
    name: String,
    /// At least one; `admin` for tenant and configuration admins only.
    scopes: Vec<ScopeView>,
    /// Last day it works, in the member's time zone: from today to the
    /// tenant's maximum lifetime ahead (`maxLifetimeDays` of the options).
    #[schema(value_type = String, format = Date)]
    expires_on: Date,
}

/// What the signed-in member may put on a new token of this tenant.
#[derive(Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ApiTokenOptions)]
pub struct OptionsView {
    /// The scopes the member may choose.
    scopes: Vec<ScopeView>,
    /// The tenant's longest lifetime, in days.
    #[schema(example = 365)]
    max_lifetime_days: i32,
    /// Today in the member's time zone: the earliest expiry.
    #[schema(value_type = String, format = Date)]
    today: Date,
    /// The latest expiry.
    #[schema(value_type = String, format = Date)]
    latest_expiry: Date,
}

/// `GET /api/v1/me/api-tokens`.
#[utoipa::path(
    get,
    path = "/me/api-tokens",
    tag = TAG,
    operation_id = "listMyApiTokens",
    summary = "The API tokens of the signed-in account",
    description = "In every tenant of the account (of this tenant only when signed in through its \
                   identity provider), newest first; revoked tokens are left out, \
                   expired ones stay until revoked. Values are never returned.",
    security(("session" = [])),
    responses(
        (status = 200, description = "The tokens", body = Vec<TokenView>),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: an external account; `session_required`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list(mut tx: TenantTx) -> Result<ApiJson<Vec<TokenView>>, Problem> {
    let mut tokens = infra::api_tokens::list_mine(&mut tx).await?;
    if let Some(tenant) = tx.confined_to() {
        tokens.retain(|t| t.tenant_id == tenant);
    }
    tx.commit().await?;
    let now = OffsetDateTime::now_utc();
    Ok(ApiJson(
        tokens.into_iter().map(|t| TokenView::new(t, now)).collect(),
    ))
}

/// `GET /api/v1/me/api-tokens/options`.
#[utoipa::path(
    get,
    path = "/me/api-tokens/options",
    tag = TAG,
    operation_id = "getMyApiTokenOptions",
    summary = "What a new API token of this tenant may carry",
    description = "The scopes the signed-in member may choose, and the range of expiry dates.",
    security(("session" = [])),
    responses(
        (status = 200, description = "The options", body = OptionsView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: an external account; `session_required`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn options(mut tx: TenantTx) -> Result<ApiJson<OptionsView>, Problem> {
    let (account_type, role) = (tx.member().account_type, tx.member().tenant_role);
    let owner = Owner::Account(tx.account_id());
    let options = options_of(&mut tx, owner, account_type, role).await?;
    tx.commit().await?;
    Ok(ApiJson(options))
}

/// What a new token of `owner`, of this type and role, may carry in the
/// tenant of `tx`.
pub(crate) async fn options_of(
    tx: &mut TenantTx,
    owner: Owner,
    account_type: AccountType,
    role: TenantRole,
) -> Result<OptionsView, Problem> {
    let max_lifetime_days = infra::auth_policy::get(tx)
        .await?
        .settings
        .api_token_max_lifetime_days;
    // A service account has no time zone: the tenant's.
    let today = infra::time_entries::today_of(tx, owner.id()).await?;
    Ok(OptionsView {
        scopes: Scope::ALL
            .into_iter()
            .filter(|scope| scope.entitled(account_type, role))
            .map(ScopeView::from)
            .collect(),
        max_lifetime_days,
        today,
        latest_expiry: today.saturating_add(time::Duration::days(i64::from(max_lifetime_days))),
    })
}

/// `POST /api/v1/me/api-tokens`.
#[utoipa::path(
    post,
    path = "/me/api-tokens",
    tag = TAG,
    operation_id = "createMyApiToken",
    summary = "Create an API token in this tenant",
    description = "Returns the token's value this once: only a hash of it is kept. The token \
                   works in this tenant only, with the member's permissions narrowed to its \
                   scopes, until the end of its last day. Not idempotent: replaying creates \
                   another token.",
    security(("session" = [])),
    request_body = CreateBody,
    responses(
        (status = 201, description = "Created, with its value", body = CreatedView),
        (status = 400, description = "`validation_failed`: `name` required or too long; `scopes` \
                                      required or `not_entitled`; `expiresOn` `in_past` or `too_far`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: an external account; `csrf.invalid`; `session_required`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`api_token.limit`: 50 active tokens in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create(tx: TenantTx, ApiJson(body): ApiJson<CreateBody>) -> Result<Response, Problem> {
    let (account_type, role) = (tx.member().account_type, tx.member().tenant_role);
    let owner = Owner::Account(tx.account_id());
    create_token(tx, owner, account_type, role, body).await
}

/// Creates the token `body` of `owner`, of this type and role, in the
/// tenant of `tx`, and commits: 201 with its value, never cached.
pub(crate) async fn create_token(
    mut tx: TenantTx,
    owner: Owner,
    account_type: AccountType,
    role: TenantRole,
    body: CreateBody,
) -> Result<Response, Problem> {
    let actor = tx.account_id();
    let max_lifetime_days = infra::auth_policy::get(&mut tx)
        .await?
        .settings
        .api_token_max_lifetime_days;
    let today = infra::time_entries::today_of(&mut tx, owner.id()).await?;
    let (Some(today), Some(expires_on)) = (local_date(today), local_date(body.expires_on)) else {
        return Err(Problem::validation(vec![FieldError::new("expiresOn", "in_past")]));
    };
    let token = validate_new(
        NewToken {
            name: body.name,
            scopes: body.scopes.into_iter().map(Scope::from).collect(),
            expires_on,
        },
        account_type,
        role,
        today,
        max_lifetime_days,
    )
    .map_err(Problem::validation)?;
    infra::api_tokens::lock_owner(&mut tx, owner).await?;
    let active = infra::api_tokens::count_active(&mut tx, owner).await?;
    if usize::try_from(active).unwrap_or(usize::MAX) >= MAX_ACTIVE_TOKENS {
        return Err(Problem::new(ErrorCode::ApiTokenLimit));
    }
    let (created, value) = infra::api_tokens::create(&mut tx, owner, &token).await?;
    tx.commit().await?;
    match owner {
        Owner::Account(account) => {
            tracing::info!(account = %account, api_token = %created.id, "API token created");
        }
        Owner::ServiceAccount(service_account) => tracing::info!(
            target: "audit", actor = %actor, service_account = %service_account,
            api_token = %created.id, "service account token created"
        ),
    }
    let mut response = (
        StatusCode::CREATED,
        ApiJson(CreatedView {
            token: TokenView::new(created, OffsetDateTime::now_utc()),
            value,
        }),
    )
        .into_response();
    // The value must not be kept by any cache.
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    Ok(response)
}

/// `DELETE /api/v1/me/api-tokens/{id}`.
#[utoipa::path(
    delete,
    path = "/me/api-tokens/{id}",
    tag = TAG,
    operation_id = "revokeMyApiToken",
    summary = "Revoke an API token of the signed-in account",
    description = "In any tenant of the account. The token is refused from its next call on.",
    security(("session" = [])),
    params(("id" = Uuid, Path, description = "The token")),
    responses(
        (status = 204, description = "Revoked"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: an external account; `csrf.invalid`; `session_required`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such token of this account, or already revoked", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn revoke(mut tx: TenantTx, ApiPath(id): ApiPath<Uuid>) -> Result<StatusCode, Problem> {
    if let Some(tenant) = tx.confined_to() {
        let tokens = infra::api_tokens::list_mine(&mut tx).await?;
        if !tokens.iter().any(|t| t.id == id && t.tenant_id == tenant) {
            return Err(Problem::new(ErrorCode::NotFound));
        }
    }
    if !infra::api_tokens::revoke_mine(&mut tx, id).await? {
        return Err(Problem::new(ErrorCode::NotFound));
    }
    tx.commit().await?;
    tracing::info!(api_token = %id, "API token revoked");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_views_match_the_catalog_codes() {
        for scope in Scope::ALL {
            let view = ScopeView::from(scope);
            assert_eq!(Scope::from(view), scope);
            assert_eq!(serde_json::to_value(view).unwrap(), scope.as_str());
        }
    }
}
