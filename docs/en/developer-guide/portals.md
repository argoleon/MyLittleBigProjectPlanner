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
| Visitor | `backend/crates/api/src/tenant.rs` | `PortalTx`: the tenant, and the member signed in if any |
| Screens | `web/projects/app/src/app/portals/` | Administration |
| Screens | `web/projects/portal/src/app/` | The portal: shell (`app.ts`), the portal open (`current-portal.ts`, `site/`), its request pages (`requests/`) |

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
- Invitations are stored with the external accounts (L13-US04); until then nobody is invited.

`PortalTx` treats a missing, ended or half-open session (two-step verification pending) as no account, and accepts external members, which `TenantTx` refuses. A new requester endpoint takes a `PortalTx`, finds the portal by its slug and calls `access` before anything else.

## Settings rules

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

A requester signed in submits and follows requests (L13-US03); requests without an account come with L13-US05. Every endpoint takes a `PortalTx`, calls `access`, then needs a member (`401 portal.sign_in_required` otherwise).

- **Submitting** (`POST /api/v1/portal/{slug}/requests`, `Idempotency-Key`): the request type must be available on the portal (`unavailable` on `requestTypeId` otherwise). Its form is resolved now, and `domain::request_types::check_submission` refuses a field the form does not hold (`not_offered`) and a required one left out (`required`). The ticket is then created as the application creates one (`api::issues::insert`: validation, `issue.created` event, history, watchers), with the requester as reporter and the origin `portal` in its history. An archived project refuses requests (`node.archived`).
- **My requests** (`GET …/requests`): every ticket the requester reported in the portal's project, newest first, whatever portal or screen created it (`infra::issues::reported_in`).
- **A request** (`GET …/requests/{key}`): only a ticket of the portal's project reported by the requester (`domain::portals::reaches_request`); any other is a 404. Its status is the public label; its comments are the public ones only, never deleted ones; its attachments all, downloadable once clean.
- **Replying** (`POST …/comments`): always public, without mentions (`mentions_not_allowed`), done requests included.
- **Files** (`POST …/attachments`, then `…/uploaded`, then `GET …/content`): the same presigned upload and antivirus scan as in the application (`api::issue_attachments::{announce, complete, download_url}`), the requester completing only their own uploads.

`GET /api/v1/portal/{slug}` tells the portal who is signed in (`viewer`: name, internal or not), or `null`.

### The portal application

- The routes of a portal are children of `:slug` (`site/portal-site-page.ts`), which loads the portal, shows why it does not open, and keeps it in `CurrentPortal` for the shell and the pages. Child routes read `slug` as an input: the router passes parameters down (`paramsInheritanceStrategy: 'always'`).
- The portal is served under `/portal/`, the application's sign-in page at `/sign-in`: links to sign in are full addresses (`CurrentPortal.signInHref`), and the application goes back to a `/portal/…` return address with a full page load (`AuthService.follow`).
- Custom fields use the shared `ui-field-input` (`ui/field-input`, an entry point of its own so that its Material modules stay out of the initial bundles) and the helpers of `ui/src/lib/forms/custom-fields.ts`; the application wraps it with its people pickers. API errors land on their fields with `placeApiErrors`.
- Files picked on the form are uploaded once the request exists (`AttachmentUploader.uploadToRequest`); those that fail are named on the request's page.

