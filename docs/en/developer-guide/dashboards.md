# Dashboards

A dashboard (specification §13) is a page of gadgets laid out on a grid. In L14-US01 each member has personal dashboards that only they see; sharing and the other gadgets come with the next stories.

| Layer | File | Holds |
| --- | --- | --- |
| Rules | `backend/crates/domain/src/dashboards.rs` | Grid size, limits, gadget kinds and their default size, name, gadget and layout validation, who edits, which dashboard opens |
| Table | `backend/migrations/20270108000001_dashboards.sql` | `dashboard`, `gadget` (position unique per dashboard, deferred), `dashboard_last_viewed` |
| SQL | `backend/crates/infra/src/dashboards.rs` | Dashboards and their gadgets, layouts, the last one viewed, a member's private dashboards removed |
| HTTP | `backend/crates/api/src/dashboards.rs` | `/api/v1/dashboards/…` |
| Screens | `web/projects/app/src/app/dashboards/` | The page (`dashboards-page`), the grid (`dashboard-grid`), the gadgets (`my-tickets-gadget`), the layout helpers (`dashboard-layout.ts`) |

## The grid

- The grid has 4 columns. A gadget is 1 to 4 columns wide and 1 to 3 rows high.
- Gadgets flow in the order of their `position` (0, 1, 2…), left to right then top to bottom, as CSS grid places them.
  - There is no x/y: moving a gadget changes its place in the order.
  - The grid keeps the DOM order (no `dense` packing), so the visual order is the reading order.
- On narrow screens, container queries drop the grid to 2 columns, then 1. A gadget wider than the grid is clamped to it.
- A dashboard holds at most 30 gadgets; a member owns at most 50 dashboards (`409 dashboard.gadget_limit`, `409 dashboard.limit`).

## Writes

Every write sends `If-Match` with the dashboard's `version` and gets the whole dashboard back, with its new version. A stale version gets `412`.

| Request | Does |
| --- | --- |
| `PUT /dashboards/{id}` | Renames, and saves the layout: every gadget of the dashboard, in its new order, with its size. A list that is not exactly the dashboard's gadgets is a `400 validation_failed` on `gadgets`. |
| `POST /dashboards/{id}/gadgets` | Adds a gadget at the end, at its kind's default size unless given. `settings` must suit the kind (an empty object for `my_tickets`). |
| `PUT` / `DELETE /dashboards/{id}/gadgets/{gadgetId}` | Changes a gadget's title, size or settings; removes it, the others renumbered. |
| `PUT /dashboards/last-viewed` | Records the dashboard the member opened; `GET /dashboards` returns it as `openingId`, else the first one. |

The page applies a move or a resize at once (`local` layout), then saves it. Writes go one after another, each with the version the previous one returned, so quick changes do not conflict with each other. A `412` (another tab or window) stops the editing and shows a banner with a Reload button: the page never overwrites a change made elsewhere.

From the keyboard, each gadget's menu moves it earlier or later and makes it wider, narrower, taller or shorter. A live region announces the new position or size, and the focus returns to the gadget's menu.

## Gadgets

A gadget kind is declared in `domain::dashboards::GadgetKind` (its key, default size and settings) and in `GADGET_CATALOG` on the screen side, with a component in the grid's `@switch`.

- **My tickets** (`my_tickets`): the unresolved tickets assigned to the member, the most urgent first. It runs `assignee = currentUser() AND statusCategory != done ORDER BY priority DESC, updated DESC` through the search (shown in `GadgetView.query`), so it only lists tickets the member may see. It shows 20 and links to the search for the rest.
- An unknown kind (one retired from the catalog) shows as a placeholder that can still be removed.

## Data and privacy

- `dashboard.owner_id` is nulled when the account goes.
- Removing a member from the organization, or erasing them (GDPR), deletes their private dashboards and their last-viewed rows (`infra::dashboards::delete_private_of`, the erasure step `dashboards`).
- Row-Level Security isolates tenants; within a tenant, only the owner reads or changes a private dashboard (others get `404`).
