# Request portals

A portal (specification §11) is attached to a project and reached by requesters at `/portal/<slug>` on the tenant's host. Tenant admins manage portals in the internal application; requesters use the `portal` Angular application, served by nginx under `/portal/`.

| Layer | File | Holds |
| --- | --- | --- |
| Rules | `backend/crates/domain/src/portals.rs` | Slug and settings validation, options allowed by a visibility, the access decision |
| Rules | `backend/crates/domain/src/request_types.rs` | Fields a form may hold, request type validation, forms resolved against the configuration, submissions checked against them, public status labels |
| Table | `backend/migrations/20270101000001_portals.sql` | `portal`, its slug unique per tenant, the visibility constraints |
| Table | `backend/migrations/20270102000001_request_types.sql` | `request_type` (its issue type checked by trigger), `portal_status_label` |
| SQL | `backend/crates/infra/src/portals.rs`, `request_types.rs` | Portals; request types (limit, order, project lock) and status labels |
| HTTP | `backend/crates/api/src/portals.rs`, `request_types.rs` | `/api/v1/portals/…` (administration), `GET /api/v1/portal/{slug}[/request-types]` (requesters) |
| HTTP | `backend/crates/api/src/portal_requests.rs` | `/api/v1/portal/{slug}/requests/…`: submitting and following requests |
| Rules | `backend/crates/domain/src/portal_accounts.rs` | Link lifetimes, which portals take invitations, what proving an email does to an account, who signs in on a portal |
| Table | `backend/migrations/20270104000001_portal_accounts.sql` | `portal_invitation`, `portal_sign_up`, `magic_link`, the erasure trigger |
| SQL | `backend/crates/infra/src/portal_accounts.rs` | Invitations (renewed, revoked, accepted), sign-up and magic links (single use) |
| HTTP | `backend/crates/api/src/portal_invitations.rs` | `/api/v1/portals/{id}/invitations/…` (administration), `/api/v1/portal/{slug}/invitation[/accept]` |
| HTTP | `backend/crates/api/src/portal_auth.rs` | `/api/v1/portal/{slug}/entrance`, `sign-up[/verification,/complete]`, `sign-in`, `magic-link[/sign-in]`, `password-reset`, `sign-out` |
| Visitor | `backend/crates/api/src/tenant.rs` | `PortalTx`: the tenant, and the member signed in if any |
| Rules | `backend/crates/domain/src/portal_branding.rs` | Brand color and welcome text checks, logos accepted and their size once redrawn, quota arithmetic |
| Table | `backend/migrations/20270107000001_portal_appearance.sql` | The appearance and quota columns of `portal`, `portal_logo` |
| SQL | `backend/crates/infra/src/portal_logos.rs` | Logos: announced, scanned and redrawn by the worker, replaced |
| HTTP | `backend/crates/api/src/portal_logos.rs`, `portal_quota.rs` | `/api/v1/portals/{id}/logos/…`; the quotas of `/api/v1/portal/…` |
| Screens | `web/projects/app/src/app/portals/` | Administration |
| Screens | `web/projects/portal/src/app/` | The portal: shell (`app.ts`), the portal open (`current-portal.ts`, `site/`), its request pages (`requests/`), its account pages (`account/`) |

## Who gets in

`domain::portals::access` decides for every request a requester makes, from the portal's visibility, whether it is published and whether it accepts requests without an account, and the visitor:

| Visibility | Without an account | Internal member | External member |
| --- | --- | --- | --- |
| Public | in if anonymous access is on, else sign in | in | in |
| Authenticated | sign in | in | in |
| Internal | sign in | in | refused |
| Invitation only | sign in | in if invited | in if invited |

- A tenant admin gets into every portal, unpublished ones included (preview).
- Anyone else gets a 404 for an unpublished portal, as for one that does not exist.
- "Sign in" is `401 portal.sign_in_required`, "refused" `403 portal.access_denied`.
- "Invited" means an accepted invitation to this portal that was not revoked since (`infra::portal_accounts::is_invited`).

`PortalTx` treats a missing, ended or half-open session (two-step verification pending) as no account, and accepts external members, which `TenantTx` refuses. A new requester endpoint takes a `PortalTx`, finds the portal by its slug and calls `access` before anything else.

## External accounts (L13-US04)

External accounts (customers, suppliers) sign in on the portal only: `TenantTx` refuses them on every internal route (`403`), which `an_external_session_is_refused_on_every_internal_route` checks against the whole OpenAPI contract.

- **Invitations**: a tenant admin invites an email to a public, authenticated or invitation-only portal (`portal.invitations_not_allowed` for an internal one). The link is valid 7 days; sending again renews it; inviting a revoked or expired email again reuses its row. A pending one gives `portal_invitation.pending`, an accepted one `portal_invitation.accepted`. Revoking an accepted invitation removes the account's access to an invitation-only portal; the account stays a member.
- **Self sign-up**: on a portal with self sign-up on, an email receives a link valid 24 hours. The answer is the same whether or not the email has an account (no enumeration); an existing account receives a "you already have an account" email instead.
- **Proving the email** (accepting an invitation, finishing a sign-up) depends on who holds the email (`domain::portal_accounts::joining`): nobody, a new external account with a name and a password; an account of another tenant, it joins this one as external, with its password; an external member, it is signed in; an internal member, it is told to sign in through the organization; a suspended member, refused. An external account is signed in right away.
- **Signing in**: with a password (`sign-in`, the same rate limits as the application's) or with a link valid 15 minutes, single use (`magic-link`, then `magic-link/sign-in` once the button is pressed: mail scanners open links). Both only sign in external members: an internal member's right password gives `403 portal.organization_sign_in`, and a magic link is never sent to one.
- **Password reset** reuses `password_reset`; the link points to `/portal/<slug>/reset-password` and the page confirms with `/auth/password-reset/confirm`.
- Every link is stored as the SHA-256 of its token. Erasing an account deletes the invitations and sign-ups of its email (trigger `forget_portal_emails`, and `erase_in_tenant`); its magic links go with its membership.


- The slug is 2 to 40 lower-case letters, digits and single hyphens, unique in the tenant; it does not change while the portal is published (`portal.slug_locked`).
- Anonymous access needs a public portal, self sign-up a public or authenticated one: the API refuses other combinations (`portal.option_not_allowed`), and so do the table's constraints.
- The target project is a project of the tenant, not archived when it is set or when the portal is published (`node.archived`).
- Only an unpublished portal is deleted (`portal.published`).
- The target project of a portal that has request types does not change (`portal.project_locked`): their issue types and fields belong to its configuration.

## Request types and their forms

A request type (L13-US02) creates tickets of one issue type of the portal project's **published** configuration, neither a sub-task nor a milestone type; the `check_request_type` trigger refuses any other, reported as the field error `not_allowed` on `issueTypeId`. A portal holds 50 at most (`request_type.limit`), in the order of `position`.

Its form lists fields in order, each a built-in one (`summary`, `description`, `priority`, `due_date`) or a field of the configuration, with an optional label and help text per language and a `required` flag:

- The summary is always there, required.
- A configuration field may be used when it applies to the issue type and is not hidden at creation, and its kind can be filled in by a requester: not user, group or ticket link, and not a system field (`domain::request_types::offerable`).
- A field the configuration requires at creation must be on the form, required (`missing_required`, `required_by_configuration`). An issue type requiring a field no form can hold is not offerable (`required_field_not_offerable`).

The configuration may change after a request type is saved. Nothing is blocked at publish time: the form is resolved when read (`domain::request_types::effective`), as `screens::resolve` does for screens.

- Fields no longer offered are dropped (`dropped: true` for admins, absent for requesters).
- Newly required fields are appended, required.
- A request type whose issue type is gone, or that needs a field it cannot offer, gets an `availability` other than `available`: it is hidden from requesters and flagged to admins. Saving it again stores the resolved form.

`GET /api/v1/portals/{id}/request-type-options` gives the editor what each issue type offers.

## Status labels shown to requesters

Requesters never see the internal name of a status. What they see is, in order (`domain::request_types::public_status_label`):

1. the portal's own label (`portal_status_label`, `PUT /api/v1/portals/{id}/status-labels`, which replaces them all);
2. else the configuration's `portal_label` of the workflow status;
3. else the label of its category: Open, In progress, Done (fr: Reçue, En cours, Terminée).

The statuses listed are those of the workflows the portal's request types use.

## Requests

A requester signed in submits and follows requests (L13-US03); requests without an account are below. Every endpoint takes a `PortalTx`, calls `access`, then needs a member (`401 portal.sign_in_required` otherwise).

- **Submitting** (`POST /api/v1/portal/{slug}/requests`, `Idempotency-Key`): the request type must be available on the portal (`unavailable` on `requestTypeId` otherwise). Its form is resolved now, and `domain::request_types::check_submission` refuses a field the form does not hold (`not_offered`) and a required one left out (`required`). The ticket is then created as the application creates one (`api::issues::insert`: validation, `issue.created` event, history, watchers), with the requester as reporter and the origin `portal` in its history. An archived project refuses requests (`node.archived`).
- **My requests** (`GET …/requests`): every ticket the requester reported in the portal's project, newest first, whatever portal or screen created it (`infra::issues::reported_in`).
- **A request** (`GET …/requests/{key}`): only a ticket of the portal's project reported by the requester (`domain::portals::reaches_request`); any other is a 404. Its status is the public label; its comments are the public ones only, never deleted ones; its attachments all, downloadable once clean.
- **Replying** (`POST …/comments`): always public, without mentions (`mentions_not_allowed`), done requests included.
- **Files** (`POST …/attachments`, then `…/uploaded`, then `GET …/content`): the same presigned upload and antivirus scan as in the application (`api::issue_attachments::{announce, complete, download_url}`), the requester completing only their own uploads.

`GET /api/v1/portal/{slug}` tells the portal who is signed in (`viewer`: name, internal or not), or `null`.

## Requests without an account (L13-US05)

A published public portal with anonymous access (`anonymousEnabled`) takes requests from an email alone (`api::anonymous_requests`, every endpoint on a `PublicTenantTx`, tokens in request bodies only).

- **Captcha**: a self-hosted proof of work (`domain::captcha`, `infra::captcha`). `GET …/captcha` hands out a challenge (random salt, `difficulty` zero bits, 18 by default) kept 10 minutes in Valkey; the browser finds a decimal `nonce` such that SHA-256 of `"{salt}:{nonce}"` starts with that many zero bits (a Web Worker, about a second) and sends it. A challenge is taken once (`GETDEL`), solved or not: the form asks for another after any error. No dependency, nothing asked of the person, so it is accessible as it is. Challenges are limited per address (60 an hour).
- **Submitting** (`POST …/anonymous-requests`: `email`, `website`, `captcha`, `request`) checks, in order (`domain::anonymous_requests::screen`): the honeypot `website`, which must stay empty (`portal.submission_rejected`); the captcha (`captcha.invalid`); the email; the limits per address and per email, which count requests received, not attempts (`PORTAL_ANONYMOUS_HOURLY_LIMIT`, 5 by default; `429 too_many_requests`); then the form, as for a signed-in requester (`portal_requests::create`), its errors prefixed with `request.`. The ticket has no reporter: `issue.anonymous_requester_id` names the `anonymous_requester` of the email (one per tenant and email). The browser's language is kept on the requester (`anonymous_requester.locale`) for its emails, which the worker sends with a tracking link each (see below); the answer only names the ticket.
- **Tracking** (`POST …/tracking`, `…/tracking/comments`, `…/tracking/attachments/{id}/content`): the token opens the one ticket of its link, on the portal it was sent from, while that ticket is in the portal's project: the public view of a request, public comments (`comment.anonymous_requester_id`, no author) and clean files (the answer gives the download address: a token cannot travel in a link). An unknown, tampered or revoked token gives `403 portal.tracking_link_invalid`. Links do not expire.
- **Attachment to an account**: once the email is proven, the requester's tickets without a reporter go to the member of that email (`infra::anonymous_requests::attach`): they become its reporter (recorded in the history, origin `portal`), its watcher, and the author of the requester's comments. The email is proven by accepting an invitation or finishing a sign-up (`portal_auth::join`), and by opening a tracking link when an active member has the email (`domain::anonymous_requests::on_open`). Tickets sent later without an account are attached the next time.
- **Erasure**: tenant admins erase a requester by email (`POST /api/v1/tenant/anonymous-requesters/erasure`): its email goes and its links are deleted; its tickets and comments stay. Erasing an account does the same for the requester of its email (trigger `forget_portal_emails`).
- In the application, a ticket and a comment from a requester without an account carry `anonymousRequester` (`email`, `null` once erased).

## Emails to requesters (L13-US06)

A request sent through a portal, with or without an account, keeps its portal (`issue.portal_id`, set by `portal_requests::create`; `NULL` once the portal is deleted). Only such tickets email their requester, with that portal's templates.

- **When**: the worker's dispatch of an outbox event (`infra::notifications::dispatch`) also calls `infra::portal_emails::notify`. `domain::portal_emails::notice_for` decides: `issue.created` sends the acknowledgment (`received`); `issue.transitioned` sends `status_changed` only when the public status label changes (two internal statuses may share one); `comment.created` sends `commented` for a public comment that the requester did not write. Nothing for a draft or unpublished portal, nor for a ticket moved out of the portal's project, nor for an erased requester, nor without `PUBLIC_URL` (the email needs its link).
- **To whom**: the reporter, an active member of the tenant (internal or external), in their language, with a link to the request on the portal (`/portal/<slug>/requests/<key>`); a requester without an account, in the language of their last request (else the tenant's), with a new `tracking_link` in each email: tokens are only stored hashed, so an email cannot repeat an earlier one. All links of a requester keep working until it is erased. Internal members get the portal's email as well as their usual notifications.
- **Templates** (`portal_email_template`, one per portal and email): `GET /portals/{id}/email-templates` lists the three emails, the portal's own template or the default (`domain::portal_emails::default_template`, `customized: false`); `PUT …/{notice}` writes one, `DELETE …/{notice}` goes back to the default, `POST …/{notice}/preview` renders a draft with sample values (`Values::sample`). Tenant admins only. A template is `text` (strings; blank lines part paragraphs) or `rich` (editor documents, read through the allow-list of `infra::rich_text`; no mentions nor picked tickets), with a subject and a body in French and English, and the variables of its email: `{{portal}}`, `{{key}}`, `{{summary}}`, `{{status}}` (public label), and `{{comment}}` for `commented` (`unknown_variable` otherwise). Rendering (`domain::portal_emails::render`) escapes plain text, renders rich text without linking ticket keys (`Doc::to_email_html`), and always adds the button to the request and a closing line, so a template can neither drop the link nor bring markup. The rendered email travels in the job (`EmailMessage::PortalNotice`).
- **Emails tab** (`app/portals/portal-emails-tab.ts`, `portal-email-panel.ts`): one expansion panel per email; the format toggle carries the bodies over (`textToDoc`, `docToText` in `portal-emails.ts`); errors land on their fields with `placeApiErrors`; the preview shows the server's sanitized HTML.

## Appearance and quotas (L13-US07)

- **Appearance** (`PUT /portals/{id}/appearance`, If-Match, tenant admins): `brandColor` (`#rrggbb`, stored in lower case; `null` for the product's theme), `welcomeTranslations` (one line of 120 characters at most per language, spaces collapsed, empty texts dropped: `domain::portal_branding`) and `logoId`. The portal's home shows the welcome text in the visitor's language, else in the other one, else the portal's name.
- **Logos** (`portal_logo`, `infra::portal_logos`, `api::portal_logos`): uploaded like attachments. `POST /portals/{id}/logos` (`size`, `mediaType`: PNG, JPEG or WebP, 2 MB at most; no SVG, no GIF) answers a presigned PUT URL; `…/logos/{logoId}/uploaded` checks the size and queues `portal_logo.scan`. The worker scans the file with ClamAV, decodes it within limits (4096 × 4096 pixels), resizes it to fit 480 × 128 (Lanczos3) and writes a PNG (`{tenant}/portal-logos/{id}.png`): only the server's own drawing is ever served. `infected` or `rejected` logos are never usable. Only a `clean` logo of the portal may be chosen (`409 portal.logo_not_scanned`); choosing one removes the portal's other logos, whose objects the `storage.delete` job deletes later, as for a deleted portal. Admins see a logo at `…/logos/{logoId}/content`.
- **Branding** (`GET /portal/{slug}/branding`): name, brand color and logo (`url`, `width`, `height`) of a published portal, or of an unpublished one for a tenant admin (preview); `404` otherwise. Answered whatever the portal asks of visitors, so its sign-in and tracking pages show whose portal it is. `GET /portal/{slug}/logo` answers `303` to a presigned URL of the image (`Cache-Control: private, max-age=300`; the `v` parameter, the logo's id, changes the address when the logo changes).
- **Theme**: the Material 3 scheme of the brand color is derived at runtime by `portalThemeVariables` (`ui/src/lib/theming/portal-theme.ts`, `SchemeTonalSpot` of `@material/material-color-utilities`): every `--mat-sys-*` color role as `light-dark(<light>, <dark>)`, so the page follows the visitor's light or dark scheme. `applyPortalTheme` sets them on an element, `clearPortalTheme` removes them. The entry point `ui/portal-theme` keeps the color library out of the initial bundles: the portal loads it only for a portal with a brand color. Its unit tests check the contrast of text roles (WCAG AA) for brand colors of every kind; the e2e test runs axe on a branded portal in light and dark.
- **Quotas** (`api::portal_quota`): a middleware on the whole router counts each request to `/api/v1/portal/<slug>/…` (not the internal API) in two Valkey buckets of one minute: the portal's (`portal:{tenant}:{slug}:{window}`) and the tenant's, all portals together (`portal-tenant:{tenant}:{window}`). Limits: `PORTAL_RATE_LIMIT_PER_MINUTE` (300 by default), which a portal may override in its General tab (`rateLimitPerMinute`, 1 to 100000; `null` for the default), and `PORTAL_TENANT_RATE_LIMIT_PER_MINUTE` (1000). Before them, the request counts for its address, on every portal (`portal-address:{ip}:{window}`, `PORTAL_ADDRESS_RATE_LIMIT_PER_MINUTE`, 120): over it, it is refused without counting for the portal. Unknown portals of a tenant share one counter. Over any limit, `429 too_many_requests` with `Retry-After`; every answer carries `RateLimit-Limit`, `RateLimit-Remaining` and `RateLimit-Reset` of the bucket with the fewest requests left. A portal's limit is cached 30 seconds per process. The middleware lets requests through when Valkey or the database fails: quotas protect the service, they never close it.
- **Appearance tab** (`app/portals/portal-appearance-tab.ts`, rules in `portal-appearance.ts`): the default theme, five presets or any color (hex field and native color picker); the logo uploaded with `AttachmentUploader.uploadPortalLogo`, then polled until scanned (`LOGO_SCAN_POLL`); the welcome text in French and English; a preview of the portal in light and dark (`color-scheme` on each pane, themed with `applyPortalTheme`).

### The portal application

- The routes of a portal are children of `:slug` (`site/portal-site-page.ts`), which loads the portal, shows why it does not open, and keeps it in `CurrentPortal` for the shell and the pages. Child routes read `slug` as an input: the router passes parameters down (`paramsInheritanceStrategy: 'always'`).
- The account pages (`account/`: `sign-in`, `sign-up`, `accept-invitation`, `verify-email`, `magic-link`, `forgot-password`, `reset-password`) are top-level `:slug/<page>` routes, outside `PortalSitePage`: they open for visitors the portal does not let in yet. They read the portal's name and whether it takes sign-ups from `GET /portal/{slug}/entrance`.
- "Sign in" leads to the portal's sign-in page (`CurrentPortal.signInHref`); a member of the organization goes on from there to the application's sign-in page at `/sign-in` (a full address), which goes back to a `/portal/…` return address with a full page load (`AuthService.follow`). The return address is kept within the portal (`returnPath`).
- Custom fields use the shared `ui-field-input` (`ui/field-input`, an entry point of its own so that its Material modules stay out of the initial bundles) and the helpers of `ui/src/lib/forms/custom-fields.ts`; the application wraps it with its people pickers. API errors land on their fields with `placeApiErrors`.
- Files picked on the form are uploaded once the request exists (`AttachmentUploader.uploadToRequest`); those that fail are named on the request's page.
- Without an account (L13-US05), the form asks for an email and holds a honeypot `website` field (off-screen, `aria-hidden`, out of the tab order); on sending, it takes a captcha challenge and solves it with `CaptchaSolver` (`anonymous/`): a Web Worker (`captcha.worker.ts`, compiled with `tsconfig.worker.json`) running the in-house SHA-256 of `proof-of-work.ts`, or slices in the page where workers are missing. Its unit tests pin known SHA-256 vectors and nonces computed independently. Files are left out: the tracking page cannot upload.
- The shell (`app.ts`) shows the portal's logo (alternative text "Logo of <name>") or an icon, and themes the whole page (`document.documentElement`, overlays included) from `CurrentPortal.appearance`, which `GET /portal/{slug}/branding` feeds on every page of the portal; leaving the portal gives the product's theme back.
- The tracking page (`tracking/`, `:slug/track?token=…`) is a top-level route like the account pages: the link works whatever the portal asks of visitors. It sends the token in request bodies only, and downloads a file through the address `…/tracking/attachments/{id}/content` returns.

