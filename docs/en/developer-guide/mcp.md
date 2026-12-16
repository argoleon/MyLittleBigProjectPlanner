# MCP server

AI clients (Claude, ChatGPT, IDE assistants…) work in a member's name through
the MCP server (specification §16, L16). It is the `mcp` crate and service: a
thin layer over the public API, built on the official Rust SDK (`rmcp`), with
no business logic and no credential of its own.

## Transport and scaling

- Streamable HTTP at `/mcp` on each tenant's address (Traefik routes
  `PathPrefix(/mcp)` to the `mcp` service, port 8090).
- **Stateless**: no MCP session is kept (`NeverSessionManager`, no
  `Mcp-Session-Id`), answers are plain JSON. Any instance serves any request,
  so the service scales by adding instances (`deploy/tests/scale.sh` runs
  two).
- `/health/live`, and `/health/ready`, which needs the API to answer.

| Variable | Use |
| --- | --- |
| `MCP_BIND_ADDR` | listen address (`0.0.0.0:8090` in the image) |
| `MCP_API_BASE_URL` | internal address of the API (`http://api:8080`) |

## Authentication

Every request carries `Authorization: Bearer mlbpp_oat_…`, an OAuth access
token of the tenant whose address is called, issued for its MCP server
(`resource=https://<slug>.<domain>/mcp`, see [oauth.md](oauth.md)).

`crates/mcp/src/auth.rs` checks it on **every request** by calling
`GET /api/v1/me/token` on the API, with the token and the client's `Host`
(the API finds the tenant from it). Nothing is cached, so a revoked or
expired token is refused at once and instances share nothing.

| Request | Answer |
| --- | --- |
| no token | 401, `WWW-Authenticate: Bearer resource_metadata="https://<slug>.<domain>/.well-known/oauth-protected-resource/mcp"` |
| token unknown, expired, revoked, or of another tenant | 401 `invalid_token`, same `resource_metadata` |
| personal token, or OAuth token issued for the tenant or its API | 401 `invalid_token` ("not issued for this MCP server") |
| no tenant at this address | 404, as the API answers |
| API unreachable | 503 with `Retry-After` |

The metadata address comes from the API's own metadata document, so the MCP
server never has to know the public domain. An MCP client follows it to the
tenant's authorization server, registers itself, and sends the member through
the consent page.

## Tools

Tools are added story by story (US02 onwards). Each tool gets the
[`Caller`](../../../backend/crates/mcp/src/auth.rs) of the request
(`server::caller(&context)`: token, host, member, scopes) and calls the API
with `ApiClient::request(method, &caller.host, &caller.token, path)`. The API
enforces permissions and scopes, and records the changes with the origin
`mcp`.

## Tests

- `crates/mcp/src/auth.rs`: reading the bearer token, the challenge.
- `crates/mcp/tests/connect.rs`: against a real API (PostgreSQL, Valkey) and
  the OAuth flow of an MCP client: the 401 challenge and its metadata, the
  handshake (`initialize`, `tools/list`), refused tokens (made up, other
  audience, other tenant, revoked, expired), refresh, two instances, health.
- `crates/api/tests/oauth.rs`: audiences and the `mcp` origin in the history.
- `deploy/tests/smoke.sh` and `scale.sh`: routing through Traefik, two instances.
