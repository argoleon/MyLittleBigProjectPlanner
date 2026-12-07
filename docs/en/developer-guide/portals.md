# Request portals

A portal (specification §11) is attached to a project and reached by requesters at `/portal/<slug>` on the tenant's host. Tenant admins manage portals in the internal application; requesters use the `portal` Angular application, served by nginx under `/portal/`.

| Layer | File | Holds |
| --- | --- | --- |
| Rules | `backend/crates/domain/src/portals.rs` | Slug and settings validation, options allowed by a visibility, the access decision |
| Table | `backend/migrations/20270101000001_portals.sql` | `portal`, its slug unique per tenant, the visibility constraints |
| SQL | `backend/crates/infra/src/portals.rs` | List, find by id or slug, create, update, publish, delete |
| HTTP | `backend/crates/api/src/portals.rs` | `/api/v1/portals` (administration), `GET /api/v1/portal/{slug}` (requesters) |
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
