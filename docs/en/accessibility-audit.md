# Accessibility audit (RGAA 4.1.2)

Before the first production release, the internal application and the request portal were audited against RGAA 4.1.2, the French accessibility framework, which applies WCAG 2.1 level AA (L17-US04, specification §19). This page records the sample, the method, the result of each criterion and the fixes; the [accessibility statement](accessibility-statement.md) sums it up for users.

- **Date and version**: 2026-12-21, branch `feature/L17-US04-rgaa-accessibility` from `develop` (v0.16.0 and the L17 stories before it).
- **Method**: axe-core (WCAG 2.1 A and AA rules) on every route of the application and the portal, in light and dark modes, in French and English, on the production stack with real data; the pages read in one dimension at 320 px wide and with the text spacing of criterion 10.12; the seven key tasks with the keyboard alone, checking a visible focus at each step; a review of the code criterion by criterion; axe-core's landmark rules once on every route. A screen reader pass with Orca follows (see below).
- **Outcome**: 74 criteria met, 1 not met, 31 not applicable: **98.7%** of the applicable criteria are met. The application is **partially compliant**. Each fix came with a test that failed before it.

## Sample

| | Screen | Address |
| --- | --- | --- |
| E01 | Sign in | `/sign-in` |
| E02 | Home | `/` |
| E03 | Ticket | `/issues/:key` |
| E04 | Kanban board | `/boards/:id` |
| E05 | Gantt | `/gantt` |
| E06 | Workload heatmap | `/workload/heatmap` |
| E07 | Search | `/search` |
| E08 | Dashboard | `/dashboards/:id` |
| E09 | My account | `/account` |
| E10 | Portal settings | `/portals/:id/general` |
| E11 | Accessibility statement | `/accessibility` |
| E12 | Portal home | `/portal/:slug` |
| E13 | Portal request form | `/portal/:slug/new/:requestTypeId` |
| E14 | Portal request | `/portal/:slug/requests/:key` |
| E15 | Portal sign-in | `/portal/:slug/sign-in` |

The automated checks cover every route, not only the sample (`web/e2e/a11y-routes.json`).

## Automated checks

| | |
| --- | --- |
| `web/e2e/a11y-routes-stack.spec.ts` | Every route × light and dark × French and English: no axe-core violation. The pages marked `reflow`: no horizontal scrolling nor text cut at 320 px (10.11), and with the text spacing of 10.12. |
| `web/e2e/keyboard-stack.spec.ts` | Sign in, create a ticket, move a Kanban card, assign a resource, read the heatmap and its table, reschedule on the Gantt, send a portal request: keyboard only, a visible focus at each step. |
| `app.routes.spec.ts` (app and portal) | Fails when a route is missing from the sweep, or listed there but gone. |
| Unit tests | `axeViolations` and `landmarkViolations` (`ui/testing`) in the components' specs. |

Run them on the local production stack: `just compose-up`, then `just compose-e2e a11y-routes-stack keyboard-stack`. The CI runs them in the `deploy` job.

## Results by theme

| Theme | Met | Not met | Not applicable |
| --- | --- | --- | --- |
| 1. Images | 6 | 0 | 3 |
| 2. Frames | 0 | 0 | 2 |
| 3. Colors | 3 | 0 | 0 |
| 4. Multimedia | 0 | 0 | 13 |
| 5. Tables | 4 | 0 | 4 |
| 6. Links | 2 | 0 | 0 |
| 7. Scripts | 5 | 0 | 0 |
| 8. Mandatory elements | 9 | 0 | 1 |
| 9. Structure | 3 | 0 | 1 |
| 10. Presentation | 13 | 0 | 1 |
| 11. Forms | 13 | 0 | 0 |
| 12. Navigation | 9 | 0 | 2 |
| 13. Consultation | 7 | 1 | 4 |
| **Total** | **74** | **1** | **31** |

## Grid

Criterion titles are short summaries; see the [RGAA 4.1.2](https://accessibilite.numerique.gouv.fr/methode/criteres-et-tests/) for their full text and tests. C: met, NC: not met, NA: not applicable.

### 1. Images

| Criterion | Summary | Result | Evidence |
| --- | --- | --- | --- |
| 1.1 | Each image conveying information has a text alternative | C | Material Symbols icons are `aria-hidden` next to a visible or `aria-label` text; the portal logo, the two-step QR code and the charts (`role="img"` with a summary) have alternatives; axe-core `image-alt`, `svg-img-alt`, `role-img-alt` on every route. |
| 1.2 | Each decorative image is ignored by assistive technologies | C | Icons `aria-hidden="true"`; attachment thumbnails and the logo sample `alt=""`, their name being written next to them. |
| 1.3 | Each text alternative is relevant | C | “Logo of {portal}”, “QR code to scan with your authenticator app”, chart summaries giving the figures. |
| 1.4 | A CAPTCHA or test image has an alternative identifying its nature | NA | The portal’s anti-robot check is an invisible proof of work: no image. |
| 1.5 | A CAPTCHA has an alternative way of access | NA | No CAPTCHA to solve (see 1.4). |
| 1.6 | An image conveying information has a detailed description if needed | C | Burndown, velocity and count charts are followed by their data table; the Gantt and the heatmap have an equivalent table view. |
| 1.7 | Each detailed description is relevant | C | The tables give every value the drawing shows. |
| 1.8 | Text images are replaced by styled text | C | No text image; portal logos are logotypes, outside the criterion. |
| 1.9 | Image captions are linked to their image | NA | No captioned image. |

### 2. Frames

| Criterion | Summary | Result | Evidence |
| --- | --- | --- | --- |
| 2.1 | Each frame has a title | NA | No frame (`iframe`). |
| 2.2 | Each frame title is relevant | NA | No frame. |

### 3. Colors

| Criterion | Summary | Result | Evidence |
| --- | --- | --- | --- |
| 3.1 | Information is not conveyed by color alone | C | Statuses, types and priorities are written; the heatmap prints each load and marks an overload with an outline; required fields carry an asterisk and `aria-required`; errors are written. |
| 3.2 | Text contrast is sufficient | C | axe-core `color-contrast` on every route, light and dark; text drawn on the Gantt and heatmap canvases uses M3 tone pairs at least 50 apart, which ensures 4.5:1. |
| 3.3 | Interface components and graphics conveying information are contrasted | C | Field outlines use M3 `outline` (3:1 at least); the focus indicator is 3 px of `primary`; chart and heatmap information is also given as text. |

### 4. Multimedia

| Criterion | Summary | Result | Evidence |
| --- | --- | --- | --- |
| 4.1 | Pre-recorded media have a transcript or audio description | NA | No audio or video in the interface; media attached by users are their content. |
| 4.2 | Their transcript or audio description is relevant | NA | No audio or video in the interface; media attached by users are their content. |
| 4.3 | Synchronized media have captions | NA | No audio or video in the interface; media attached by users are their content. |
| 4.4 | Their captions are relevant | NA | No audio or video in the interface; media attached by users are their content. |
| 4.5 | Pre-recorded media have a synchronized audio description | NA | No audio or video in the interface; media attached by users are their content. |
| 4.6 | Their audio description is relevant | NA | No audio or video in the interface; media attached by users are their content. |
| 4.7 | Each time-based medium is identified | NA | No audio or video in the interface; media attached by users are their content. |
| 4.8 | Non-time-based media have an alternative | NA | No audio or video in the interface; media attached by users are their content. |
| 4.9 | Their alternative is relevant | NA | No audio or video in the interface; media attached by users are their content. |
| 4.10 | Automatic sound can be controlled | NA | No audio or video in the interface; media attached by users are their content. |
| 4.11 | Media can be controlled with the keyboard and a pointer | NA | No audio or video in the interface; media attached by users are their content. |
| 4.12 | Non-time-based media work with assistive technologies | NA | No audio or video in the interface; media attached by users are their content. |
| 4.13 | Media work with assistive technologies | NA | No audio or video in the interface; media attached by users are their content. |

### 5. Tables

| Criterion | Summary | Result | Evidence |
| --- | --- | --- | --- |
| 5.1 | A complex data table has a summary | NA | No complex table: every table has one row of column headers. |
| 5.2 | Its summary is relevant | NA | See 5.1. |
| 5.3 | A layout table stays understandable when linearized | NA | No layout table. |
| 5.4 | A data table’s title is associated with it | C | A `caption`, an `aria-label` or an `aria-labelledby` on every table. Fixed: the closed sprint’s scope table had none. |
| 5.5 | A data table’s title is relevant | C | Titles name the content, such as the sprint’s name for its scope. |
| 5.6 | Headers are declared | C | `mat-table` headers are `th`; the heatmap table declares its row headers (`scope="row"`); the Gantt grid declares its column headers and names each row after its ticket. |
| 5.7 | Cells are associated with their headers | C | Simple tables: header cells by row and column (axe-core `td-headers-attr`, `th-has-data-cells`). |
| 5.8 | A layout table uses no data table element | NA | No layout table. |

### 6. Links

| Criterion | Summary | Result | Evidence |
| --- | --- | --- | --- |
| 6.1 | Each link is explicit | C | Link texts name their target; icon links have an `aria-label` naming it. |
| 6.2 | Each link has a name | C | axe-core `link-name` on every route. |

### 7. Scripts

| Criterion | Summary | Result | Evidence |
| --- | --- | --- | --- |
| 7.1 | Each script is compatible with assistive technologies | C | Material and CDK components with their ARIA patterns; the heatmap (`application` then a table), the Gantt (`grid`) and the Kanban move menu follow ARIA patterns. Fixed: the focus was lost after moving a Kanban card and after closing the heatmap’s panel. To confirm with Orca. |
| 7.2 | Each script alternative is relevant | C | The table views of the Gantt and the heatmap give the same information and actions. |
| 7.3 | Each script can be controlled with the keyboard and any pointer | C | The 7 key tasks are completed with the keyboard alone (`keyboard-stack.spec.ts`); every drag and drop has a menu or button alternative. |
| 7.4 | The user controls changes of context | C | Fixed: an arrow key on a closed select switched the organization or the dashboard, or saved a preference; these selects now act only on a choice in their open list. |
| 7.5 | Status messages are rendered by assistive technologies | C | `role="status"` and `role="alert"` regions, snack bars and `LiveAnnouncer`. Fixed: moving a Kanban card said nothing. To confirm with Orca. |

### 8. Mandatory elements

| Criterion | Summary | Result | Evidence |
| --- | --- | --- | --- |
| 8.1 | Each page has a document type | C | `<!doctype html>`. |
| 8.2 | The generated code is valid | C | Angular templates compiled in strict mode; axe-core finds no duplicate id, bad nesting of lists or tables, nor invalid ARIA on any route. |
| 8.3 | The default language is present | C | `<html lang>` set from the interface language (checked by the sweep). |
| 8.4 | The default language is relevant | C | `fr` or `en`, as chosen. |
| 8.5 | Each page has a title | C | Every route declares a translated title. |
| 8.6 | Each page title is relevant | C | “Page · product” or “Page · portal”. |
| 8.7 | Each change of language is indicated | C | Language names carry their own `lang`. |
| 8.8 | The language change code is valid and relevant | C | `fr`, `en`. |
| 8.9 | Tags are not used for presentation only | C | Presentation in CSS only. |
| 8.10 | Changes of reading direction are indicated | NA | Left-to-right languages only. |

### 9. Structure

| Criterion | Summary | Result | Evidence |
| --- | --- | --- | --- |
| 9.1 | Information is structured by headings | C | One `h1` per page (the sweep waits for it), sections in `h2` and `h3`. |
| 9.2 | The document outline is coherent | C | `header`, `nav`, `main`, `footer`. Fixed: the bell and the account menu were in `main`; the drawer’s product name and organization were outside every landmark, its list a second navigation. |
| 9.3 | Each list is structured | C | `ul`, `ol` or `role="list"`; axe-core `list`, `listitem`. |
| 9.4 | Each quotation is indicated | NA | No quotation outside users’ rich text. |

### 10. Presentation

| Criterion | Summary | Result | Evidence |
| --- | --- | --- | --- |
| 10.1 | Style sheets control the presentation | C | No presentation attribute. |
| 10.2 | Visible information remains without style sheets | C | Content in the markup; icons are ligatures of their name. |
| 10.3 | Information remains understandable without style sheets | C | Reading order of the markup. |
| 10.4 | Text remains readable at 200% zoom | C | Checked at 320 px wide, a 400% zoom of 1280 px (see 10.11). |
| 10.5 | Text and background colors are declared together | C | Material tokens set both; the stored light or dark mode now applies on every page (it was ignored outside the main layout). |
| 10.6 | Links in text are visible otherwise than by color | C | Underlined (browser default kept). |
| 10.7 | The focus is visible | C | Fixed: Material’s strong focus indicators (3 px, `primary`) replace a faint state layer; the keyboard spec checks a visible focus on every element it reaches. |
| 10.8 | Hidden content is ignored by assistive technologies | C | `aria-hidden` and `cdk-visually-hidden` used as intended. |
| 10.9 | Information is not conveyed by shape, size or position alone | C | Positions and sizes (Gantt bars, Kanban columns) are written too. |
| 10.10 | Same, in the code | C | See 10.9. |
| 10.11 | Content reflows without horizontal scrolling at 320 px | C | Checked on 27 pages read in one dimension (tables, boards, Gantt and heatmap are two-dimensional). Fixed: series details, long selected values, a French label, the portal’s name, the auth cards’ margins. |
| 10.12 | Text spacing can be increased without loss | C | Checked on the same pages with the criterion’s spacing. Fixed: the navigation labels were cut. |
| 10.13 | Content shown on hover or focus can be controlled | C | Material tooltips: dismissed with Escape, kept while hovered. |
| 10.14 | CSS-only hover content is reachable by keyboard | NA | No content revealed by CSS on hover. |

### 11. Forms

| Criterion | Summary | Result | Evidence |
| --- | --- | --- | --- |
| 11.1 | Each field has a label | C | `mat-label`, or `aria-label` for fields in tables; axe-core `label`. |
| 11.2 | Each label is relevant | C | Labels name the value expected. |
| 11.3 | Labels of fields with the same function are consistent | C | Shared translation keys. |
| 11.4 | Each label is next to its field | C | Floating labels in the field. |
| 11.5 | Fields of the same nature are grouped | C | `fieldset` (token scopes), `role="radiogroup"`, `role="group"`. |
| 11.6 | Each group has a legend | C | `legend` or `aria-labelledby`. |
| 11.7 | Each legend is relevant | C | They name the group, such as “Scopes” for a token’s scopes. |
| 11.8 | Options of the same nature in a list are grouped | C | `mat-optgroup` with a label (dashboard selector). |
| 11.9 | Each button label is relevant | C | Icon buttons name their object (“Move PLAT-12”); axe-core `button-name`. |
| 11.10 | Input checks are used relevantly | C | Required fields marked, errors in `mat-error` tied by `aria-describedby`. Fixed: a hint of the resource dialog was outside its field. |
| 11.11 | Input checks suggest a correction | C | Errors say what is expected (“At least 12 characters”). |
| 11.12 | Data can be changed, checked or confirmed before it is sent | C | Deletions, revocations and erasure are confirmed in a dialog. |
| 11.13 | The purpose of a personal data field can be determined | C | `autocomplete` on email, name, password and one-time code fields. |

### 12. Navigation

| Criterion | Summary | Result | Evidence |
| --- | --- | --- | --- |
| 12.1 | Each set of pages has at least two navigation systems | C | Application: the menu and the search. Portal: a very small set of pages, every page reached from its home (particular case of the criterion). |
| 12.2 | Menus are in the same place on every page | C | One shell for the application, one frame for the portal. |
| 12.3 | The site map is relevant | NA | No site map. |
| 12.4 | The site map is reached the same way | NA | No site map. |
| 12.5 | The search engine is reached the same way | C | “Search” in the menu of every page. |
| 12.6 | Content regions can be reached or skipped | C | Landmarks `banner`, `navigation`, `main`, `contentinfo`, named when repeated (axe-core landmark rules in unit tests); see 9.2 for the fixes. |
| 12.7 | A skip link to the main content exists | C | Fixed: the portal had none; one shared component now. |
| 12.8 | The tab order is coherent | C | DOM order; focus restored after a dialog, a card move or a panel (fixes in 7.1). |
| 12.9 | Navigation has no keyboard trap | C | None met in the key tasks; dialogs keep the focus until they are closed, with Escape among others. |
| 12.10 | Single-key shortcuts can be controlled | C | Keys act only in the focused widget (Gantt, heatmap, calendar). |
| 12.11 | Content shown on hover, focus or activation is reachable by keyboard | C | Menus, panels and dialogs take the focus. |

### 13. Consultation

| Criterion | Summary | Result | Evidence |
| --- | --- | --- | --- |
| 13.1 | The user controls each time limit | **NC** | A session ends after 8 hours without activity (`SESSION_IDLE_MINUTES`), with no warning and no way to extend it. Administrators can raise it beyond 20 hours; a warning is planned. |
| 13.2 | No new window opens without the user’s action | C | Only the link to a portal from its settings, on click, which says it opens a new window. |
| 13.3 | Downloadable office documents have an accessible version | C | Exports come as XLSX and as CSV, plain text. |
| 13.4 | The accessible version gives the same information | C | Same columns and rows. |
| 13.5 | Cryptic content has an alternative | NA | None. |
| 13.6 | That alternative is relevant | NA | None. |
| 13.7 | Flashing content is used correctly | NA | None. |
| 13.8 | Moving or blinking content can be controlled | C | Only progress indicators while loading. |
| 13.9 | Content can be viewed in any orientation | C | No orientation lock. |
| 13.10 | Complex gestures have a simple alternative | C | Drag and drop (Kanban, backlog, dashboards, configuration lists, Gantt) has a menu, buttons or a dialog. |
| 13.11 | Pointer actions can be cancelled | C | Actions on release; a drag dropped back where it started changes nothing. |
| 13.12 | Motion-triggered features have another way | NA | None. |

## Fixes

| Criteria | What was wrong | Regression test |
| --- | --- | --- |
| 10.5 | The light or dark mode chosen was ignored on the pages outside the main layout (sign-in, passwords, consent). | `provide-material.spec.ts` |
| 10.7 | The focus was a faint state layer: Material's strong focus indicators now. | `keyboard-stack.spec.ts` |
| 7.1, 7.5, 12.8 | A Kanban card moved from its menu announced nothing and lost the focus. | `board-page.spec.ts` |
| 9.2, 12.6 | The notification bell and the account menu were in the main content, not the banner. | `app.spec.ts` (app) |
| 11.10 | The resource dialog's clear button and hint were outside their field. | `resources.spec.ts` |
| 7.1, 12.8 | Closing the heatmap's details panel lost the focus. | `heatmap-page.spec.ts` |
| 10.11 | At 320 px: a recurring series' details, long selected values, a French label, the portal's name and the auth cards' margins. | `a11y-routes-stack.spec.ts` |
| 12.7 | The portal had no skip link. | `app.spec.ts` (portal) |
| 5.4 | The scope table of a closed sprint had no title. | `backlog-view.spec.ts` |
| 10.12 | With wider text spacing, the navigation labels were cut. | `shell.spec.ts`, `a11y-routes-stack.spec.ts` |
| 9.2, 12.6 | The drawer's product name and organization were outside every landmark, its list a second navigation; the same for the sign-in pages' product name. | `shell.spec.ts`, `auth-layout.spec.ts` |
| 7.4 | An arrow key on a closed select switched the organization or the dashboard, or saved a preference or a share's role. | `menus.spec.ts`, `dashboards-page.spec.ts`, `account-page.spec.ts`, `share-dashboard-dialog.spec.ts` |
| — | No accessibility statement: a page in the application and in the portal, linked from every page. | `accessibility-statement.spec.ts`, `accessibility-page.spec.ts` |

## What is left

- **13.1, not met**: a session ends after 8 hours without activity with no warning (`SESSION_IDLE_MINUTES`, see `deploy/README.md`). A warning with a way to extend the session needs the API to tell the remaining time; it is planned. Until then, administrators can raise the limit beyond 20 hours.
- **Screen reader pass**: 7.1 and 7.5 are to be confirmed with Orca, with the checklist below. The search and Gantt query field is a multi-line `textarea` that Material's autocomplete makes a `combobox`, a role ARIA does not allow on a `textarea` (an axe-core best practice, not a WCAG rule): to be heard with Orca too.

## Screen reader checklist (Orca)

Orca on Linux, with Firefox, then Chromium; the application and a portal of the local stack (`just compose-up`). For each step, write what was heard when it differs from what is expected.

| | Step | Expected |
| --- | --- | --- |
| Skip link | First Tab on any page, then Enter. | “Skip to content, link”; the reading goes on from the page's heading. |
| Landmarks and headings | Orca's landmark and heading lists (Insert+F7 for links, H and M keys in browse mode). | Banner, main navigation, main, content info; one level 1 heading per page. |
| Sign in | Fields, then a wrong password. | Each field read with its label; the error read without moving. |
| Create a ticket | Project page, “New ticket”, summary, Create. | The dialog read with its title; the new ticket shown. |
| Kanban | “Move {key}”, then a column in its menu. | “{key} moved to {column}.”; the focus back on the card's “Move” button. |
| Assignment | Ticket page, “Add a resource”, the Resource field. | Suggestions read as options; the assignment listed once saved. |
| Heatmap | Arrow keys in the grid, Enter on a cell, then “Close the details”; then the Table view. | Each cell read with resource, day and load; the panel read; the focus back on the cell; the table read with its headers. |
| Gantt | Arrow keys in the grid, Right arrow on a ticket, then Enter. | Each row read with its ticket; “Enter to save, Escape to cancel.”; “{key} rescheduled.” |
| Query field | Search page: type `status = `. | The field read as editable; the suggestions read; one chosen with Enter. |
| Selects | Arrow key on the closed Organization selector. | The list opens; the organization does not change. |
| Status messages | My account: change the time zone in its open list. | “Preferences saved.” read. |
| Portal request | Portal home, a request type, the form, “Send the request”. | Fields and errors read; the request's page read from its heading. |

Results: to be filled after the pass; the statement then names Orca among its tools.
