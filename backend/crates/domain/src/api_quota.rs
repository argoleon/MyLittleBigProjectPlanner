//! Rate limits of the API (specification §14 and §15, L15-US06): how many
//! requests a minute each counter allows, and what its counts say.
//!
//! Each counter is a **sliding window** of one minute, estimated from two
//! fixed windows aligned on the minute: the requests of the previous window
//! weigh as much as the part of it still inside the last minute. A request
//! fits if that estimate, with it, stays within the limit. Counters:
//!
//! - every API token, service account token and OAuth grant (`token`);
//! - the web sessions of each person (`user`);
//! - all the token traffic of a tenant (`tenant`: the tenant's quota, else
//!   the default), apart from the web sessions;
//! - the requests without a valid credential, per IP address (`address`).
//!
//! Portals keep their own quota ([`crate::portal_branding`]).

use crate::tenant::MAX_API_RATE_PER_MINUTE;

/// The length of a window, in milliseconds.
pub const WINDOW_MS: u64 = 60_000;

/// Default requests a minute of one API token or OAuth grant
/// (`API_TOKEN_RATE_LIMIT_PER_MINUTE`).
pub const DEFAULT_TOKEN_LIMIT: u32 = 600;
/// Default requests a minute of one person's web sessions
/// (`API_USER_RATE_LIMIT_PER_MINUTE`).
pub const DEFAULT_USER_LIMIT: u32 = 1_200;
/// Default requests a minute without a valid credential from one address
/// (`API_ADDRESS_RATE_LIMIT_PER_MINUTE`).
pub const DEFAULT_ADDRESS_LIMIT: u32 = 300;
/// Default requests a minute of all the tokens of a tenant that sets no
/// quota (`API_TENANT_RATE_LIMIT_PER_MINUTE`).
pub const DEFAULT_TENANT_LIMIT: u32 = 6_000;

/// Whether `limit` requests a minute is a limit the configuration may set.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub const fn valid_limit(limit: u32) -> bool {
    limit >= 1 && limit <= MAX_API_RATE_PER_MINUTE as u32
}

/// The limits the configuration sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApiLimits {
    pub token: u32,
    pub user: u32,
    pub address: u32,
    /// Of a tenant that sets no quota of its own.
    pub tenant: u32,
}

impl Default for ApiLimits {
    fn default() -> Self {
        Self {
            token: DEFAULT_TOKEN_LIMIT,
            user: DEFAULT_USER_LIMIT,
            address: DEFAULT_ADDRESS_LIMIT,
            tenant: DEFAULT_TENANT_LIMIT,
        }
    }
}

impl ApiLimits {
    /// The quota of a tenant setting `own` requests a minute (none: the
    /// default), and whether it is the tenant's own.
    pub fn tenant_limit(&self, own: Option<i64>) -> (u32, bool) {
        match own
            .and_then(|l| u32::try_from(l).ok())
            .filter(|l| valid_limit(*l))
        {
            Some(own) => (own, true),
            None => (self.tenant, false),
        }
    }
}

/// What a counter holds: its limit, and its requests in the previous and
/// the current window (the request being counted included, if it fits).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Count {
    pub limit: u32,
    pub previous: u32,
    pub current: u32,
}

/// The weight of the previous window `elapsed_ms` into the current one.
const fn previous_weight(elapsed_ms: u64) -> u64 {
    WINDOW_MS.saturating_sub(elapsed_ms)
}

/// Whether one more request fits a counter holding `previous` and `current`
/// requests, `elapsed_ms` into the current window: the estimate of the last
/// minute, that request included, stays within `limit`. Computed in
/// milliseconds × requests, without rounding; the Valkey script tests the
/// same.
pub const fn fits(previous: u32, current: u32, elapsed_ms: u64, limit: u32) -> bool {
    (previous as u64) * previous_weight(elapsed_ms) + (current as u64 + 1) * WINDOW_MS
        <= (limit as u64) * WINDOW_MS
}

/// How many more requests the counter takes now (rounded down).
pub const fn remaining(count: &Count, elapsed_ms: u64) -> u32 {
    let used = (count.previous as u64) * previous_weight(elapsed_ms) + (count.current as u64) * WINDOW_MS;
    let room = ((count.limit as u64) * WINDOW_MS).saturating_sub(used) / WINDOW_MS;
    // At most the limit, which is a u32.
    #[allow(clippy::cast_possible_truncation)]
    let room = room as u32;
    room
}

/// How long, in milliseconds, before one more request fits a counter that
/// holds `count` `elapsed_ms` into the current window; 0 if it fits now.
pub const fn wait_ms(count: &Count, elapsed_ms: u64) -> u64 {
    if fits(count.previous, count.current, elapsed_ms, count.limit) {
        return 0;
    }
    let (limit, previous, current) = (count.limit as u64, count.previous as u64, count.current as u64);
    let to_end = WINDOW_MS.saturating_sub(elapsed_ms);
    if current < limit {
        // Fits in this window once the previous one weighs little enough:
        // previous × (W − t) ≤ (limit − current − 1) × W. Here previous > 0.
        // The first whole millisecond it holds: W − ⌊allowed / previous⌋.
        let allowed = (limit - current - 1) * WINDOW_MS;
        let at = WINDOW_MS.saturating_sub(allowed / previous);
        let wait = at.saturating_sub(elapsed_ms);
        return if wait == 0 { 1 } else { wait };
    }
    // Full: the next window starts with this one as its previous, and the
    // request fits once current × (W − t) ≤ (limit − 1) × W.
    let allowed = limit.saturating_sub(1) * WINDOW_MS;
    let at = WINDOW_MS.saturating_sub(allowed / current);
    to_end + at
}

/// What the counters of a request say, for its `RateLimit-*` headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quota {
    /// Served, or answered 429.
    pub allowed: bool,
    /// The limit of the counter that limits the most.
    pub limit: u32,
    pub remaining: u32,
    /// Seconds before the current window ends; once refused, before the
    /// request would fit (`Retry-After`). At least 1.
    pub reset: u64,
}

/// The quota of a request whose counters hold `counts` `elapsed_ms` into
/// the current window. Allowed: the headers tell of the counter with the
/// fewest requests left. Refused (`allowed` false, the request not counted):
/// of the counter that refuses it the longest.
pub fn quota(counts: &[Count], allowed: bool, elapsed_ms: u64) -> Quota {
    let seconds = |ms: u64| ms.div_ceil(1_000).max(1);
    if allowed {
        let tightest = counts.iter().min_by_key(|c| remaining(c, elapsed_ms));
        return Quota {
            allowed,
            limit: tightest.map_or(0, |c| c.limit),
            remaining: tightest.map_or(0, |c| remaining(c, elapsed_ms)),
            reset: seconds(WINDOW_MS.saturating_sub(elapsed_ms)),
        };
    }
    let longest = counts.iter().max_by_key(|c| wait_ms(c, elapsed_ms));
    Quota {
        allowed,
        limit: longest.map_or(0, |c| c.limit),
        remaining: 0,
        reset: seconds(longest.map_or(0, |c| wait_ms(c, elapsed_ms))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn count(limit: u32, previous: u32, current: u32) -> Count {
        Count {
            limit,
            previous,
            current,
        }
    }

    #[test]
    fn a_tenant_uses_its_own_quota_when_it_sets_a_valid_one() {
        let limits = ApiLimits::default();
        assert_eq!(limits.tenant_limit(None), (DEFAULT_TENANT_LIMIT, false));
        assert_eq!(limits.tenant_limit(Some(600)), (600, true));
        assert_eq!(limits.tenant_limit(Some(0)), (DEFAULT_TENANT_LIMIT, false));
        assert_eq!(limits.tenant_limit(Some(-3)), (DEFAULT_TENANT_LIMIT, false));
        assert_eq!(
            limits.tenant_limit(Some(MAX_API_RATE_PER_MINUTE + 1)),
            (DEFAULT_TENANT_LIMIT, false)
        );
    }

    #[test]
    fn limits_are_between_1_and_the_highest_tenant_quota() {
        assert!(!valid_limit(0));
        assert!(valid_limit(1));
        assert!(valid_limit(1_000_000));
        assert!(!valid_limit(1_000_001));
    }

    #[test]
    fn without_a_previous_window_the_limit_is_a_plain_count() {
        assert!(fits(0, 9, 0, 10));
        assert!(!fits(0, 10, 0, 10));
        assert!(fits(0, 9, 59_999, 10));
    }

    #[test]
    fn the_previous_window_weighs_what_is_left_of_it_in_the_last_minute() {
        // 10 requests in the previous window, 15 s into this one: weight 7.5.
        assert!(fits(10, 1, 15_000, 10), "7.5 + 2 = 9.5");
        assert!(!fits(10, 2, 15_000, 10), "7.5 + 3 = 10.5");
        // Half-way, the previous window counts for half.
        assert!(fits(10, 4, 30_000, 10), "5 + 5 = 10");
        assert!(!fits(10, 5, 30_000, 10), "5 + 6 = 11");
    }

    #[test]
    fn remaining_rounds_down() {
        assert_eq!(remaining(&count(10, 0, 3), 0), 7);
        assert_eq!(remaining(&count(10, 10, 2), 15_000), 0, "10 − 9.5 = 0.5");
        assert_eq!(remaining(&count(10, 10, 1), 15_000), 1, "10 − 8.5 = 1.5");
        assert_eq!(remaining(&count(10, 30, 0), 0), 0, "never below zero");
    }

    #[test]
    fn a_full_window_waits_for_the_next_one_and_for_its_own_weight_to_fall() {
        // 10 of 10 at 20 s: 40 s to the end, then 10 × (60 − t)/60 + 1 ≤ 10
        // from t = 6 s.
        assert_eq!(wait_ms(&count(10, 0, 10), 20_000), 46_000);
        // The previous window alone holds it back: 20 × (60 − t)/60 ≤ 9
        // from t = 33 s.
        assert_eq!(wait_ms(&count(10, 20, 0), 3_000), 30_000);
        assert_eq!(wait_ms(&count(10, 20, 0), 33_000), 0);
        // Fits: no wait.
        assert_eq!(wait_ms(&count(10, 0, 3), 0), 0);
    }

    #[test]
    fn the_wait_ends_on_the_first_millisecond_the_request_fits() {
        // 7 × (60 000 − t) ≤ 2 × 60 000 from t = 42 858 (42 857.1…).
        let held = count(10, 7, 7);
        assert_eq!(wait_ms(&held, 40_000), 2_858);
        assert!(!fits(7, 7, 42_857, 10));
        assert!(fits(7, 7, 42_858, 10));
        // Full: 7 × (60 000 − t) ≤ 6 × 60 000 from t = 8 572 of the next window.
        let full = count(7, 0, 7);
        assert_eq!(wait_ms(&full, 50_000), 10_000 + 8_572);
        assert!(!fits(7, 0, 8_571, 7));
        assert!(fits(7, 0, 8_572, 7));
    }

    #[test]
    fn a_limit_of_one_waits_for_the_whole_next_window() {
        assert_eq!(wait_ms(&count(1, 0, 1), 10_000), 50_000 + 60_000);
    }

    #[test]
    fn an_allowed_request_tells_of_the_counter_with_the_fewest_left() {
        let token = count(600, 0, 100);
        let tenant = count(1_000, 0, 990);
        let q = quota(&[token, tenant], true, 12_400);
        assert_eq!(
            q,
            Quota {
                allowed: true,
                limit: 1_000,
                remaining: 10,
                reset: 48,
            }
        );
    }

    #[test]
    fn a_refused_request_tells_when_it_would_fit() {
        let token = count(10, 0, 10);
        let tenant = count(1_000, 0, 20);
        let q = quota(&[token, tenant], false, 20_000);
        assert_eq!(
            q,
            Quota {
                allowed: false,
                limit: 10,
                remaining: 0,
                reset: 46,
            }
        );
    }

    #[test]
    fn the_reset_is_at_least_one_second() {
        assert_eq!(quota(&[count(10, 0, 1)], true, 59_999).reset, 1);
        assert_eq!(quota(&[count(10, 0, 1)], true, 0).reset, 60);
    }
}
