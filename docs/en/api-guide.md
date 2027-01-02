# Public API guide

My Little Big Project Planner has a REST API: the web interface uses it for everything it does, so an integration can do the same. This guide explains how to call it: authentication, scopes, pagination, field selection, idempotency, ETags, errors, rate limits and bulk operations, with a BI extraction to finish. Specification §15.

Every operation is described in the **OpenAPI contract** served by your instance:

- `https://<your organization>/api/v1/openapi.json`: the contract (OpenAPI 3.1), to generate a client or import into a tool;
- `https://<your organization>/api/v1/docs/`: the interactive documentation, where you can try each operation. It is served by the API itself and loads nothing from elsewhere.

The examples use `curl` and `jq`, with two variables: `MLBPP_URL`, the address of your organization (for example `https://acme.planner.example.com`), and `MLBPP_TOKEN`, an API token. They run as they are in the project's continuous integration, against a real API.

## Versions and compatibility

The API is versioned in its path: `/api/v1`. Within a major version, it only grows:

- operations, fields, parameters and error codes may be **added**: ignore the fields you do not know, and accept values you do not know in enumerations of responses (a new error `code`, a new status category);
- what goes away is first marked `deprecated` in the contract, with an `x-sunset` date, and announced in the release notes. It is removed only after that date, in a later release.

A check in the continuous integration compares every change with the contract of the last release and refuses any other removal.

## Authentication

| Use | Credential |
| --- | --- |
| Scripts, integrations of a person | Personal API token, created in **My account › Personal API tokens** |
| Automations of the organization | Token of a service account, created by a tenant admin in **Administration › Service accounts** |
| Third-party applications, MCP clients | OAuth 2.1 (authorization code with PKCE); the server is described at `/.well-known/oauth-authorization-server` |
| The web interface | Session cookie, with a CSRF token |

A token is sent in the `Authorization` header, to the address of its own organization:

```sh
curl --silent --show-error --fail-with-body \
  -H "Authorization: Bearer $MLBPP_TOKEN" \
  "$MLBPP_URL/api/v1/me" | jq '{name, email}'
```

A token always expires (its last day is chosen when it is created) and can be revoked at any time. It acts with the permissions of its owner, narrowed to its **scopes**. An invalid, expired or revoked token gets `401` with the code `token.invalid`. `GET /api/v1/me/token` tells what the token of the request is: its kind, scopes, expiry and organization.

An MCP client asks for its token with the resource `$MLBPP_URL/mcp`, the address of the MCP server: such a token also works on the API, and its changes are shown in the history as made through MCP.

### Scopes

| Scope | Gives |
| --- | --- |
| `tickets:read`, `tickets:write` | Tickets, comments, attachments, links, search, saved filters, boards, sprints, versions, bulk operations |
| `projects:read`, `projects:write` | The hierarchy of portfolios, programs and projects, and its aggregates |
| `workload:read`, `workload:write` | Resources, teams, calendars, absences, assignments, load, recurring series, Gantt |
| `time:read`, `time:write` | Time entries |
| `dashboards:read`, `dashboards:write` | Dashboards and their gadgets |
| `notifications:read`, `notifications:write` | Notifications and their preferences |
| `admin` | Members, groups, roles, grants, project configurations, portals, authentication policy (tenant admins only) |

A write scope also gives the read scope of its family. Each operation of the contract says the scopes it needs, at the end of its description. A missing scope gets `403` with the code `insufficient_scope`; an operation reserved to the web interface (passwords, two-step verification, sessions, the tokens themselves) gets `403` with `session_required`.

## Requests and responses

Bodies are JSON (`Content-Type: application/json`). Dates of planning are local dates (`2026-11-16`), instants are UTC (`2026-11-16T08:30:00Z`), identifiers are UUIDs. Labels come in the language of the `Accept-Language` header, else the organization's language; the operations on settings also return every translation (`labelTranslations`).

## Pagination

Lists that can grow are paginated with an opaque cursor: `limit` (50 by default, 200 at most) and `cursor`. A page holds `items` and `nextCursor`, `null` on the last page. Ask the next page with the same parameters and the cursor received:

```sh
cursor=""
while :; do
  page=$(curl --silent --show-error --fail-with-body -G \
    -H "Authorization: Bearer $MLBPP_TOKEN" \
    --data-urlencode "type=project" --data-urlencode "limit=50" \
    ${cursor:+--data-urlencode "cursor=$cursor"} \
    "$MLBPP_URL/api/v1/nodes")
  echo "$page" | jq -r '.items[] | "\(.key)\t\(.name)"'
  cursor=$(echo "$page" | jq -r '.nextCursor // empty')
  [ -n "$cursor" ] || break
done
```

Cursors are opaque: do not build or keep them, their content may change between versions. A few small lists (the comments of a ticket, the versions of a project, the members of a team…) are returned whole; the contract says which.

## Field selection

Every `GET` that returns JSON accepts `fields`, the comma-separated fields to return: of the resource, or of each element of a list or of a page's `items`. An unknown name gets `400` with the code `invalid_query`, so a typo does not go unnoticed:

```sh
curl --silent --show-error --fail-with-body -G \
  -H "Authorization: Bearer $MLBPP_TOKEN" \
  --data-urlencode "type=project" --data-urlencode "fields=id,key,name" \
  "$MLBPP_URL/api/v1/nodes" | jq '.items[0]'
```

## Search

`POST /api/v1/search` finds tickets with the query language of the interface, and pages through them the same way: `query`, `fields` (the fields of each ticket; `id` always comes), `expand` (`parent`: the ticket each one sits under), `limit` (100 at most) and `cursor`. The first page also gives `total`, the number of tickets found. The query also reads the history and the links of tickets: `status CHANGED TO done AFTER -7d`, `linkedTo("PLAT-12", blocks)` (see [the query language](user-guide/search.md#the-query-language)). `GET /api/v1/projects/{key}/options` lists the keys a query can use in a project: types, statuses, transitions, fields and their values.

```sh
curl --silent --show-error --fail-with-body \
  -H "Authorization: Bearer $MLBPP_TOKEN" -H "Content-Type: application/json" \
  -d '{"query": "project = PLAT AND status IN (todo, in_progress) ORDER BY priority DESC", "fields": ["key", "summary", "priority"], "limit": 20}' \
  "$MLBPP_URL/api/v1/search" | jq '{total, first: .items[0]}'
```

## Creations and `Idempotency-Key`

A creation (`POST` answering `201 Created`) accepts an `Idempotency-Key` header: 1 to 255 visible ASCII characters, unique to that creation (a UUID, or an identifier from your own system). When you are not sure a request went through (timeout, network failure), send it again with the same key and the same body: the API answers the first response, with the header `Idempotent-Replayed: true`, instead of creating a duplicate. The key is kept 24 hours. The same key with another request gets `422` (`idempotency_key.reused`); while the first request is still running, `409` (`idempotency_key.in_flight`).

```sh
type_id=$(curl --silent --show-error --fail-with-body \
  -H "Authorization: Bearer $MLBPP_TOKEN" \
  "$MLBPP_URL/api/v1/projects/PLAT/issue-form" | jq -r '.types[] | select(.key == "task") | .id')
for attempt in 1 2; do
  curl --silent --show-error --fail-with-body \
    -H "Authorization: Bearer $MLBPP_TOKEN" -H "Content-Type: application/json" \
    -H "Idempotency-Key: erp-order-2026-118" \
    -d "{\"typeId\": \"$type_id\", \"summary\": \"Renew the TLS certificates\"}" \
    "$MLBPP_URL/api/v1/projects/PLAT/issues" | jq -r '.key'
done
```

Both attempts print the same key: one ticket was created. A few creations do without the header because a replay cannot duplicate anything (a link between two tickets, a version name, a role granted: the replay gets `409`), or because they return a secret shown once (tokens, OAuth clients).

## Updates and `ETag`

A resource that changes has a version: its responses carry an `ETag` header, and the resource its `version`. Updating or deleting it requires `If-Match` with that `ETag`, so that you never overwrite a change you have not seen: without it, `428` (`precondition_required`); when the resource changed meanwhile, `412` (`precondition_failed`): read it again, apply your change, send it again. `If-Match: *` skips the check, at your own risk.

```sh
etag=$(curl --silent --show-error --fail-with-body --output /dev/null --dump-header - \
  -H "Authorization: Bearer $MLBPP_TOKEN" \
  "$MLBPP_URL/api/v1/issues/PLAT-1" | tr -d '\r' | awk 'tolower($1) == "etag:" {print $2}')
curl --silent --show-error --fail-with-body -X PATCH \
  -H "Authorization: Bearer $MLBPP_TOKEN" -H "Content-Type: application/json" \
  -H "If-Match: $etag" \
  -d '{"priority": "high"}' \
  "$MLBPP_URL/api/v1/issues/PLAT-1" | jq '{key, priority, version}'
# The same version again: the ticket changed since, 412.
curl --silent --show-error --output /dev/null --write-out '%{http_code}\n' -X PATCH \
  -H "Authorization: Bearer $MLBPP_TOKEN" -H "Content-Type: application/json" \
  -H "If-Match: $etag" \
  -d '{"priority": "low"}' \
  "$MLBPP_URL/api/v1/issues/PLAT-1"
```

Many reads also accept `If-None-Match` with the `ETag` you hold, and answer `304 Not Modified` when nothing changed: the contract lists `304` among their responses. A few writes need no `If-Match` because they have nothing to lose: setting or removing a relation (following a ticket, a member of a team), revoking, replacing a setting or an order as a whole.

## Errors

Errors follow RFC 9457 (Problem Details), as `application/problem+json`: `status`, `title`, a stable `code` to test in your code (the `ErrorCode` schema of the contract lists them all, with their status), a `detail` for people, and for invalid input the `errors` of each field (`field`, `code`). Every response, error or not, carries an `X-Request-Id` to give the administrators when asking about a request.

```sh
curl --silent --show-error \
  -H "Authorization: Bearer $MLBPP_TOKEN" \
  "$MLBPP_URL/api/v1/issues/PLAT-99999" | jq '{status, code, title}'
```

| Status | Main codes |
| --- | --- |
| 400 | `validation_failed` (see `errors`), `invalid_json`, `invalid_query`, `query.invalid` |
| 401 | `unauthenticated`, `token.invalid` |
| 403 | `insufficient_scope`, `session_required`, `permission.denied` |
| 404 | `not_found`: missing, or not visible to the token's owner |
| 409 | a conflict with the state of the resource (`node.archived`…) |
| 412, 428 | `precondition_failed`, `precondition_required` (see ETag) |
| 422 | `idempotency_key.reused`, and rules refusing a valid request |
| 429 | `too_many_requests`, with `Retry-After` |

## Rate limits

Requests are counted per minute (sliding window): each token or OAuth application (600 by default), and all the tokens of the organization together (its quota, 6,000 by default). Every counted response says where you stand:

```sh
curl --silent --show-error --fail-with-body --output /dev/null --dump-header - \
  -H "Authorization: Bearer $MLBPP_TOKEN" \
  "$MLBPP_URL/api/v1/me" | grep -i '^ratelimit-'
```

`RateLimit-Limit` is the limit of the counter closest to its end, `RateLimit-Remaining` what is left of it and `RateLimit-Reset` the seconds before it frees up. Beyond a limit the API answers `429` (`too_many_requests`) with `Retry-After`, in seconds: wait that long before trying again. Tenant admins see the limits in force in **Administration › Quotas**.

## Bulk operations

`POST /api/v1/bulk-actions` changes many tickets at once: set fields (`modify`), run a transition to a status (`transition`), or move them to another project (`move`). The selection is a query or a list of ticket ids; the action is applied to each ticket the token's owner may change, and the others are reported. Up to 100 tickets, the answer is the report (`200`); beyond, the work runs in the background (`202`): follow it with `GET /api/v1/bulk-actions/{id}` until its `status` is `done`. It accepts `Idempotency-Key`.

```sh
curl --silent --show-error --fail-with-body \
  -H "Authorization: Bearer $MLBPP_TOKEN" -H "Content-Type: application/json" \
  -H "Idempotency-Key: triage-2026-11-30" \
  -d '{"selection": {"query": "project = PLAT AND priority = lowest"}, "action": {"kind": "modify", "priority": "low"}}' \
  "$MLBPP_URL/api/v1/bulk-actions" | jq '{status, total, counts}'
```

## Example: a BI extraction

BI tools read the data through the API, never the database, so that each organization only ever sees its own. This script exports every ticket of a project to a CSV file, a page of 100 at a time, with only the fields it needs. A token with `tickets:read` is enough.

```sh
echo '"key","summary","status","priority","assignee","updated"' > tickets.csv
cursor=""
while :; do
  request=$(jq -n --arg cursor "$cursor" '{
    query: "project = PLAT ORDER BY key",
    fields: ["key", "summary", "status", "priority", "assignee", "updatedAt"],
    limit: 100
  } + (if $cursor == "" then {} else {cursor: $cursor} end)')
  page=$(curl --silent --show-error --fail-with-body \
    -H "Authorization: Bearer $MLBPP_TOKEN" -H "Content-Type: application/json" \
    -d "$request" "$MLBPP_URL/api/v1/search")
  echo "$page" | jq -r '.items[] | [.key, .summary, .status.label, .priority, (.assignee.name // ""), .updatedAt] | @csv' >> tickets.csv
  cursor=$(echo "$page" | jq -r '.nextCursor // empty')
  [ -n "$cursor" ] || break
done
wc -l < tickets.csv
```

The query language selects what to extract (`updated >= -1d` for the last day's changes only, for example), and the cursor keeps the extraction consistent from one page to the next. Mind the rate limits: a page of 100 tickets is one request.
