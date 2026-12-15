# Rate limits

How the API limits the requests of each token, person, address and tenant, so that one script or one tenant cannot slow the service down for the others (L15-US06). Specification §3, §14 and §15.

## The counters

Every counter allows a number of requests per minute, on a **sliding window** (`domain::api_quota`): the requests of the current minute, plus those of the previous minute weighted by how much of it is still within the last 60 seconds. This avoids letting through twice the limit around a minute boundary.

| Counter | Counts | Limit |
| --- | --- | --- |
| `api:token:{id}` | each API token, a member's or a service account's | `API_TOKEN_RATE_LIMIT_PER_MINUTE` (600) |
| `api:grant:{id}` | each OAuth grant, across its access tokens | `API_TOKEN_RATE_LIMIT_PER_MINUTE` (600) |
| `api:tenant:{id}` | all the token and OAuth traffic of a tenant | the tenant's `api_rate_limit_per_minute`, else `API_TENANT_RATE_LIMIT_PER_MINUTE` (6000) |
| `api:user:{account}` | the web sessions of a person | `API_USER_RATE_LIMIT_PER_MINUTE` (1200) |
| `api:address:{ip}` | requests without a valid credential | `API_ADDRESS_RATE_LIMIT_PER_MINUTE` (300) |

Web sessions do not count toward the tenant's quota, so a runaway script cannot lock its own tenant out of the interface. The portals' routes (`/api/v1/portal/<slug>/…`) keep their own quota (`api::portal_quota`, see [portals](portals.md)). Technical routes outside `/api/` (`/health/*`, `/.well-known/*`) are not counted.

## Where requests are counted

- **With a credential**, the request is counted once the credential has been checked, in `TenantTx` (`api::api_quota::count`). A token is counted after it is found, active and its owner allowed, but before its scopes are checked. A made-up token never reaches a counter, so it cannot use up someone else's quota.
- **Without a credential**, the middleware `api::api_quota::limit` counts the request per address before serving it.
- **A credential refused with 401** is counted per address after the response.

The address is the last `X-Forwarded-For` entry, which our reverse proxy adds, otherwise the peer (`auth::ClientIp`).

## Valkey

`infra::rate_limit::RateLimiter::slide` runs one Lua script (`EVAL`) for all the counters of a request, on Valkey's own clock (`TIME`), so every API instance shares the same windows. The script counts the request in every counter only if it fits all of them; a refused request counts in none. Each window is a key `<prefix>rate:<counter>:<minute number>`, kept for two minutes. The script builds those keys from its `KEYS`, which a single Valkey instance accepts (a cluster would need hash tags).

When Valkey is not connected, or the script fails, the request goes through and nothing is counted: quotas protect the service, they never close it.

## Answers

Counted answers carry:

- `RateLimit-Limit`: the limit of the counter with the fewest requests left;
- `RateLimit-Remaining`: how many requests that counter still accepts now;
- `RateLimit-Reset`: the seconds before the current minute ends.

Beyond a limit, the answer is `429 too_many_requests` (Problem Details) with `Retry-After`: the seconds before one more request fits the counter that refuses the longest (`domain::api_quota::wait_ms`). In a 429, `RateLimit-Reset` equals `Retry-After` and `RateLimit-Remaining` is 0.

## Configuration and administration

- The four defaults are environment variables of the api service, from 1 to 1,000,000 (`deploy/.env.example`).
- The platform super admin sets a tenant's own quota (`apiRateLimitPerMinute`, `PUT /api/v1/platform/tenants/{id}`). `null` means the default, not unlimited.
- Tenant admins read the limits in force, and the attachment storage against its quota, in **Administration › Quotas** (`GET /api/v1/tenant/quotas`, `admin` scope for tokens).
