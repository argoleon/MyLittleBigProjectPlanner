//! Rate limits of the API (specification §14 and §15, L15-US06), counted in
//! Valkey and so shared by every API instance ([`domain::api_quota`]).
//!
//! A request is counted once its credential is checked
//! ([`crate::tenant::TenantTx`]), so a made-up token never uses up someone
//! else's quota:
//!
//! - an API token or a service account's token: in its own counter, and in
//!   its tenant's (the tenant's quota, else the default);
//! - an OAuth access token: in its grant's counter, and in its tenant's;
//! - a web session: in its person's counter, never in the tenant's, so a
//!   runaway script does not lock the interface of its tenant.
//!
//! A request without a credential is counted per IP address before it is
//! served; one whose credential is refused (401), after. Portal routes keep
//! their own quota ([`crate::portal_quota`]).
//!
//! Counted answers carry `RateLimit-Limit`, `RateLimit-Remaining` and
//! `RateLimit-Reset` (seconds); a refused request gets `429
//! too_many_requests` with `Retry-After`. If Valkey cannot tell, the request
//! goes through: the quota protects, it does not gate.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use domain::api_quota::{Quota, quota};
use domain::portal_branding::portal_of_path;
use infra::uuid::Uuid;
use serde::Serialize;
use utoipa::ToSchema;

use crate::auth::{SESSION_COOKIE, client_ip_of, cookie};
use crate::extract::ApiJson;
use crate::members::require_member_admin;
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::tenant::{AppState, TenantTx};

/// OpenAPI tag of the quotas.
pub const TAG: &str = "quotas";

/// A counter of requests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Counter {
    /// An API token, of a member or of a service account.
    Token(Uuid),
    /// The authorization a member gave an OAuth application.
    Grant(Uuid),
    /// The web sessions of a person.
    User(Uuid),
    /// The token traffic of a tenant, with the quota it sets, if any.
    Tenant(Uuid, Option<i32>),
    /// Requests without a valid credential from an address.
    Address(String),
}

impl Counter {
    /// Its name in Valkey and its limit.
    fn named(&self, state: &AppState) -> (String, u32) {
        let limits = &state.api_limits;
        match self {
            Self::Token(id) => (format!("api:token:{id}"), limits.token),
            Self::Grant(id) => (format!("api:grant:{id}"), limits.token),
            Self::User(id) => (format!("api:user:{id}"), limits.user),
            Self::Tenant(id, own) => (
                format!("api:tenant:{id}"),
                limits.tenant_limit(own.map(i64::from)).0,
            ),
            Self::Address(ip) => (format!("api:address:{ip}"), limits.address),
        }
    }
}

/// Where the credential's check leaves the quota of the request, for the
/// middleware to tell it in the answer.
#[derive(Debug, Clone, Default)]
pub(crate) struct QuotaSlot(Arc<Mutex<Option<Quota>>>);

impl QuotaSlot {
    fn get(&self) -> Option<Quota> {
        self.0.lock().ok().and_then(|slot| *slot)
    }

    fn put(&self, quota: Quota) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = Some(quota);
        }
    }
}

/// Counts the request, whose credential was just checked, in `counters`:
/// 429 `too_many_requests` if it does not fit one of them. Not counted
/// outside the middleware, nor twice.
pub(crate) async fn count(parts: &Parts, state: &AppState, counters: &[Counter]) -> Result<(), Problem> {
    let Some(slot) = parts.extensions.get::<QuotaSlot>() else {
        return Ok(());
    };
    if slot.get().is_some() {
        return Ok(());
    }
    let named: Vec<(String, u32)> = counters.iter().map(|c| c.named(state)).collect();
    let Some(quota) = slide(state, &named).await else {
        return Ok(());
    };
    slot.put(quota);
    if quota.allowed {
        Ok(())
    } else {
        tracing::info!(limit = quota.limit, "API quota exceeded");
        Err(too_many(&quota))
    }
}

/// What the counters say, if Valkey answers.
async fn slide(state: &AppState, counters: &[(String, u32)]) -> Option<Quota> {
    let limiter = &state.auth.limits;
    if !limiter.is_connected() {
        return None;
    }
    match limiter.slide(counters).await {
        Ok(slide) => Some(quota(&slide.counts, slide.allowed, slide.elapsed_ms)),
        Err(error) => {
            tracing::warn!(%error, "API quota not counted");
            None
        }
    }
}

fn too_many(quota: &Quota) -> Problem {
    Problem::new(ErrorCode::TooManyRequests)
        .with_detail("too many requests; retry after the delay in Retry-After")
        .with_retry_after(Duration::from_secs(quota.reset))
}

fn set_headers(headers: &mut HeaderMap, quota: &Quota) {
    for (name, value) in [
        ("ratelimit-limit", u64::from(quota.limit)),
        ("ratelimit-remaining", u64::from(quota.remaining)),
        ("ratelimit-reset", quota.reset),
    ] {
        headers.insert(name, HeaderValue::from(value));
    }
}

/// Whether the API's quotas count requests to `path`: the API's routes,
/// apart from the portals' (they have their own quota).
fn counted(path: &str) -> bool {
    path.starts_with("/api/") && portal_of_path(path).is_none()
}

/// The middleware: counts the requests without a credential per address,
/// lets the check of the others count them ([`count`]), and tells every
/// counted answer how many requests are left.
pub async fn limit(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    if !counted(request.uri().path()) {
        return next.run(request).await;
    }
    let headers = request.headers();
    let credential = headers.contains_key(AUTHORIZATION) || cookie(headers, SESSION_COOKIE).is_some();
    let address = vec![(
        format!("api:address:{}", client_ip_of(headers, request.extensions())),
        state.api_limits.address,
    )];
    // With a credential, its check counts the request; a public route,
    // which checks none, counts it per address (`PublicTenantTx`).
    if !credential {
        let quota = slide(&state, &address).await;
        if let Some(quota) = quota.filter(|q| !q.allowed) {
            tracing::info!(limit = quota.limit, "API quota of an address exceeded");
            let mut response = too_many(&quota).into_response();
            set_headers(response.headers_mut(), &quota);
            return response;
        }
        let mut response = next.run(request).await;
        if let Some(quota) = quota {
            set_headers(response.headers_mut(), &quota);
        }
        return response;
    }
    let slot = QuotaSlot::default();
    request.extensions_mut().insert(slot.clone());
    let mut response = next.run(request).await;
    let quota = match slot.get() {
        Some(quota) => Some(quota),
        // A credential refused counts as none, after the fact.
        None if response.status() == StatusCode::UNAUTHORIZED => slide(&state, &address).await,
        None => None,
    };
    if let Some(quota) = quota {
        set_headers(response.headers_mut(), &quota);
    }
    response
}

// --- The tenant's quotas ----------------------------------------------------

/// Where a limit comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LimitSource {
    /// Set for the tenant by the platform super admin.
    Tenant,
    /// The default of the platform's configuration.
    Default,
}

/// The rate limits of the API in force for the tenant, in requests a minute.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ApiQuotaView {
    /// All the API and OAuth tokens of the tenant together (web sessions
    /// apart).
    #[schema(example = 6000)]
    tenant_per_minute: u32,
    tenant_source: LimitSource,
    /// Each API token, service account token or OAuth application
    /// (`API_TOKEN_RATE_LIMIT_PER_MINUTE`).
    #[schema(example = 600)]
    token_per_minute: u32,
    /// The web sessions of each person (`API_USER_RATE_LIMIT_PER_MINUTE`).
    #[schema(example = 1200)]
    user_per_minute: u32,
    /// Requests without a valid credential from one address
    /// (`API_ADDRESS_RATE_LIMIT_PER_MINUTE`).
    #[schema(example = 300)]
    address_per_minute: u32,
}

/// The attachments' storage of the tenant.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StorageQuotaView {
    /// None: unlimited.
    #[schema(example = 10_737_418_240_i64)]
    quota_bytes: Option<i64>,
    /// Size of the attachments kept (each stored file once).
    #[schema(example = 1_288_490_189_i64)]
    used_bytes: i64,
}

/// The quotas of the tenant.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TenantQuotasView {
    api: ApiQuotaView,
    storage: StorageQuotaView,
}

/// `GET /api/v1/tenant/quotas`.
#[utoipa::path(
    get,
    path = "/tenant/quotas",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "getTenantQuotas",
    summary = "Read the quotas of the tenant",
    description = "Tenant admins only: the rate limits of the API in force (the tenant's own quota, \
                   set by the platform super admin, else the default; and the limits of each token, \
                   person and address), and the storage of attachments with its quota. Answers \
                   counted by the rate limits carry `RateLimit-Limit`, `RateLimit-Remaining` and \
                   `RateLimit-Reset`; beyond a limit, 429 `too_many_requests` with `Retry-After`.",
    responses(
        (status = 200, description = "The quotas", body = TenantQuotasView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn tenant_quotas(State(state): State<AppState>, mut tx: TenantTx) -> Result<Response, Problem> {
    require_member_admin(&tx)?;
    let limits = &state.api_limits;
    let (tenant_per_minute, own) = limits.tenant_limit(tx.api_quota().map(i64::from));
    let storage = StorageQuotaView {
        quota_bytes: infra::attachments::quota(&mut tx).await?,
        used_bytes: infra::attachments::used_bytes(&mut tx).await?,
    };
    tx.commit().await?;
    Ok(ApiJson(TenantQuotasView {
        api: ApiQuotaView {
            tenant_per_minute,
            tenant_source: if own {
                LimitSource::Tenant
            } else {
                LimitSource::Default
            },
            token_per_minute: limits.token,
            user_per_minute: limits.user,
            address_per_minute: limits.address,
        },
        storage,
    })
    .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_api_routes_count_apart_from_the_portals_and_the_technical_ones() {
        assert!(counted("/api/v1/issues/PROJ-1"));
        assert!(counted("/api/oauth/token"));
        assert!(counted("/api/v1/portals/abc"), "the portals' administration");
        assert!(!counted("/api/v1/portal/support/requests"));
        assert!(!counted("/health/ready"));
        assert!(!counted("/.well-known/oauth-authorization-server"));
    }

    #[test]
    fn the_headers_tell_the_limit_what_is_left_and_when_it_resets() {
        let mut headers = HeaderMap::new();
        set_headers(
            &mut headers,
            &Quota {
                allowed: true,
                limit: 600,
                remaining: 42,
                reset: 17,
            },
        );
        assert_eq!(headers["ratelimit-limit"], "600");
        assert_eq!(headers["ratelimit-remaining"], "42");
        assert_eq!(headers["ratelimit-reset"], "17");
    }
}
