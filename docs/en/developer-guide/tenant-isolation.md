# Tenant isolation

A tenant never sees, nor changes, another tenant's data (specification §3, risk "data leak between tenants" of §22). PostgreSQL's row-level security guarantees it whatever the application does (`backend/migrations/README.md`). The tests below prove it, and fail the build when a change breaks it (L17-US02).

## Every operation of the API: `crates/api/tests/isolation/`

The suite reads the contract generated from the code (`api::openapi::contract_json()`) and calls **every operation**, on real PostgreSQL with row-level security, Valkey and the S3 storage:

1. **Seeding.** Both tenants get one object of each kind through the API (`seed.rs`): hierarchy, tickets with comments, links, attachments, time, assignments, resources, calendars, teams, boards, sprints, versions, series, roles, groups, grants, a project configuration and its parts, a draft and a migration, a portal with its request types, invitations, logo and a request, dashboards, filters, reference items, exports, bulk actions, invitations, OAuth and OIDC clients, service accounts and tokens, sessions and OAuth grants. The worker then runs the queued jobs (scans, notifications, aggregates). Every identifier the API answered while seeding tenant A, and a marker written in its names and texts, are A's **markers**. B's administrator is a member of A too, as a global account may be.
2. **The sweep.** For each operation, B's administrator:
   - calls it on B's host **aimed at A's object** (path from A's fixture, body valid for B): it must answer **404 or 403**, not 400 or 422, so the request reached the tenant check;
   - does the same with an **API token** of a tenant-admin service account of B, holding every scope, when the operation accepts tokens;
   - for a write whose body names objects of A but whose path names none of them, expects a **refusal** (400 naming the field, 403, 404 or 422), and the **same call with B's own objects must succeed**: the refusal comes from the foreign objects, not from a malformed body;
   - sends a body naming A's objects to an operation aimed at B's own object: refused or ignored, never let through;
   - sends its **session, and its token, to A's host**, aimed at A's objects: **401**.
   
   No answer may hold one of A's markers, and no answer may be a 5xx.
3. **After the sweep:**
   - A's rows are the same as before, table by table, digest by digest.
   - Every kind of **worker job**, run as the worker runs it (in a transaction of tenant B) with A's objects in its payload, leaves A's rows and files alone (`worker_jobs.rs`). The kinds are read from the worker's source, so a new kind without a case fails.
   - Without a tenant context, the application role sees **no row of any table**, while most tables hold rows of A.

`contract.rs` fills paths, queries and bodies from a fixture: every path parameter and every identifier field has a kind (`path_kind`, `field_kind`). **An operation the suite cannot fill fails it**, so an endpoint added without the data to call it fails the build. Its unit tests run with the suite.

### When the suite fails on your change

- *cannot be called: no kind for the path parameter / identifier field*: map the parameter or field to a kind in `contract.rs`. If the kind is new, seed one object of it in `seed.rs` and `keep` it.
- *with A's objects: 400 or 422*: the generated body is not valid. Make it valid in `adjust` (`main.rs`), or fix `Generator::text` for a field name. The rule stands: the answer must come from the tenant check.
- *with A's objects: 200* (or another status): the operation reaches another tenant's object. Fix the code. Only when the answer is right by design (a browser route that redirects, a call on the caller's own session), add it to `ANSWERS` with the reason.
- *answers data of tenant A*: an answer to B holds an identifier or a marker of A. Fix the code. The caller's own memberships (`OWN_TENANTS`) are the only exception.
- *rows of tenant A changed*: an operation of B wrote in A.

The constants at the top of `main.rs` list every exception with its reason, for review: `EXEMPT` (not called: the event stream, covered by `tests/events.rs`), `ANSWERS`, `READS` (writes that only read, such as searches and previews, which may answer 2xx if nothing of A shows), `RUN_LAST` (operations that end the caller's session) and `OWN_TENANTS`. A listed operation the contract no longer has fails the suite.

When the suite fails, cargo prints its report: one line per operation with the statuses of each call.

## Row-level security itself: `crates/infra/tests/rls.rs`

- `every_migrated_table_follows_the_rls_rules`: every table has row-level security enabled, a policy, and, except the global ones (`infra::db::TENANT_ID_EXEMPT`: `tenant`, `account`…), RLS forced and a `tenant_id NOT NULL`.
- `partitions_made_later_follow_the_rls_rules`: the partitions the worker makes later (every `app_ensure_*_partitions` function, found in the catalog) are protected like their parent.
- `application_role_cannot_bypass_row_level_security` and `the_owner_role_cannot_bypass_row_level_security`: neither role is a superuser or has `BYPASSRLS`. Forced RLS then applies inside the `SECURITY DEFINER` functions too.
- `security_definer_functions_belong_to_the_owner_and_pin_their_search_path`.

## Files in the storage

Row-level security does not reach the S3 storage. Every key starts with its tenant's id (`{tenant}/uploads/…`, `{tenant}/exports/…`). The jobs that delete files delete only keys of their own tenant (`infra::storage::of_tenant`), whatever their payload says: before L17-US02, a job of one tenant naming another tenant's file would have removed it, since it found no attachment of its own tenant referring to it.

## Tokens and MCP

Beyond the sweep:
- `tests/api_tokens.rs` (`a_token_works_in_its_tenant_only`) and `tests/oauth.rs` (`codes_and_tokens_work_in_their_tenant_only`) cover API and OAuth tokens on another tenant's host.
- The MCP server calls the public API with the caller's token: `crates/mcp/tests/connect.rs` refuses a foreign token, and `read_tools.rs` and `write_tools.rs` check that a token of B reaches nothing of A through the tools.
