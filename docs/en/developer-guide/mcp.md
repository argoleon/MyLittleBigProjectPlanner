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

| Tool | Story | API operations | Scopes |
| --- | --- | --- | --- |
| `search_tickets` | US02 | `POST /search` | `tickets:read` |
| `get_ticket` | US02 | `GET /issues/{key}`, `…/comments`, `…/assignments` | `tickets:read`, and `workload:read` for the assignments |
| `list_options` | US02 | `GET /projects/{key}/options` | `tickets:read` |
| `browse_hierarchy` | US03 | `GET /hierarchy`, `GET /nodes?key=` or `/nodes/{id}`, `…/aggregate` | `projects:read` |
| `get_resource_load` | US03 | `GET /workload/heatmap?resourceId=` or `?teamId=`, `/resources`, `/teams` | `workload:read` |
| `find_availability` | US03 | `GET /workload/availability`, `/teams` | `workload:read` |

The other tools of the specification arrive with the next stories. They live
in `crates/mcp/src/tools/`, one module each: its `NAME`, its `Arguments`
(their doc comments become the descriptions of the JSON schema), `tool()` and
`call()`. `tools/mod.rs` lists them, reads their arguments and writes their
answers. To add one:

- Call the API through `CallerApi`, as the
  [`Caller`](../../../backend/crates/mcp/src/auth.rs) of the request. The API
  enforces permissions and scopes, and records the changes with the origin
  `mcp`. A rule that the API lacks is added to the API, never to the tool.
- Check what goes into a path with `key_argument`.
- Annotate it: `read_tool` for a tool that only reads (`readOnlyHint`), so
  that the client calls it without asking for a confirmation.
- Describe it for a model: what it returns, examples, where the keys it takes
  come from, and which other tool to use when it is not the right one.
- Document it for its users in `docs/en/mcp.md` and `docs/fr/mcp.md`:
  `tests/docs.rs` checks that both describe every tool and argument.

`tools/lookup.rs` finds what people name: a node by its key, a team by its
name in any language, a resource by its name or part of it (`me`: the user's
own), each by its id too. Several matches answer `ambiguous` with their ids.

`get_resource_load` chooses its scale when none is asked: days up to 31, weeks
up to 53, then months. It only adds up what the heatmap gives.

### Answers

One text content of compact JSON: stable keys rather than labels and ids when
the key is enough, no nulls, rich text as plain text.

An answer holds at most `MAX_RESPONSE_CHARS` (40,000 characters, about 10,000
tokens). `compact::fit` halves the bounds of texts and lists until it fits;
what is cut says so (a text ends with `…`, a list has its `…_total`), and a
parameter gives the rest (`cursor`, `offset`, `comments_before`, `field`).
Lists that the API gives whole (the children of a node, the members of a team,
who is available) are paged by the tool: `offset` and `next_offset`. An answer
still too large is refused with `response_too_large`.

### Errors

What the assistant can correct is a tool error (`isError: true`), a JSON
object with a `code` and a `detail`:

| Code | When |
| --- | --- |
| `invalid_arguments` | an argument missing, unknown or out of range |
| the API's own (`query.invalid`, `not_found`, `insufficient_scope`, `too_many_requests`…) | the API refused: with its `errors`, the `query` position and reason, `retry_after_seconds` |
| `ambiguous` | several teams or resources have the name asked: their ids are in the detail |
| `resource_inactive` | the load of a resource no longer active |
| `response_too_large` | see above |
| `unavailable` | the API cannot be reached or failed |

`get_ticket` without `workload:read` still answers the ticket, the error in
place of its `assignments`. An unknown tool is a protocol error (`-32602`).

## Tests

- `crates/mcp/src/auth.rs`: reading the bearer token, the challenge.
- `crates/mcp/tests/connect.rs`: against a real API (PostgreSQL, Valkey) and
  the OAuth flow of an MCP client: the 401 challenge and its metadata, the
  handshake (`initialize`, `tools/list`), refused tokens (made up, other
  audience, other tenant, revoked, expired), refresh, two instances, health.
- `crates/mcp/src/tools/`: arguments, compaction, the bounds of the largest
  answers.
- `crates/mcp/tests/read_tools.rs`: the read tools against a real API: pages,
  confidential projects, other tenants, invalid queries, missing scopes, and
  the size of the answers on a project of 5,000 tickets.
- `crates/mcp/tests/explore_tools.rs`: the hierarchy with a confidential
  project, loads by day, week and month, availability, missing scopes, and the
  pages of a large portfolio and a large team.
- `crates/mcp/tests/docs.rs`: the user guides describe every tool.
- `crates/api/tests/oauth.rs`: audiences and the `mcp` origin in the history.
- `deploy/tests/smoke.sh` and `scale.sh`: routing through Traefik, two instances.
