# OAuth 2.1 authorization server

Third-party applications and MCP clients act in a member's name through the
built-in OAuth 2.1 server (specification §14, L15-US03). Personal API tokens
(`mlbpp_pat_…`, L15-US01) remain for scripts.

## One server per organization

Each tenant is its own authorization server: the issuer is the tenant's
address (`https://<slug>.<domain>`), and the whole flow runs on that host,
with its session, its SSO and two-step verification rules, its clients and
its registration setting. A token therefore works in one organization only;
connecting another one means starting from its own address.

| Path | Served by | What |
| --- | --- | --- |
| `/.well-known/oauth-authorization-server` | api (`crates/api/src/oauth.rs`) | RFC 8414 metadata |
| `/.well-known/oauth-protected-resource[/mcp \| /api/v1]` | api | RFC 9728 metadata of the resources |
| `/oauth/authorize` | web (Angular `AuthorizePage`) | consent page: the authorization endpoint |
| `GET` / `POST /api/v1/oauth/authorization` | api (`oauth_consent.rs`) | what the consent page shows, and the member's answer |
| `POST /api/oauth/token` | api | `authorization_code` and `refresh_token` grants |
| `POST /api/oauth/revoke` | api | RFC 7009 revocation |
| `POST /api/oauth/register` | api | RFC 7591 dynamic registration, public clients only |

The protocol endpoints (`/.well-known/…`, `/api/oauth/…`) are not in the
OpenAPI contract: they speak OAuth (`{"error", "error_description"}`, forms),
not Problem Details. Traefik and the dev proxy route `/.well-known/oauth-` to
the api; everything else under `/.well-known/` stays with the web.

## Rules

- **PKCE `S256` is mandatory**, for every client. `plain` is refused.
- **Redirect URIs** match exactly, except the port of a loopback `http` URI
  (RFC 8252). Allowed: `https`, `http` on `127.0.0.1`, `[::1]` or
  `localhost`, and private schemes of native applications. An unregistered
  URI is never redirected to: the consent page shows an error instead.
- **Scopes** are those of personal tokens (`Scope` in
  `crates/domain/src/api_tokens.rs`). Without `scope`, a client asks for
  every scope but `admin`. Only the scopes the member may hold are granted;
  external members get none.
- **Tokens** are opaque, stored as SHA-256 hashes and checked in the
  database on each call: revocation is immediate.
  - access token `mlbpp_oat_…`: 1 hour;
  - refresh token `mlbpp_ort_…`: 30 days without use, rotated on each use. A
    refresh token presented twice revokes its whole family (every token
    issued from the same code), and so does a code exchanged twice;
  - authorization code `mlbpp_oac_…`: 5 minutes, single use.
- **Grants**: one active grant per member and client. Revoking it in My
  account, deleting the client, or the member leaving the organization or
  becoming external stops every token at once.
- **Audience** (RFC 8707, L16-US01): the `resource` of the authorization
  request names what the tokens are for, under the tenant's address: none or
  the address itself (`tenant`), `/api/v1` (`api`) or `/mcp` (`mcp`; a
  trailing slash is ignored). Another resource is refused with
  `invalid_target`. The code, the access token and the refresh token keep the
  audience; a `resource` sent to the token endpoint must name the same one.
  The REST API accepts a token of any of these audiences, its scopes
  deciding: the MCP server calls it with the token it received. Only the MCP
  server requires its own audience (`mcp`). An accepted deviation of the
  security audit ([security-audit.md](security-audit.md)).
- **Dynamic registration** is on by default; a tenant admin turns it off in
  Administration › Authentication. Self-registered clients are public and
  marked as such on the consent page, which also shows the host the browser
  goes back to.

## Calling the API

`TenantTx` accepts `Authorization: Bearer mlbpp_oat_…` like a personal token:
the scopes of the grant are checked against the operation's `bearer` scopes,
and endpoints marked "web front end only" answer 403 `session_required`.

Changes made with a token issued for the MCP server are recorded with the
origin `mcp` in the history (`TenantTx::author`), whether they go through the
MCP server or straight to the API; every other token records `api`.

`GET /api/v1/me/token` describes the credential of the request: its kind
(`session`, `personal_token`, `service_account_token`, `oauth`), the audience
of an OAuth token, its scopes, its expiry, its tenant and principal. The MCP
server calls it on every request (see [mcp.md](mcp.md)).

## Tests

- `crates/domain/src/oauth.rs`: redirect URIs, request checks, refresh outcomes.
- `crates/infra/tests/oauth.rs`: row-level security, single-use codes, grants.
- `crates/api/tests/oauth.rs`: the whole flow, wrong verifier, reused codes and
  refresh tokens, wrong redirect URI and tenant, revocation, dynamic
  registration on and off, confidential clients, admin endpoints, audiences
  and the `mcp` origin.
- `web/e2e/oauth-stack.spec.ts`: an MCP client authorized on the stack, then revoked.
