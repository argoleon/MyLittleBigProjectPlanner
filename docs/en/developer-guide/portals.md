# Request portals

A portal (specification §11) is attached to a project and reached by requesters at `/portal/<slug>` on the tenant's host. Tenant admins manage portals in the internal application; requesters use the `portal` Angular application, served by nginx under `/portal/`.

| Layer | File | Holds |
| --- | --- | --- |
| Rules | `backend/crates/domain/src/portals.rs` | Slug and settings validation, options allowed by a visibility, the access decision |
| Rules | `backend/crates/domain/src/request_types.rs` | Fields a form may hold, request type validation, forms resolved against the configuration, public status labels |
| Table | `backend/migrations/20270101000001_portals.sql` | `portal`, its slug unique per tenant, the visibility constraints |
| Table | `backend/migrations/20270102000001_request_types.sql` | `request_type` (its issue type checked by trigger), `portal_status_label` |
| SQL | `backend/crates/infra/src/portals.rs`, `request_types.rs` | Portals; request types (limit, order, project lock) and status labels |
| HTTP | `backend/crates/api/src/portals.rs`, `request_types.rs` | `/api/v1/portals/…` (administration), `GET /api/v1/portal/{slug}[/request-types]` (requesters) |
| Visitor | `backend/crates/api/src/tenant.rs` | `PortalTx`: the tenant, and the member signed in if any |
| Screens | `web/projects/app/src/app/portals/`, `web/projects/portal/src/app/site/` | Administration; the portal opened by its address |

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
