//! Service accounts of a tenant (specification §3, §14, §15, L15-US04):
//! principals that automations act as, with a tenant role, node roles
//! (granted like a member's, see [`crate::grants`]) and API tokens. Tenant
//! admins only. A service account has no password and never signs in to the
//! web interface; disabled, its tokens are refused. What it does is recorded
//! under its name, with the origin `api`.
//!
//! Its tokens follow the rules of personal tokens (expiry within the
//! tenant's maximum, scopes within its tenant role, value shown once); like
//! them, they are managed from the web front end only: a token never lists,
//! creates nor revokes tokens.

use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::account::AccountType;
use domain::service_accounts::{Details, validate};
use domain::validation::FieldError;
use infra::api_tokens::Owner;
use infra::service_accounts::{self as repo, ServiceAccount, WriteConflict};
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;

use crate::api_tokens::{CreateBody, CreatedView, OptionsView, TokenView, create_token, options_of};
use crate::auth::TenantRoleView;
use crate::etag::{etag, if_none_match, require_if_match};
use crate::extract::{ApiJson, ApiPath};
use crate::idempotency::{self, Start};
use crate::members::{TAG, require_member_admin};
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::tenant::TenantTx;

const PATH: &str = "/api/v1/tenant/service-accounts";

/// A service account of the tenant.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ServiceAccount)]
pub struct ServiceAccountView {
    id: Uuid,
    #[schema(example = "ERP sync")]
    name: String,
    #[schema(example = "Nightly import of the ERP orders")]
    description: Option<String>,
    tenant_role: TenantRoleView,
    /// Disabled: its tokens are refused.
    disabled: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    disabled_at: Option<OffsetDateTime>,
    /// Who created it, as they show now; `null` once gone.
    #[schema(example = "Claire Martin")]
    created_by_name: Option<String>,
    /// Its tokens that still work.
    #[schema(example = 1)]
    active_tokens: i64,
    /// Its last call with one of its tokens, to the minute; `null`: never.
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    last_used_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    #[schema(example = 1)]
    version: i64,
}

impl From<ServiceAccount> for ServiceAccountView {
    fn from(account: ServiceAccount) -> Self {
        Self {
            id: account.id,
            name: account.name,
            description: account.description,
            tenant_role: account.tenant_role.into(),
            disabled: account.disabled_at.is_some(),
            disabled_at: account.disabled_at,
            created_by_name: account.created_by_name,
            active_tokens: account.active_tokens,
            last_used_at: account.last_used_at,
            created_at: account.created_at,
            version: account.version,
        }
    }
}

/// `POST /tenant/service-accounts` body.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = NewServiceAccount, example = json!({
    "name": "ERP sync",
    "description": "Nightly import of the ERP orders",
    "tenantRole": "member"
}))]
pub struct CreateServiceAccountBody {
    /// 1 to 100 characters, unique in the tenant whatever the case.
    name: String,
    /// Up to 500 characters.
    #[serde(default)]
    description: Option<String>,
    /// `member` when left out.
    #[serde(default)]
    tenant_role: Option<TenantRoleView>,
}

/// `PUT /tenant/service-accounts/{id}` body.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ServiceAccountFields, example = json!({
    "name": "ERP sync",
    "description": "Nightly import of the ERP orders",
    "tenantRole": "member",
    "disabled": true
}))]
pub struct UpdateServiceAccountBody {
    name: String,
    #[serde(default)]
    description: Option<String>,
    tenant_role: TenantRoleView,
    /// Disabled: its tokens are refused until it is enabled again.
    disabled: bool,
}

fn conflict_problem(conflict: WriteConflict) -> Problem {
    match conflict {
        WriteConflict::NotFound => Problem::new(ErrorCode::NotFound),
        WriteConflict::VersionMismatch => Problem::new(ErrorCode::PreconditionFailed),
        WriteConflict::NameTaken => Problem::new(ErrorCode::ServiceAccountNameTaken)
            .with_errors(vec![FieldError::new("name", "taken")]),
    }
}

fn with_etag(mut response: Response, version: i64) -> Response {
    response
        .headers_mut()
        .insert(axum::http::header::ETAG, etag(version));
    response
}

/// The service account `id` of the tenant, else 404.
async fn found(tx: &mut TenantTx, id: Uuid) -> Result<ServiceAccount, Problem> {
    repo::find(tx, id).await?.ok_or(Problem::new(ErrorCode::NotFound))
}

/// `GET /api/v1/tenant/service-accounts`.
#[utoipa::path(
    get,
    path = "/tenant/service-accounts",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "listServiceAccounts",
    summary = "List the service accounts of the tenant",
    description = "Tenant admins only. Enabled ones first, each by name.",
    responses(
        (status = 200, description = "The service accounts", body = Vec<ServiceAccountView>),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list(mut tx: TenantTx) -> Result<ApiJson<Vec<ServiceAccountView>>, Problem> {
    require_member_admin(&tx)?;
    let accounts = repo::list(&mut tx).await?;
    tx.commit().await?;
    Ok(ApiJson(
        accounts.into_iter().map(ServiceAccountView::from).collect(),
    ))
}

/// `POST /api/v1/tenant/service-accounts`: idempotent with `Idempotency-Key`.
#[utoipa::path(
    post,
    path = "/tenant/service-accounts",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "createServiceAccount",
    summary = "Create a service account",
    description = "Tenant admins only. Enabled, without node roles nor tokens: grant it roles on \
                   nodes like a member, then create its tokens.",
    params(
        ("Idempotency-Key" = Option<String>, Header, description = "Unique key of this creation, 1 to 255 visible ASCII characters"),
    ),
    request_body = CreateServiceAccountBody,
    responses(
        (status = 201, description = "Created", body = ServiceAccountView, headers(
            ("ETag" = String, description = "Version of the service account"),
            ("Location" = String, description = "URL of the service account"),
        )),
        (status = 400, description = "`validation_failed`: `name` `required` or `too_long`; `description` `too_long`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`service_account.name_taken`, or `idempotency_key.in_flight`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 422, description = "`Idempotency-Key` already used for another request", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiJson(body): ApiJson<CreateServiceAccountBody>,
) -> Result<Response, Problem> {
    require_member_admin(&tx)?;
    let key = match idempotency::start(&mut tx, &headers, &format!("POST {PATH}"), &body).await? {
        Start::Proceed(key) => key,
        Start::Replay(response) => return Ok(response),
    };
    let details = validate(Details {
        name: body.name,
        description: body.description,
        tenant_role: body.tenant_role.unwrap_or(TenantRoleView::Member).into(),
    })
    .map_err(Problem::validation)?;
    let actor = tx.account_id();
    let account = repo::insert(&mut tx, infra::id::new_id(), &details, actor)
        .await?
        .map_err(conflict_problem)?;
    tracing::info!(
        target: "audit", actor = %actor, service_account = %account.id,
        tenant_role = account.tenant_role.as_str(), "service account created"
    );
    let (id, version) = (account.id, account.version);
    let response = idempotency::created(
        &mut tx,
        key.as_deref(),
        &ServiceAccountView::from(account),
        format!("{PATH}/{id}"),
        version,
    )
    .await?;
    tx.commit().await?;
    Ok(response)
}

/// `GET /api/v1/tenant/service-accounts/{id}`.
#[utoipa::path(
    get,
    path = "/tenant/service-accounts/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "getServiceAccount",
    summary = "Read a service account",
    description = "Tenant admins only.",
    params(
        ("id" = Uuid, Path, description = "Id of the service account"),
        ("If-None-Match" = Option<String>, Header, description = "ETag already held: 304 if still current"),
    ),
    responses(
        (status = 200, description = "The service account", body = ServiceAccountView, headers(
            ("ETag" = String, description = "Version of the service account"),
        )),
        (status = 304, description = "Not modified since the `If-None-Match` ETag"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such service account in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn read(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Response, Problem> {
    require_member_admin(&tx)?;
    let account = found(&mut tx, id).await?;
    tx.commit().await?;
    let version = account.version;
    if if_none_match(&headers, version) {
        return Ok(with_etag(StatusCode::NOT_MODIFIED.into_response(), version));
    }
    Ok(with_etag(
        ApiJson(ServiceAccountView::from(account)).into_response(),
        version,
    ))
}

/// `PUT /api/v1/tenant/service-accounts/{id}`: requires `If-Match`.
#[utoipa::path(
    put,
    path = "/tenant/service-accounts/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "updateServiceAccount",
    summary = "Change, disable or enable a service account",
    description = "Tenant admins only. Disabled, its tokens are refused from the next call; \
                   enabled again, those not revoked nor expired work again. It stays the author \
                   of what it did. A service account is never deleted.",
    params(
        ("id" = Uuid, Path, description = "Id of the service account"),
        ("If-Match" = String, Header, description = "ETag of the version being replaced, or `*`"),
    ),
    request_body = UpdateServiceAccountBody,
    responses(
        (status = 200, description = "The service account", body = ServiceAccountView, headers(
            ("ETag" = String, description = "New version of the service account"),
        )),
        (status = 400, description = "`validation_failed`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such service account in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`service_account.name_taken`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The service account changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn update(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<UpdateServiceAccountBody>,
) -> Result<Response, Problem> {
    require_member_admin(&tx)?;
    let if_match = require_if_match(&headers)?;
    let details = validate(Details {
        name: body.name,
        description: body.description,
        tenant_role: body.tenant_role.into(),
    })
    .map_err(Problem::validation)?;
    let before = found(&mut tx, id).await?;
    let account = repo::update(&mut tx, id, if_match.versions(), &details, body.disabled)
        .await?
        .map_err(conflict_problem)?;
    let actor = tx.account_id();
    match (before.enabled(), account.enabled()) {
        (true, false) => {
            tracing::info!(target: "audit", actor = %actor, service_account = %id, "service account disabled");
        }
        (false, true) => {
            tracing::info!(target: "audit", actor = %actor, service_account = %id, "service account enabled");
        }
        _ => {}
    }
    if before.tenant_role != account.tenant_role {
        tracing::info!(
            target: "audit", actor = %actor, service_account = %id,
            from = before.tenant_role.as_str(), to = account.tenant_role.as_str(), "service account role changed"
        );
    }
    tx.commit().await?;
    let version = account.version;
    Ok(with_etag(
        ApiJson(ServiceAccountView::from(account)).into_response(),
        version,
    ))
}

/// `GET /api/v1/tenant/service-accounts/{id}/tokens`.
#[utoipa::path(
    get,
    path = "/tenant/service-accounts/{id}/tokens",
    tag = TAG,
    security(("session" = [])),
    operation_id = "listServiceAccountTokens",
    summary = "The API tokens of a service account",
    description = "Tenant admins only. Newest first; revoked tokens are left out, expired ones stay \
                   until revoked. Values are never returned.",
    params(("id" = Uuid, Path, description = "Id of the service account")),
    responses(
        (status = 200, description = "The tokens", body = Vec<TokenView>),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin; `session_required`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such service account in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn tokens(
    mut tx: TenantTx,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<ApiJson<Vec<TokenView>>, Problem> {
    require_member_admin(&tx)?;
    found(&mut tx, id).await?;
    let tokens = infra::api_tokens::list_of_service_account(&mut tx, id).await?;
    tx.commit().await?;
    let now = OffsetDateTime::now_utc();
    Ok(ApiJson(
        tokens.into_iter().map(|t| TokenView::new(t, now)).collect(),
    ))
}

/// `GET /api/v1/tenant/service-accounts/{id}/tokens/options`.
#[utoipa::path(
    get,
    path = "/tenant/service-accounts/{id}/tokens/options",
    tag = TAG,
    security(("session" = [])),
    operation_id = "getServiceAccountTokenOptions",
    summary = "What a new API token of a service account may carry",
    description = "Tenant admins only. The scopes its tenant role allows, and the range of expiry \
                   dates, in the tenant's time zone.",
    params(("id" = Uuid, Path, description = "Id of the service account")),
    responses(
        (status = 200, description = "The options", body = OptionsView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin; `session_required`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such service account in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn token_options(
    mut tx: TenantTx,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<ApiJson<OptionsView>, Problem> {
    require_member_admin(&tx)?;
    let account = found(&mut tx, id).await?;
    let options = options_of(
        &mut tx,
        Owner::ServiceAccount(id),
        AccountType::Internal,
        account.tenant_role,
    )
    .await?;
    tx.commit().await?;
    Ok(ApiJson(options))
}

/// `POST /api/v1/tenant/service-accounts/{id}/tokens`.
#[utoipa::path(
    post,
    path = "/tenant/service-accounts/{id}/tokens",
    tag = TAG,
    security(("session" = [])),
    operation_id = "createServiceAccountToken",
    summary = "Create an API token of a service account",
    description = "Tenant admins only. Returns the token's value this once: only a hash of it is \
                   kept. The token acts as the service account, with its roles narrowed to the \
                   token's scopes, until the end of its last day in the tenant's time zone. Not \
                   idempotent: replaying creates another token.",
    params(("id" = Uuid, Path, description = "Id of the service account")),
    request_body = CreateBody,
    responses(
        (status = 201, description = "Created, with its value", body = CreatedView),
        (status = 400, description = "`validation_failed`: `name` required or too long; `scopes` \
                                      required or `not_entitled` (beyond its tenant role); \
                                      `expiresOn` `in_past` or `too_far`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin; `csrf.invalid`; `session_required`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such service account in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`service_account.disabled`; `api_token.limit`: 50 active tokens", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create_service_token(
    mut tx: TenantTx,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<CreateBody>,
) -> Result<Response, Problem> {
    require_member_admin(&tx)?;
    let account = found(&mut tx, id).await?;
    if !account.enabled() {
        return Err(Problem::new(ErrorCode::ServiceAccountDisabled));
    }
    create_token(
        tx,
        Owner::ServiceAccount(id),
        AccountType::Internal,
        account.tenant_role,
        body,
    )
    .await
}

/// `DELETE /api/v1/tenant/service-accounts/{id}/tokens/{tokenId}`.
#[utoipa::path(
    delete,
    path = "/tenant/service-accounts/{id}/tokens/{tokenId}",
    tag = TAG,
    security(("session" = [])),
    operation_id = "revokeServiceAccountToken",
    summary = "Revoke an API token of a service account",
    description = "Tenant admins only. The token is refused from its next call on.",
    params(
        ("id" = Uuid, Path, description = "Id of the service account"),
        ("tokenId" = Uuid, Path, description = "The token"),
    ),
    responses(
        (status = 204, description = "Revoked"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin; `csrf.invalid`; `session_required`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such token of this service account, or already revoked", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn revoke_service_token(
    mut tx: TenantTx,
    ApiPath((id, token)): ApiPath<(Uuid, Uuid)>,
) -> Result<StatusCode, Problem> {
    require_member_admin(&tx)?;
    if !infra::api_tokens::revoke_of_service_account(&mut tx, id, token).await? {
        return Err(Problem::new(ErrorCode::NotFound));
    }
    let actor = tx.account_id();
    tx.commit().await?;
    tracing::info!(
        target: "audit", actor = %actor, service_account = %id, api_token = %token,
        "service account token revoked"
    );
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflicts_become_stable_problems() {
        let cases = [
            (WriteConflict::NotFound, 404, "not_found"),
            (WriteConflict::VersionMismatch, 412, "precondition_failed"),
            (WriteConflict::NameTaken, 409, "service_account.name_taken"),
        ];
        for (conflict, status, code) in cases {
            let problem = conflict_problem(conflict);
            assert_eq!(
                (problem.code.status().as_u16(), problem.code.as_str()),
                (status, code),
                "{conflict:?}"
            );
        }
    }

    #[test]
    fn a_new_service_account_is_a_member_unless_told_otherwise() {
        let body: CreateServiceAccountBody =
            serde_json::from_value(serde_json::json!({"name": "ERP"})).unwrap();
        assert_eq!(body.tenant_role, None);
        assert!(
            serde_json::from_value::<CreateServiceAccountBody>(
                serde_json::json!({"name": "ERP", "password": "x"})
            )
            .is_err()
        );
    }

    #[test]
    fn the_view_says_whether_it_is_disabled() {
        let now = OffsetDateTime::now_utc();
        let account = ServiceAccount {
            id: Uuid::from_u128(1),
            name: "ERP".to_owned(),
            description: None,
            tenant_role: domain::account::TenantRole::ConfigurationAdmin,
            disabled_at: Some(now),
            created_by: None,
            created_by_name: None,
            active_tokens: 2,
            last_used_at: None,
            created_at: now,
            version: 3,
        };
        let json = serde_json::to_value(ServiceAccountView::from(account)).unwrap();
        assert_eq!(json["disabled"], true);
        assert_eq!(json["tenantRole"], "configuration_admin");
        assert_eq!(json["activeTokens"], 2);
    }
}
