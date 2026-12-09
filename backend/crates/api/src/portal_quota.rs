//! Quotas of request portals (specification §11, L13-US07): every request
//! to a portal's routes (`/api/v1/portal/<slug>/…`) counts, in Valkey, in
//! the portal's counter and in the counter of all the tenant's portals,
//! apart from the application's: a support spike answers 429 on the portal
//! while internal users carry on. Windows are aligned on the minute; the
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
use domain::portal_branding::{QUOTA_WINDOW_SECS, Quota, limits, portal_of_path, quota, window_of};
use domain::tenancy::tenant_slug_from_host;
use infra::uuid::Uuid;

use crate::problem::{ErrorCode, Problem};
use crate::tenant::AppState;

/// How long a portal's limit is kept: a change applies within that time.
const CACHE_TTL: Duration = Duration::from_secs(30);
/// Beyond this many portals, the cache starts afresh.
const CACHE_MAX: usize = 10_000;

/// What a tenant's host and a portal's slug stand for: the tenant, if it
/// exists, and the limit the portal sets, if it exists and sets one.
type Found = Option<(Uuid, Option<u32>)>;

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
                entries.clear();
            }
            entries.insert(key, (Instant::now(), found));
        }
    }
}

/// The tenant of `tenant_slug` and the limit its portal `slug` sets.
async fn find(state: &AppState, tenant_slug: &str, slug: &str) -> Result<Found, Problem> {
    let key = (tenant_slug.to_owned(), slug.to_owned());
    if let Some(found) = state.portal_limits.get(&key) {
        return Ok(found);
    }
    let mut tx = state.pool.begin().await?;
    let found = match infra::db::resolve_tenant(&mut tx, tenant_slug).await? {
        None => None,
        Some(tenant) => {
            infra::db::set_tenant(&mut tx, tenant.id).await?;
            let own = if domain::portals::is_valid_slug(slug) {
                infra::portals::rate_limit_of(&mut tx, slug).await?.flatten()
            } else {
                None
            };
            Some((tenant.id, own.and_then(|l| u32::try_from(l).ok())))
        }
    };
    tx.rollback().await?;
    state.portal_limits.put(key, found);
    Ok(found)
}

/// Counts the request in the portal's and the tenant's counters of the
/// current window; what they say.
async fn count(state: &AppState, tenant: Uuid, slug: &str, own: Option<u32>) -> Result<Quota, Problem> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (window, reset) = window_of(now);
    // Kept a little past the window, which the key names.
    let ttl = Duration::from_secs(QUOTA_WINDOW_SECS + 5);
    // An unknown slug still counts, in a counter of its own kind.
    let portal = if domain::portals::is_valid_slug(slug) {
        slug
    } else {
        "-"
    };
    let limiter = &state.auth.limits;
    let portal_count = limiter
        .hit(&format!("portal:{tenant}:{portal}:{window}"), ttl)
        .await?;
    let tenant_count = limiter
        .hit(&format!("portal-tenant:{tenant}:{window}"), ttl)
        .await?;
    Ok(quota(
        portal_count,
        tenant_count,
        limits(own, state.portal_quota),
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
    let quota = match find(&state, &tenant_slug, &slug).await {
        // An unknown tenant: its routes answer so.
        Ok(None) => return next.run(request).await,
        Ok(Some((tenant, own))) => count(&state, tenant, &slug, own).await,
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
        let mut response = Problem::new(ErrorCode::TooManyRequests)
            .with_detail("too many requests to this portal; retry after the delay in Retry-After")
            .with_retry_after(Duration::from_secs(quota.reset))
            .into_response();
        set_headers(response.headers_mut(), &quota);
        return response;
    }
    let mut response = next.run(request).await;
    set_headers(response.headers_mut(), &quota);
    response
}
