//! Quotas of request portals (specification §11, L13-US07): every request
//! to a portal's routes (`/api/v1/portal/<slug>/…`) counts, in Valkey, in
//! the portal's counter and in the counter of all the tenant's portals,
//! apart from the application's: a support spike answers 429 on the portal
//! while internal users carry on. It first counts for the address it comes
//! from, on every portal: one visitor over that limit is refused before
//! using up the portal's for the others. Windows are aligned on the minute; the
//! limits come from the portal, else the configuration
//! ([`domain::portal_branding::limits`]).
//!
//! Every answer of a portal's route carries `RateLimit-Limit`,
//! `RateLimit-Remaining` and `RateLimit-Reset` (seconds), of the counter
//! with the fewest requests left; a refused request gets `429
//! too_many_requests` with `Retry-After`. If Valkey or PostgreSQL cannot
//! tell, the request goes through: the quota protects, it does not gate.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::extract::{Request, State};
use axum::http::header::HOST;
use axum::http::{HeaderMap, HeaderValue};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use domain::portal_branding::{
    QUOTA_WINDOW_SECS, Quota, address_quota, limits, portal_of_path, quota, tightest, window_of,
};
use domain::tenancy::tenant_slug_from_host;
use infra::uuid::Uuid;

use crate::auth::client_ip_of;
use crate::problem::{ErrorCode, Problem};
use crate::tenant::AppState;

/// How long a portal's limit is kept: a change applies within that time.
const CACHE_TTL: Duration = Duration::from_secs(30);
/// Beyond this many portals, the cache starts afresh.
const CACHE_MAX: usize = 10_000;

/// What the unknown portals of a tenant count and are cached as together:
/// not a valid slug, so never a portal's.
const UNKNOWN: &str = "-";

/// What a tenant's host and a portal's slug stand for: the tenant, if it
/// exists, and its portal, if it exists, with the limit it sets.
type Found = Option<(Uuid, Option<Option<u32>>)>;

/// The limits of portals, as last read from the database.
#[derive(Debug, Default)]
pub struct LimitCache {
    entries: Mutex<HashMap<(String, String), (Instant, Found)>>,
}

impl LimitCache {
    fn get(&self, key: &(String, String)) -> Option<Found> {
        let entries = self.entries.lock().ok()?;
        entries
            .get(key)
            .filter(|(at, _)| at.elapsed() < CACHE_TTL)
            .map(|(_, found)| *found)
    }

    fn put(&self, key: (String, String), found: Found) {
        if let Ok(mut entries) = self.entries.lock() {
            if entries.len() >= CACHE_MAX {
                entries.retain(|_, (at, _)| at.elapsed() < CACHE_TTL);
            }
            if entries.len() >= CACHE_MAX {
                entries.clear();
            }
            entries.insert(key, (Instant::now(), found));
        }
    }
}

/// The tenant of `tenant_slug` and its portal `slug`.
async fn find(state: &AppState, tenant_slug: &str, slug: &str) -> Result<Found, Problem> {
    let slug = if domain::portals::is_valid_slug(slug) {
        slug
    } else {
        UNKNOWN
    };
    let key = (tenant_slug.to_owned(), slug.to_owned());
    if let Some(found) = state.portal_limits.get(&key) {
        return Ok(found);
    }
    let mut tx = state.pool.begin().await?;
    let found = match infra::db::resolve_tenant(&mut tx, tenant_slug).await? {
        None => None,
        Some(tenant) => {
            infra::db::set_tenant(&mut tx, tenant.id).await?;
            let portal = if slug == UNKNOWN {
                None
            } else {
                infra::portals::rate_limit_of(&mut tx, slug).await?
            };
            Some((
                tenant.id,
                portal.map(|own| own.and_then(|l| u32::try_from(l).ok())),
            ))
        }
    };
    tx.rollback().await?;
    state.portal_limits.put(key, found);
    Ok(found)
}

/// The current window, the seconds left in it, and how long its counters
/// are kept: a little past the window, which their keys name.
fn window() -> (u64, u64, Duration) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (window, reset) = window_of(now);
    (window, reset, Duration::from_secs(QUOTA_WINDOW_SECS + 5))
}

/// Counts the request in the counter of the address it comes from.
async fn count_address(state: &AppState, address: &str) -> Result<Quota, Problem> {
    let (window, reset, ttl) = window();
    let count = state
        .auth
        .limits
        .hit(&format!("portal-address:{address}:{window}"), ttl)
        .await?;
    Ok(address_quota(count, state.portal_quota.address, reset))
}

/// Counts the request in the portal's and the tenant's counters of the
/// current window; what they say. The unknown portals of a tenant share a
/// counter.
async fn count(
    state: &AppState,
    tenant: Uuid,
    slug: &str,
    portal: Option<Option<u32>>,
) -> Result<Quota, Problem> {
    let (window, reset, ttl) = window();
    let slug = if portal.is_some() { slug } else { UNKNOWN };
    let limiter = &state.auth.limits;
    let portal_count = limiter
        .hit(&format!("portal:{tenant}:{slug}:{window}"), ttl)
        .await?;
    let tenant_count = limiter
        .hit(&format!("portal-tenant:{tenant}:{window}"), ttl)
        .await?;
    Ok(quota(
        portal_count,
        tenant_count,
        limits(portal.flatten(), state.portal_quota),
        reset,
    ))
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

/// The answer to a request over `quota`.
fn too_many(quota: &Quota) -> Response {
    let mut response = Problem::new(ErrorCode::TooManyRequests)
        .with_detail("too many requests to this portal; retry after the delay in Retry-After")
        .with_retry_after(Duration::from_secs(quota.reset))
        .into_response();
    set_headers(response.headers_mut(), quota);
    response
}

/// The middleware: counts the requests to a portal's routes, refuses those
/// over a limit, and tells every answer how many are left.
pub async fn limit(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let Some(slug) = portal_of_path(request.uri().path()).map(str::to_owned) else {
        return next.run(request).await;
    };
    let host = request
        .headers()
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .or_else(|| request.uri().authority().map(axum::http::uri::Authority::as_str));
    let Ok(tenant_slug) = tenant_slug_from_host(&state.tenancy, host) else {
        return next.run(request).await;
    };
    let address = client_ip_of(request.headers(), request.extensions());
    let of_address = match count_address(&state, &address).await {
        Ok(quota) if !quota.allowed => {
            tracing::info!(limit = quota.limit, "portal quota of an address exceeded");
            return too_many(&quota);
        }
        Ok(quota) => Some(quota),
        Err(problem) => {
            tracing::warn!(code = ?problem.code, "portal quota of an address not counted");
            None
        }
    };
    let quota = match find(&state, &tenant_slug, &slug).await {
        // An unknown tenant: its routes answer so.
        Ok(None) => return next.run(request).await,
        Ok(Some((tenant, portal))) => count(&state, tenant, &slug, portal).await,
        Err(problem) => Err(problem),
    };
    let quota = match quota {
        Ok(quota) => quota,
        Err(problem) => {
            tracing::warn!(code = ?problem.code, "portal quota not counted");
            return next.run(request).await;
        }
    };
    if !quota.allowed {
        tracing::info!(portal = %slug, limit = quota.limit, "portal quota exceeded");
        return too_many(&quota);
    }
    let quota = of_address.map_or(quota, |address| tightest(address, quota));
    let mut response = next.run(request).await;
    set_headers(response.headers_mut(), &quota);
    response
}
