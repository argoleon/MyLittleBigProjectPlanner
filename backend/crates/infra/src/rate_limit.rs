//! Rate limits counted in Valkey, shared by every API instance
//! (specification §14). Fixed windows: a counter that expires; and the
//! sliding windows of the API's quotas ([`RateLimiter::slide`]).

use std::time::Duration;

use fred::prelude::{ClientLike, KeysInterface, LuaInterface};
use fred::types::ExpireOptions;

use crate::valkey::{Valkey, ValkeyError};

/// Counters in Valkey, under keys starting with `prefix`.
#[derive(Debug, Clone)]
pub struct RateLimiter {
    valkey: Valkey,
    prefix: String,
}

impl RateLimiter {
    pub fn new(valkey: Valkey, prefix: impl Into<String>) -> Self {
        Self {
            valkey,
            prefix: prefix.into(),
        }
    }

    fn key(&self, name: &str) -> String {
        format!("{}rate:{name}", self.prefix)
    }

    /// Current count of `name` in its window.
    pub async fn count(&self, name: &str) -> Result<u32, ValkeyError> {
        let count: Option<u32> = self.valkey.get(self.key(name)).await?;
        Ok(count.unwrap_or(0))
    }

    /// Adds one to `name`; the window of `window` starts with the first hit.
    /// Returns the new count.
    pub async fn hit(&self, name: &str, window: Duration) -> Result<u32, ValkeyError> {
        let key = self.key(name);
        let count: u32 = self.valkey.incr(&key).await?;
        let seconds = i64::try_from(window.as_secs()).unwrap_or(i64::MAX).max(1);
        // NX: only the first hit sets the expiry, so the window is fixed.
        let _: () = self.valkey.expire(&key, seconds, Some(ExpireOptions::NX)).await?;
        Ok(count)
    }

    /// Takes one of the `most` tries of `name` in its window, before the
    /// try is checked: whether one was left. Counted first, so requests in
    /// flight at once cannot all pass a check made before any is counted
    /// (L17-US03). A try that turns out not to count is given back with
    /// [`Self::release`], or all with [`Self::clear`].
    pub async fn take(&self, name: &str, window: Duration, most: u32) -> Result<bool, ValkeyError> {
        Ok(self.hit(name, window).await? <= most)
    }

    /// Gives back a try taken with [`Self::take`], if its window is still
    /// on (never below zero, never without expiry).
    pub async fn release(&self, name: &str) -> Result<(), ValkeyError> {
        let _: i64 = self
            .valkey
            .eval(RELEASE, vec![self.key(name)], Vec::<String>::new())
            .await?;
        Ok(())
    }

    /// Time left before the window of `name` ends.
    pub async fn retry_after(&self, name: &str) -> Result<Duration, ValkeyError> {
        let ttl: i64 = self.valkey.ttl(self.key(name)).await?;
        Ok(Duration::from_secs(u64::try_from(ttl).unwrap_or(0)))
    }

    /// Whether Valkey is reachable now: a quota is not counted otherwise,
    /// rather than holding the request until the command times out.
    pub fn is_connected(&self) -> bool {
        self.valkey.is_connected()
    }

    /// Counts one request in each of the sliding windows `counters` (a name
    /// and its limit), atomically and on Valkey's clock, the same for every
    /// API instance: if it fits all of them ([`domain::api_quota::fits`]),
    /// it is added to each; otherwise to none. Returns what they hold.
    pub async fn slide(&self, counters: &[(String, u32)]) -> Result<Slide, ValkeyError> {
        let keys: Vec<String> = counters.iter().map(|(name, _)| self.key(name)).collect();
        let mut args = vec![domain::api_quota::WINDOW_MS.to_string()];
        args.extend(counters.iter().map(|(_, limit)| limit.to_string()));
        let reply: Vec<i64> = self.valkey.eval(SLIDE, keys, args).await?;
        let number = |i: usize| reply.get(i).copied().unwrap_or(0);
        let count = |i: usize| u32::try_from(number(i)).unwrap_or(u32::MAX);
        let now_ms = u64::try_from(number(0)).unwrap_or(0);
        Ok(Slide {
            elapsed_ms: now_ms % domain::api_quota::WINDOW_MS,
            allowed: number(1) == 1,
            counts: counters
                .iter()
                .enumerate()
                .map(|(i, (_, limit))| domain::api_quota::Count {
                    limit: *limit,
                    previous: count(2 + 2 * i),
                    current: count(3 + 2 * i),
                })
                .collect(),
        })
    }

    /// Forgets `name` (a successful sign-in clears its failures).
    pub async fn clear(&self, name: &str) -> Result<(), ValkeyError> {
        let _: () = self.valkey.del(self.key(name)).await?;
        Ok(())
    }
}

/// Decrements `KEYS[1]` if it holds a positive count: a key gone with its
/// window is not recreated (without expiry) at -1.
const RELEASE: &str = r"
local count = tonumber(redis.call('GET', KEYS[1]) or '0')
if count > 0 then
  return redis.call('DECR', KEYS[1])
end
return 0
";

/// What [`RateLimiter::slide`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slide {
    /// Milliseconds into the current window, on Valkey's clock.
    pub elapsed_ms: u64,
    /// Whether the request fit every counter, and was counted.
    pub allowed: bool,
    /// Each counter, in the order given.
    pub counts: Vec<domain::api_quota::Count>,
}

/// Sliding windows: `KEYS` are the counters, `ARGV` the window in
/// milliseconds then the limit of each. A counter's windows are the keys
/// `<counter>:<window number>`, kept two windows. Replies the time in
/// milliseconds, 1 if counted (0 otherwise), then for each counter its
/// previous and current counts. The test is the one of
/// `domain::api_quota::fits`.
const SLIDE: &str = r"
local time = redis.call('TIME')
local now = tonumber(time[1]) * 1000 + math.floor(tonumber(time[2]) / 1000)
local width = tonumber(ARGV[1])
local window = math.floor(now / width)
local elapsed = now % width
local counts = {}
local allowed = 1
for i, counter in ipairs(KEYS) do
  local limit = tonumber(ARGV[i + 1])
  local previous = tonumber(redis.call('GET', counter .. ':' .. (window - 1)) or '0')
  local current = tonumber(redis.call('GET', counter .. ':' .. window) or '0')
  counts[i] = { previous, current }
  if previous * (width - elapsed) + (current + 1) * width > limit * width then
    allowed = 0
  end
end
local reply = { now, allowed }
for i, counter in ipairs(KEYS) do
  local current = counts[i][2]
  if allowed == 1 then
    local key = counter .. ':' .. window
    current = redis.call('INCR', key)
    if current == 1 then
      redis.call('PEXPIRE', key, 2 * width + 1000)
    end
  end
  reply[#reply + 1] = counts[i][1]
  reply[#reply + 1] = current
end
return reply
";
