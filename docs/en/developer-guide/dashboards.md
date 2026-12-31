# Dashboards

A dashboard (specification §13) is a page of gadgets laid out on a grid. In L14-US01 each member has personal dashboards that only they see; L14-US02 adds the gadgets fed by a query (filter results, counter, chart); L14-US03 the sprint burndown and the workload mini-heatmap; L14-US04 sharing, with members, groups, teams or the whole organization, as viewer or editor.

| Layer | File | Holds |
| --- | --- | --- |
| Rules | `backend/crates/domain/src/dashboards.rs` | Grid size, limits, gadget kinds and their default size, name, gadget and layout validation, shares and access (who reads, edits, shares, deletes), which dashboard opens |
| Tables | `backend/migrations/20270108000001_dashboards.sql`, `20270109000001_dashboard_shares.sql` | `dashboard`, `gadget` (position unique per dashboard, deferred), `dashboard_last_viewed`, `dashboard_share` |
| SQL | `backend/crates/infra/src/dashboards.rs` | Dashboards seen by a member and their role, gadgets, layouts, shares and share candidates, the last one viewed, a member's private dashboards removed, real-time signals |
| Counts | `backend/crates/domain/src/query/group.rs`, `backend/crates/infra/src/search/counts.rs` | What a field counts by (value, period, range), the biggest values kept and the rest summed; the SQL of the counts and their labels |
| HTTP | `backend/crates/api/src/dashboards.rs`, `backend/crates/api/src/search.rs` | `/api/v1/dashboards/…`, `POST /api/v1/search/aggregate` |
| Screens | `web/projects/app/src/app/dashboards/` | The page (`dashboards-page`), the grid (`dashboard-grid`), the gadgets (`my-tickets-gadget`, `filter-results-gadget`, `counter-gadget`, `chart-gadget`, `burndown-gadget`, `workload-heatmap-gadget`), their settings (`gadget-settings-dialog`), sharing (`share-dashboard-dialog`, the labels in `dashboard-sharing.ts`), the layout helpers (`dashboard-layout.ts`), the chart's labels (`count-slices.ts`) |
| Chart | `web/projects/ui/src/lib/charts/count-chart.ts` | `ui-count-chart`: bars or a ring in SVG, or the same counts as a table |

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
| `PUT /dashboards/home` | Chooses the member's home page (`null`: none), kept in `dashboard_home`; `GET /dashboards` returns it as `homeId`, or `null` when they do not see that dashboard. The home page (`web/projects/app/src/app/home`) shows it read only, with the same grid. |

The page applies a move or a resize at once (`local` layout), then saves it. Writes go one after another, each with the version the previous one returned, so quick changes do not conflict with each other. A `412` (another tab or window) stops the editing and shows a banner with a Reload button: the page never overwrites a change made elsewhere.

From the keyboard, each gadget's menu moves it earlier or later and makes it wider, narrower, taller or shorter. A live region announces the new position or size, and the focus returns to the gadget's menu.

## Sharing

A dashboard is shared from its Share dialog. Each share names a target and gives a role:

| Target | Who it reaches |
| --- | --- |
| `member` | One active member of the tenant. |
| `group` | The members of a group, as the group changes. |
| `team` | The members linked to the team's active resources, as the team changes. |
| `organization` | Every member of the tenant. |

| Role | May |
| --- | --- |
| `viewer` | Read the dashboard. |
| `editor` | Also rename it, add, configure, move and remove its gadgets, and add, change and revoke its shares. |

- A reader reached by several shares gets the strongest role (`domain::dashboards::access`); the owner has every right.
- Only the owner deletes a dashboard. A tenant admin may also delete one they see once it is shared (its owner may have left).
- The owner is never a share target (`targetId`: `owner`); one share per target (`target`: `duplicate`); 50 shares at most (`409 dashboard.share_limit`).
- `POST /dashboards/{id}/shares`, `PUT` and `DELETE /dashboards/{id}/shares/{shareId}` follow the rules of every write (`If-Match`, the whole dashboard back). Revoking the share that gave the member access answers `204`: the page then opens another dashboard.
- `GET /dashboards/share-candidates?search=` lists active members, groups and teams by name, for the dialog; any member may call it.
- The dashboard returns `access` (`owner`, `editor`, `viewer`), `canEdit`, `canShare`, `canDelete` and its `shares`; the list returns `access` and `shared` per dashboard. The selector shows "My dashboards" and "Shared with me" apart; the line under the title says whose dashboard it is, read only for a viewer, and whom it is shared with.
- A share gives the layout, never the data: every gadget reads its tickets, saved filter, board or team with the reader's own rights. A saved filter or board the reader does not see shows as unavailable to them only.

## Gadgets

A gadget kind is declared in `domain::dashboards::GadgetKind` (its key, default size and settings) and in `GADGET_CATALOG` on the screen side, with a component in the grid's `@switch`.

- **My tickets** (`my_tickets`): the unresolved tickets assigned to the member, the most urgent first. It runs `assignee = currentUser() AND statusCategory != done ORDER BY priority DESC, updated DESC` through the search (shown in `GadgetView.query`), so it only lists tickets the member may see. It shows 20 and links to the search for the rest.
- **Filter results** (`filter_results`, 2 × 2): the tickets of its query in a `mat-table`, with the columns chosen (`columns`, 1 to 8 of `key`, `summary`, `type`, `status`, `priority`, `assignee`, `reporter`, `project`, `dueDate`, `startDate`, `createdAt`, `updatedAt`) and `pageSize` rows per page (5, 10 or 20). Pages follow the search's cursors; the first page gives the total.
- **Counter** (`counter`, 1 × 1): how many tickets its query finds, in large figures, linking to the search.
- **Chart** (`chart`, 2 × 2): the tickets counted per value of a field (`groupBy`), in bars or a ring (`chart`), the `limit` biggest values (5 to 20) and the rest as "Others". A button shows the same counts as a table, the equivalent for screen readers.
- **Sprint burndown** (`burndown`, 2 × 2): the active sprint of a Scrum board (`boardId`), in the points or hours the board counts. It reuses `ui-burndown-chart` and the reports' summary sentence, with a button for the table of days; "Detail" opens the board on its reports (`/boards/{id}?view=reports`). Without an active sprint it says so and links to the board.
- **Team workload** (`workload_heatmap`, 2 × 2): a team's (`teamId`) occupation rate per resource and week, over `weeks` weeks from the current one (2 to 12, 4 by default), with a row of averages. It reuses the full heatmap's model (`workload/heatmap-model.ts`: levels, rates, descriptions) and its `--app-load-*` tokens, and is itself a data table, each cell described in full to screen readers. Its link opens the full heatmap on the team and week.
- A burndown or mini-heatmap 1 column wide or 1 row high shows its key figure instead (`compact()`): what remains of what was committed and the sprint's end; this week's average rate and the overload count. A button shows the table.
- An unknown kind (one retired from the catalog) shows as a placeholder that can still be removed.

### Where a gadget's tickets come from

The settings of the three gadgets above hold either a `query` of their own or the `filterId` of a saved filter (not both). The query is parsed and checked on save (`query.invalid` with its position, like the search), so an invalid query is shown in the settings dialog and nothing is saved.

A gadget follows its saved filter: `GadgetView.query` is the filter's current query, `GadgetView.filter` its id and name. When the filter is deleted or no longer shared with the member, `filterUnavailable` is `true` and the gadget says so instead of running anything; its settings let the member pick another source. Every search goes through the search API, so a gadget only shows tickets the member may see.

Settings are stored in full, with their defaults (`columns`, `pageSize`, `limit`). Fields of another kind are refused (`settings: invalid`), and so is a chart field that cannot be counted.

### The board or team of a gadget

A burndown's board must be a Scrum board the member sees (`settings.boardId`: `not_found`, `not_scrum`); a mini-heatmap's team must exist (`settings.teamId`: `not_found`), its `weeks` be 2 to 12 (`out_of_range`). The dashboard resolves them on every read, for its reader:

- `GadgetView.board` (`id`, `name`, `estimation`) and `GadgetView.team` (`id`, `name` in the `Accept-Language` language);
- `boardUnavailable` once the board is gone, no longer Scrum, or no longer seen; `teamUnavailable` once the team is deleted. The gadget then says so and its settings let the member pick another.

Their data comes from the existing endpoints, read with the member's own rights: `GET /boards/{id}/sprints?state=open` (the active sprint comes first), then `GET /sprints/{id}/burndown`; `GET /workload/heatmap?scale=week&teamId=`. Time on tickets the member does not see, such as a confidential project's, counts in the rates and shows as busy time without detail (`hidden`).

### Counts: `POST /api/v1/search/aggregate`

`{ query, groupBy: { field, period?, width? }, limit? }` counts the tickets of `query` the member may see per value of `field` (the query's `ORDER BY` is ignored). Labels come in the `Accept-Language` language.

| Field | Counted per |
| --- | --- |
| `status`, `statusCategory`, `type`, `priority`, `assignee`, `reporter`, `project`, `sprint`, `fixVersion`, `late` | value (statuses carry their `category`, for their color) |
| `created`, `updated`, `due`, `start` | `period`: `day`, `week` (from Monday) or `month`, in the member's time zone for instants |
| Custom single and multi select, cascading select (first level), user, group, checkbox, labels | value (a ticket with several values counts once per value) |
| Custom date and date-time | `period` |
| Custom number | ranges of `width` |

Long texts, keys, URLs and links cannot be counted (`not_groupable`). Tickets without a value fall in a bucket whose `value` is `null` ("None"). The answer keeps the `limit` biggest values (1 to 50, 10 by default) in `buckets`, sums the rest in `others` and gives the `total`. Ordered fields (statuses, priorities, dates, ranges) keep their natural order, the others go from the biggest count down.

The screen names dates and ranges itself, from `value`, `period` and `width`, in the member's locale.

### Colors

Charts take their colors from tokens only: `--app-status-*-bar` for statuses, `--app-chart-1` to `--app-chart-8` in turn for other values, `--app-chart-others` for "Others" (`_app-tokens.scss`, light and dark).

### Real time

The page listens to the real-time events (`Realtime.events`, L05-US08). After a ticket event or a `resync`, it waits until 2 seconds pass without another (`REFRESH_DELAY_MS`), then bumps a `refresh` counter that each gadget follows to read its tickets again (the burndown and the mini-heatmap read theirs again too). The page itself is not reloaded and the dashboard is not read again. Notification events are ignored.

Every write to a dashboard also queues a `dashboard` signal (`infra::dashboards::signal`, published by the worker like the others): its `dashboardId` and a `kind`, `dashboard.updated` (layout, gadgets), `dashboard.renamed`, `dashboard.shared` (shares) or `dashboard.deleted`. It reaches every browser of the tenant, but names the dashboard only: each page reads it again with its member's rights. The page showing that dashboard reads it again 500 ms after the last signal (`RELOAD_DELAY_MS`), unless a change of its own is being saved (a `412` then tells the conflict); it reads the selector's list again for any kind but `dashboard.updated`. A reader whose share was revoked gets `404`, and the page says the dashboard is no longer available.

## Data and privacy

- `dashboard.owner_id` is nulled when the account goes.
- Removing a member from the organization, or erasing them (GDPR), deletes their last-viewed and home page rows, the shares naming them and their dashboards shared with no one (`infra::dashboards::delete_private_of`, the erasure step `dashboards`). Their shared dashboards stay, shown under their former name; editors keep changing them.
- A group, team or member that goes takes its shares with it (cascades).
- Row-Level Security isolates tenants; within a tenant, a dashboard shared with no one is read and changed by its owner only (others get `404`).
