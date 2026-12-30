# Security audit

Before the first production release, the application passed a security audit (L17-US03, specification §14 and §22): a manual review of the code, a dynamic scan of the running stack, the dependencies' advisories and the secrets of the git history. This page records what was checked, the evidence, and what came of it. Each fix came with a test that failed before it.

- **Date and version**: 2026-12-19, branch `feature/L17-US03-security-audit` from `develop` (v0.16.0 and the L17 stories before it).
- **Method**: three independent reviews of the code (authentication, sessions and OAuth; files, uploads and outbound requests; injection, rendering and HTTP headers), each finding checked again by reading the code and, when it held, reproduced by a test; then OWASP ZAP against the production stack (`just dast`); `cargo-deny`, `npm audit` and Dependabot; gitleaks on the whole history and a search for internal references.
- **Outcome**: no high or critical finding is open. The 2 high and 9 medium findings (8 from the review, 1 from the scan) are fixed, with their regression tests. Seven low findings are left, on authentication hardening, sessions, outbound requests, archive scanning and OAuth consent: none exposes data across tenants or without an account. They are tracked as seven private (draft) GitHub security advisories and will be fixed in later releases; they are not described here, the repository being public. The checklist marks the areas they touch.

## Second audit

A second review of the whole code took place on 2026-12-28, on v0.17.0. Its high findings are fixed in v0.17.1. The medium and low ones, and the seven low findings left by the first audit, are fixed in the next release (see the [changelog](../../../CHANGELOG.md)), with their tests. Details are published as GitHub security advisories once a release with the fixes is out. The rest of this page describes the first audit.

## Checklist

| Area | Evidence | Status |
| --- | --- | --- |
| Authentication | Argon2id (m = 19 MiB, t = 2, p = 1, `infra/src/credentials.rs`), a dummy hash for an unknown email (same time); TOTP ±1 step, a code used once, its secret encrypted with the account as associated data; backup codes hashed. OIDC: PKCE S256, state, nonce, asymmetric algorithms only, issuer, audience and expiry checked (`infra/src/oidc.rs`). Fixed: AUTH-1, AUTH-3, AUTH-8. | OK; low findings tracked |
| Sessions | 256-bit random tokens, stored hashed; rotated at sign-in, second factor, switch, invitation and portal sign-in; idle and absolute expiry; sign-out ends the session on the server. Cookies `HttpOnly` (session), `Secure`, `SameSite=Lax` (checked on the stack by `deploy/tests/smoke.sh` and `dast.sh`). | OK; low findings tracked |
| CSRF | One check for every change made with a session: the `X-CSRF-Token` header against the session's token, in constant time (`api/src/auth.rs`); anonymous changes accept JSON only; the OIDC callback and the tenant switch are bound to the browser (AUTH-3). | OK |
| XSS and sanitization | Rich text rendered server-side from an allow-list of nodes and marks, links `http`, `https` and `mailto` only (`domain/src/rich_text.rs`); emails escaped; Angular templates only, no `bypassSecurityTrust*`; a Content-Security-Policy without inline scripts (`deploy/docker/nginx/security-headers.conf`); uploaded files served as downloads with `default-src 'none'; sandbox`. | OK |
| Injection | SQLx queries checked at compile time with bound values; the query language compiles to bound parameters (`infra/src/search.rs`); no dynamic SQL outside the test kit; CSV and spreadsheet exports neutralize formulas (`domain/src/export.rs`). | OK |
| SSRF | The only outbound requests the server makes from user input, OIDC discovery and token exchange, go through one client (`infra/src/http_client.rs`): HTTPS only, no redirect followed, at most 1 MiB read, 10 s timeout; MCP calls one fixed API address. | OK; low findings tracked |
| File upload | Size signed into the presigned URL; names reduced to their last component; images told by their bytes; antivirus scan before any download, fail-closed; thumbnails and logos bounded, SVG logos refused. Fixed: FILES-1, FILES-2, FILES-3. | OK; low findings tracked |
| OAuth 2.1 | PKCE S256 required, codes used once within 300 s and bound to the client, PKCE and resource; refresh tokens rotated, a reused one revokes its family; the redirect URI is compared at the token endpoint when sent, the code being bound to its client by PKCE; dynamic registration of public clients only, schemes filtered; consent by session with CSRF, never framed. Fixed: OAUTH-1, OAUTH-2. | OK; low findings tracked |
| Rate limiting | Sign-in, codes, passwords, resets, portal sign-in and anonymous requests, per address and per email; API quotas per token, per session and per address (`docs/en/developer-guide/rate-limits.md`). Fixed: AUTH-2, OAUTH-2. | OK |
| Headers | HSTS (a year, subdomains) and `nosniff` on every route of the HTTPS entrypoint (Traefik), CSP with `frame-ancestors 'none'` and `object-src 'none'`, `Referrer-Policy`, `Permissions-Policy` (nginx); checked on the stack by `smoke.sh` and `dast.sh`. Fixed: HDR-1. | OK |
| Tenant isolation | Row-level security forced on every business table, every operation of the API called across tenants (`tenant-isolation.md`). | OK |
| Dependencies | `cargo-deny` (advisories, licenses, sources) and `npm audit` find nothing; the Dependabot alerts are fixed. | OK |
| Secrets | gitleaks on the 537 commits of the history and on the working tree: nothing. | OK |

## Findings fixed

| Id | Severity | What | Fix and regression test |
| --- | --- | --- | --- |
| OAUTH-1 | High | A loopback redirect URI hiding another host after a user-info part (`http://127.0.0.1:1@evil.example/cb`) matched a registered `http://127.0.0.1/cb`: the authorization code could go to that host. | `domain::oauth` parses the authority and refuses user info; `api/tests/oauth.rs` `a_loopback_address_never_hides_another_host`. |
| AUTH-1 | High | A session opened through one tenant's identity provider kept that proof on a switch to another tenant, which then opened a full session without its own sign-in. | `domain::auth_policy::after_switch` asks to sign in to the target (`auth.switch_sign_in`); `api/tests/switch.rs` `another_tenants_identity_provider_signs_in_to_that_tenant_only`. |
| HDR-1 | Medium | No HSTS, and `nosniff` missing on API routes. | Traefik middleware on the HTTPS entrypoint (`deploy/traefik/dynamic.yaml`); `deploy/tests/smoke.sh`. |
| AUTH-2 | Medium | Rate limits counted after checking: parallel guesses of a password or code got more tries than allowed (8 checked instead of 5). | Tries taken before the check, given back on success (`infra::rate_limit::take`, `release`); `api/tests/auth.rs` and `mfa.rs` parallel guesses, `infra/tests/sessions.rs`. The anonymous portal limit had the same race (FILES-6). |
| OAUTH-2 | Medium | Any `Authorization` header or session cookie, even made up, skipped the per-address quota of public routes; dynamic client registration had no limit. | Public routes counted per address whatever the credential; 20 registrations an hour per address; `api/tests/api_quota.rs`, `oauth.rs`. |
| AUTH-3 | Medium | The OIDC callback and the tenant switch link were not bound to the browser: a callback URL or switch link of an attacker's account signed a victim's browser into it (login CSRF). | An `HttpOnly` cookie set at the start of the OIDC sign-in, its hash checked at the callback; the switch arrival refuses a cross-site navigation; `api/tests/sso.rs`, `switch.rs`. |
| FILES-1 | Medium | A presigned upload URL works 15 minutes: after a clean scan, its holder could put another file of the same size there, which was served as clean. | The scan copies the upload to a key no URL writes to, then scans and serves that copy; the upload is removed once its URL expired; `infra/tests/attachments.rs` `an_upload_after_the_scan_never_replaces_the_scanned_content`. |
| FILES-2 | Medium | Announcements checked the quota then recorded the upload (at once, several passed); announced uploads held the quota an hour; a portal requester could fill the organization's storage. | A lock per tenant; at most 10 uploads waiting per account; 200 MiB a day per requester (specification §12); `api/tests/issue_attachments.rs`, `portal_requests.rs`. |
| FILES-3 | Medium | The portal listed and served every file of a request, those the team attached for itself included. | Attachments internal or public, as comments (specification §11, §12); `api/tests/portal_requests.rs` `the_portal_shows_the_public_files_of_a_request_only`. |
| DAST-1 | Medium | Found by the scan: a request answered before its body was read (unknown route, refused session or token, quota) made the API and the MCP server drop the connection; Traefik, which reuses its connections for every user, failed the next write sent on it with a 502 or a 500 (9 % of writes under load, also read by ZAP as SQL injections). | The API and the MCP server read the whole body first, within their size limit and timeout; a body over the limit is refused with `Connection: close`. `api/tests/server.rs` `a_request_answered_before_its_body_is_read_keeps_the_connection`, `mcp/tests/connect.rs`; on the stack, 0 failures in 2,400 writes. |
| AUTH-8 | Medium | An account without a password erased itself, in every organization, after a recent sign-in through one organization's identity provider. | That proof suffices only for an account of that organization alone; otherwise `account.password_required` (specification §14); `api/tests/gdpr.rs`. |

## Accepted deviations

- **DOMPurify in the API's Swagger UI**: see the scan's results below (#642).
- **Audience of OAuth tokens on the REST API.** The REST API accepts an OAuth access token whatever its audience, its scopes deciding; the MCP server requires its own audience (`docs/en/developer-guide/oauth.md`).
- **Email claim of an identity provider.** With the standard `email` claim, the provider must vouch for it (`email_verified`); another claim the tenant admin chose (`upn`, `preferred_username` of a corporate directory) is trusted as is: that directory controls it. Since AUTH-1, such a sign-in applies to that tenant only.
- **MCP in the dynamic scan.** ZAP reaches the MCP endpoint without a token (it needs an OAuth token of its own audience); the MCP tools are covered by their integration tests and call the API, which the scan covers signed in.

## Dynamic scan: `just dast`

`deploy/tests/dast.sh`, in the CI job "Deployment" after the load test (the `dast` artifact keeps the reports 30 days), on the local production stack:

1. **Headers and cookies**: HSTS and `nosniff` on the application, the portal, the API, the OAuth metadata and MCP; the Content-Security-Policy (no inline script, `frame-ancestors 'none'`, `object-src 'none'`) and `Referrer-Policy` on the pages; `HttpOnly`, `Secure` and `SameSite` on the session cookie, `Secure` and `SameSite` on the CSRF cookie. Written to `headers.txt`.
2. **OWASP ZAP 2.17** (Apache-2.0, image pinned by digest, run with `-silent`: no request of its own), plan `deploy/tests/zap/plan.yaml`, signed in as a tenant administrator created for the scan: the API from its OpenAPI contract, the application and the portal (spider), MCP and the OAuth metadata; passive scan, then an active scan bounded to 20 minutes. Left out: what would end the scan's session or change its account (sign-out, sessions, password, erasure, two-step verification, switch, sign-in policy, identity providers), the event stream and the object storage. ZAP's import sends every operation of a contract, whatever the exclusions: `deploy/tests/zap/contract.py` first removes the excluded ones from it. **Any High alert fails the job.** Reports: `zap-report.html`, `.json` and `.md`.

### Results

Latest run (2026-12-19, local stack, 16 minutes): 363 API operations from the contract, about 460 pages and scripts of the application and the portal, MCP and the OAuth metadata; no 500 nor 502 answer. Alerts and what was done with them:

| Alert (ZAP risk) | Verdict |
| --- | --- |
| SQL Injection (High), first run | The "evidence" was Traefik's 500s: fixed (DAST-1). |
| SQL Injection (High), on sign-in, password reset (`email`, `token`) | False positive: ZAP compares the answers to two payloads, and the second was refused by the rate limit (401 or 400, then 429), on whichever limited route it reaches first; the queries are checked at compile time and bind every value. Filtered on the anonymous routes limited per address only, and (L17-US04, 2026-12-21) on a portal request's attachments, limited per requester to 10 files announced and not uploaded. |
| SQL Injection (High) on the OIDC start's `id`, then on a portal request's comments (`key`) (release 0.17.0, 2026-12-27, once each) | False positive: the OIDC id is read as a UUID, before any query, and both routes give the same 404 to each payload. Past 300 requests a minute, the quotas per address and per portal answer 429 instead, which ZAP takes for a result (the 404 turning into a 429 was reproduced on the portal route). The OIDC start is filtered; the local stack, which the scan runs on, now has higher quotas (`deploy/compose.local.yaml`), those of production being unchanged. |
| Path Traversal (High, low confidence) on the OIDC callback's `code` (L17-US05, 2026-12-21, one run in two) | False positive: the callback answers the same 303 to the sign-in page whatever `code` holds, an unknown `state` fails before `code` is read, and `code` is only sent as a form value to the provider's token endpoint. ZAP compares the answer to a control request, which the per-address quota of requests without a credential may refuse (429). Filtered on that route only. |
| Spring4Shell (High) | False positive: a Java Spring flaw, the API is written in Rust (the answer was a 400). Filtered. |
| Vulnerable JS Library (High): DOMPurify 3.4.0 in the Swagger UI the API serves at `/api/v1/docs` | Accepted risk, lowered to Low on that file only: no Swagger UI release fixes it yet (5.36.0 bundles DOMPurify 3.4.17, still affected; fixed in 3.5.0). The page only sanitizes the API's own contract (loading another one from the URL is off), under a Content-Security-Policy allowing its own scripts only. Tracked in #642. |
| CSP: `style-src 'unsafe-inline'` (Medium) | Accepted: Angular and Angular Material set inline styles; scripts stay `'self'` only. |
| Cross-Domain Misconfiguration (Medium): `Access-Control-Allow-Origin: *` | Accepted: on the OAuth metadata, token, revocation and registration endpoints only, without credentials, as browser-based OAuth and MCP clients need (RFC 8414, RFC 9728). |
| Cookie No HttpOnly Flag (Low) on `mlbpp_csrf` | False positive: the application reads the CSRF cookie to send it back in `X-CSRF-Token`; the session cookie is `HttpOnly`. Filtered. |
| Debug Error Messages (Low) on `/api/v1/openapi.json` | False positive: the contract lists its error codes. Filtered. |
| Timestamp Disclosure, informational alerts | Nothing to do: dates of the data, by design. |

The filters are in `deploy/tests/zap/plan.yaml` (`alertFilter`), each with its reason. Any other High alert fails the scan.

It writes data into the stack's default tenant (that is what an active scan does): run it on a stack whose data does not matter. The same recipe will scan the acceptance environment once it exists (L17-US05).

## Secrets and history

- `just gitleaks` scans the whole history and the uncommitted changes, after checking that it still catches a committed key. Its two known false positives are allowed in `.gitleaks.toml` by file and value, so that they hold if commit ids change.
- The search for internal references (company names, internal hosts and addresses, ticket systems) in every commit's content and message found none. The authorship of part of the history carries a work email address: it is rewritten once this audit is merged, with the procedure below.

### Rewriting an email in the history

Run by a maintainer with the right to force-push, once every pull request in progress is merged or can be rebased. Every commit id changes from the first commit that carries the email: clones and forks must be made again, and the `vX.Y.Z` tags move to the rewritten commits (GitHub releases follow their tags).

```bash
# 1. A fresh mirror of the repository, outside the working copy.
git clone --mirror git@github.com:<owner>/<repository>.git rewrite.git
# 2. The identity to keep, then the address to replace (git mailmap format).
printf '%s\n' 'Jérémy Achard <argoleon@gmail.com> <old@address>' > mailmap
# 3. git-filter-repo (MIT) in a container: nothing installed on the host. The
#    files are given back to the current user at the end.
docker run --rm -e OWNER="$(id -u):$(id -g)" -v "$PWD:/work" -w /work/rewrite.git python:3.13-alpine \
    sh -c 'apk add --no-cache git > /dev/null && pip install --quiet --root-user-action ignore git-filter-repo==2.47.0 \
           && git config --global --add safe.directory "*" && git filter-repo --mailmap ../mailmap --force;
           status=$?; chown -R "$OWNER" /work; exit $status'
# 4. Check: no commit left with the old address, and each branch's tree as
#    before (compare with `git rev-parse develop^{tree}` in a clone).
git -C rewrite.git log --all --format='%ae %ce' | sort | uniq -c
git -C rewrite.git rev-parse develop^{tree} main^{tree}
# 5. Allow force pushes on the protected branches for the time of the push, then:
git -C rewrite.git push --force --all
git -C rewrite.git push --force --tags
```

Then forbid force pushes again, run the CI on `develop`, and make every clone again. GitHub keeps the commits of past pull requests (`refs/pull/*`), which no push can change: to remove them too, ask GitHub Support to purge the cached views and pull request references of the repository.
