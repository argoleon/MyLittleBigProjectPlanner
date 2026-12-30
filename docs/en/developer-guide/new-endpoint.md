# Adding a REST endpoint

Every endpoint of the API follows the same conventions (specification §15). The **reference resource** `/api/v1/reference-items` implements all of them on a trivial resource: copy it rather than starting from scratch.

| Layer | Reference file | Holds |
| --- | --- | --- |
| Rules | `backend/crates/domain/src/reference_item.rs` | Input struct and `validate`, no I/O |
| SQL | `backend/crates/infra/src/reference_items.rs` | Queries checked at compile time |
| HTTP | `backend/crates/api/src/reference_items.rs` | Handlers, request and response bodies |
| Table | `backend/migrations/*_idempotency_and_reference_item.sql` | Business table conventions |
| Tests | `backend/crates/api/tests/reference_items.rs` | One test per convention, on real PostgreSQL |
| Contract | `backend/openapi.json` | OpenAPI contract generated from the annotations |
| Client | `web/projects/ui/src/lib/api/generated/` | Angular client generated from the contract |

## Steps

Every command runs in the dev containers through `just` (nothing runs natively).

1. **Migration.** Add `backend/migrations/<timestamp>_<name>.sql`. Follow the checklist of `backend/migrations/README.md`: `id uuid`, `tenant_id`, `created_at`, `updated_at`, `version`, indexes starting with `tenant_id`, then `SELECT app_setup_business_table('<table>');`. Apply it with `just migrate`.
2. **Rules** in `crates/domain`: an input struct and a `validate` function returning every `FieldError` at once (`Violations`). Unit-test each rule. `crates/domain` must keep no dependency (`just check-domain`).
3. **SQL** in `crates/infra`: functions taking `&mut PgConnection` (the tenant transaction). Never filter on `tenant_id` and never pass it: row-level security scopes reads, and inserts use `app_current_tenant()`. Use `sqlx::query!` / `query_as!` with a private `Row` struct when a column needs a wrapper (`Json<…>`). Conditional writes take the expected versions (`version = ANY($n)`) and report `NotFound` or `VersionMismatch`.
4. **Refresh the query metadata** with `just sqlx-prepare` and commit `backend/.sqlx`. Builds and CI compile against it without a database.
5. **Handlers** in `crates/api`, registered in `routes.rs` with `routes!(…)` (one call per path):
   - take `TenantTx` first: it is the only database access, the tenant is already set, and it guarantees an internal member of that tenant, signed in with a session or calling with a personal API token (401 `unauthenticated` without either, 403 `csrf.invalid` when a session's state-changing request lacks the `X-CSRF-Token` header). `tx.member()` is that member, with the same permissions either way. Only endpoints used before signing in take `PublicTenantTx` and declare `security(())` in their `#[utoipa::path]`;
   - declare who may call it in `#[utoipa::path]`, right after `tag`: `security(("session" = []), ("bearer" = ["tickets:write"]))` lets a personal API token in with that scope (the catalog is `domain::api_tokens::Scope`; a write scope also gives its family's read, and read-only `POST`s such as searches take the read scope); `security(("session" = []))` alone keeps the endpoint for the web front end, as account security does (password, MFA, sessions, tokens, GDPR). The request layer enforces exactly what the contract says (`scopes::ScopeTable`: 403 `insufficient_scope` or `session_required`), and a unit test fails on an operation without `security`. The contract appends the resulting "**API token:** …" line to every operation's description (`scopes::document_access`): do not write it by hand. External members never get a scope (`Scope::entitled`). A handler needing the session itself calls `tx.session()?`;
   - a token may belong to a service account (L15-US04) rather than a member: `tx.account_id()` is then the service account's id, `tx.member()` its name and tenant role, and `tx.author()` records it in the history like a member. Columns saying who did something refer to `principal`, which holds both. What only a person has (watching, notification preferences, saved filters, dashboards, exports, time entries: rows referring to `account`) takes its id from `tx.person()?` instead, first thing in the handler, which refuses a service account with 403 `service_account.not_allowed`; document that code on the operation;
   - use `ApiJson`, `ApiPath` and `ApiQuery` instead of axum's extractors, so input errors are Problem Details;
   - return `Result<_, Problem>`. Add new error codes to `ErrorCode` in `problem.rs`: plain names for generic codes, `resource.reason` for specific ones. A code never changes once published.
   - call `tx.commit().await?` before answering. Dropping the transaction rolls back.
   - document each handler with `#[utoipa::path(…)]`, as the reference does: a unique camelCase `operation_id`, the resource's `tag`, a `summary`, every parameter and header (`If-Match`, `Idempotency-Key`…), and every status it can answer. Error statuses use `body = ProblemBody, content_type = PROBLEM_JSON`. Request and response structs derive `ToSchema` with an `example`; `///` comments on them become descriptions in the contract, so keep implementation notes in `//` comments.
6. **Contract and client.** Run `just generate-client`: it writes `backend/openapi.json`, then regenerates the Angular client. Commit both. A unit test fails if the contract is out of date, and `just client-check` (CI) fails with the diff if the client is. Check the result in the interactive documentation, `http://127.0.0.1:18080/api/v1/docs/`. The contract is checked further (L15-US07):
   - `openapi::tests::every_operation_follows_the_conventions_or_says_why_not` fails when a list has no `cursor`, an update or deletion no required `If-Match`, or a creation (`201`) no `Idempotency-Key`. Follow the convention, or add the operation to the matching list of that test with the reason (a list bounded by its parent, a relation toggle, a secret shown once…), for review with the change. `every_body_a_token_may_send_has_an_example` wants an `example` on every request body open to tokens.
   - `just contract-check` (CI) compares the contract with the one of the last release and fails on a break: a removed operation or field, a new required parameter… Additions are free; removals go through a deprecation (see `backend/contract/README.md`).
   - The public guide, `docs/en/api-guide.md` and its French version, documents the conventions for integrators; its `sh` examples run in `tests/api_guide.rs`.
7. **Integration tests** in `crates/api/tests/`, with `testkit::TestDb` and the helpers of `tests/common`: `start` signs in an administrator of each seeded tenant, `api.request(…)` sends that member's session cookie and CSRF token, `api.anonymous(…)` sends neither. Cover the happy path, validation errors, `If-Match`, pagination, **access from another tenant (404)** and **without a session (401)**. Unit and integration tests are mandatory. The tenant isolation suite (`tests/isolation/`, see [Tenant isolation](tenant-isolation.md)) calls the new operation too: if it says the operation *cannot be called*, map its parameters and identifier fields to a kind of object, and seed one if the kind is new.
8. `just check` and `just web-check` must pass before opening the pull request.

## Conventions, as implemented by the reference

| Convention | Request | Response |
| --- | --- | --- |
| Errors | — | `application/problem+json` with `type`, `title`, `status`, stable `code`, optional `detail` and `errors[{field, code}]`. 500s never reveal internals. |
| Validation | `POST` / `PUT` body | 400 `validation_failed` with every field error |
| Unknown JSON fields | `{"colour": …}` | 400 `invalid_json` (`deny_unknown_fields`) |
| Creation | `POST` | 201, `Location`, `ETag`, the resource |
| Idempotency | `Idempotency-Key: <uuid>` on `POST` | Replay: same status, body, `Location`, `ETag`, plus `Idempotent-Replayed: true`. Same key with another body: 422 `idempotency_key.reused`. Keys last 24 hours and belong to the member or service account who sent them. Look a key up after the permission checks: a replay answers only who may still do it. |
| Concurrency | `If-Match: "3"` on `PUT` / `DELETE` (required) | 412 `precondition_failed` if the version changed; 428 `precondition_required` without the header |
| Caching | `If-None-Match: "3"` on `GET` | 304 if unchanged |
| Pagination | `?limit=50&cursor=…` (limit 1 to 200) | `{"items": [...], "nextCursor": "…" or null}`, in creation order |
| Field selection | `?fields=id,code` | Only these fields; unknown name: 400 `invalid_query`. Every JSON `GET` gets it from the `fields::select` layer, which narrows the resource, each element of an array or of a page's `items`, after the handler ran; the names are the response's properties in the contract. An operation declaring its own `fields` parameter (the reference, with default fields) handles it itself. |
| Languages | `Accept-Language: en` | Labels in that language, else the tenant's default; `Content-Language` header. Every translation with `?fields=…,labelTranslations` |
| Authentication | `mlbpp_session` cookie (`POST /api/v1/auth/sign-in`); `X-CSRF-Token` on `POST` / `PUT` / `PATCH` / `DELETE` | 401 `unauthenticated` without a valid session of this tenant; 403 `csrf.invalid` without the token |
| Personal API token | `Authorization: Bearer mlbpp_pat_…` (created in My account, valid in one tenant), no cookie or CSRF token | 401 `token.invalid` if unknown, expired, revoked or of another tenant; 403 `insufficient_scope` without the operation's scope; 403 `session_required` on session-only endpoints |
| Service account token | Same header and format (created by a tenant admin in Administration › Service accounts); acts as the service account, within its tenant role, its node roles and the token's scopes | As a personal token; 401 `token.invalid` once the service account is disabled; 403 `service_account.not_allowed` on what only a person has |
| Isolation | Host `<tenant>.example.org` | Another tenant's resource is a 404, never a 403: its existence is not disclosed |
| JSON names | camelCase | camelCase |

## Calling it from Angular

Applications call `provideApi()` (from the `ui` library) once, then use the generated `Api` service and functions; components never use `HttpClient` directly.

```ts
const api = inject(Api);
try {
  const page = await api.invoke(listReferenceItems, { limit: 20 });
} catch (error) {
  if (isApiProblem(error)) {
    // error.translationKey: "errors.<code>"; error.fieldTranslationKeys(): per invalid field
  }
}
```

`provideApi()` also sends the CSRF token (copied from the `mlbpp_csrf` cookie) on state-changing requests, and shows the sign-in page when the API answers 401 `unauthenticated`. Screens of signed-in members sit under the `authGuard` route of `app.routes.ts`; `AuthService` holds the session.

Every failed call rejects with an `ApiProblem`: its `code` comes from the `ErrorCode` catalog of the contract, or is `network` / `unknown` for failures that are not Problem Details. Tests use `ContractBackend` (`web/projects/ui/src/lib/api/testing/`), a mocked backend that answers with the contract's examples and rejects requests the contract does not define.

## Trying it locally

The interactive documentation, with every endpoint and error code, is at `http://127.0.0.1:18080/api/v1/docs/` once `just dev` runs; the contract is at `/api/v1/openapi.json`.

```sh
just dev                 # API on http://127.0.0.1:18080
just seed                # tenant "default", super admin dev@example.test / "development only"
curl -i -c /tmp/mlbpp.cookies -X POST http://127.0.0.1:18080/api/v1/auth/sign-in \
  -H 'content-type: application/json' -d '{"email": "dev@example.test", "password": "development only"}'
csrf=$(awk '$6 == "mlbpp_csrf" {print $7}' /tmp/mlbpp.cookies)
curl -i -b /tmp/mlbpp.cookies -X POST http://127.0.0.1:18080/api/v1/reference-items \
  -H 'content-type: application/json' -H "x-csrf-token: $csrf" -H "idempotency-key: $(uuidgen)" \
  -d '{"code": "REF-1", "labelTranslations": {"fr": "Référence", "en": "Reference"}, "quantity": 3}'
curl -i -b /tmp/mlbpp.cookies 'http://127.0.0.1:18080/api/v1/reference-items?limit=10' -H 'accept-language: en'
```

Emails sent in development (password resets) land in Mailpit: http://127.0.0.1:18025.
