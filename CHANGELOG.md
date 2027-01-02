# Changelog

All notable changes of My Little Big Project Planner. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org/). Each release finishes a work package (lot) of the MVP (specification §20).

## [Unreleased]

## [0.20.0] - 2027-01-02

Import from Jira Cloud and OpenProject (P01), and advanced project configuration (P02): workflow diagram, conditions on the ticket, automations, calculated fields and lists fed by other tools.

### Added

- The diagram of a workflow is edited in place: move the statuses, link them by drag and drop or with the keyboard, change or remove them, and undo the last changes. The tables below show the same draft, and the layout is published and copied with the workflow.
- The conditions of a transition bear on the ticket too (field values, assignee, reporter, status of the sub-tasks and linked tickets), combined in groups: all of them, or one of them. A refused transition names what is not met, in the application, the API, the bulk actions and the MCP server. Existing transitions keep their roles and groups unchanged.
- **Automations** of a project configuration: rules that set a field, take a transition, assign, comment, create a ticket or notify, when a ticket is created, changed, moved or commented, or on a schedule. A rule can be tried on a ticket without effect and switched off at once; a log keeps each run for 30 days, and the history of a ticket names the rule. **Operators**: `AUTOMATION_RUNS_PER_HOUR` (2,000 by default) bounds the runs of an organization.
- **Calculated fields**: a number, short text, date or checkbox field of a configuration can be given by a formula on the other fields of the ticket. The formula is completed as you write it and tried on a ticket before it is saved; its values follow each change, and are searched and sorted like any other.
- **Administration** › **Sources**: a list field can take its values from another tool, through a CSV file or an address that answers JSON, read every hour, day or week. Values are added and renamed as the source changes; one that is gone stays on its tickets, marked obsolete. A failing source keeps its last values and the organization admins are told. Long lists are searched as you type, in the application and on the portals. **Operators**: `IMPORT_ALLOW_PRIVATE_ADDRESSES` also decides whether these sources may be on a private network.
- **Administration** › **Import**: organization admins import the projects and tickets of a Jira Cloud site or an OpenProject instance. An assistant tests the connection, maps types, statuses, fields and people, shows what the import will do before creating anything, and resumes an import that stopped without creating a ticket twice. Comments, time entries and files follow, with their original author and date; someone without an account is shown by name. While the original tool is still in use, **Import again** brings only the tickets created or changed since, and reports those changed on both sides, following the rule you choose. **Operators**: the worker now needs `DATA_ENCRYPTION_KEY`, which `compose.yaml` gives it; an OpenProject on a private network needs `IMPORT_ALLOW_PRIVATE_ADDRESSES=true`.

### Upgrading from 0.19.0

- **Migrations**: nine, applied by `migrate`. They add the tables of imports, automations and external sources, and columns to existing tables; they move no data.
- **Deployment files**: take those of this release, not only its images: `compose.yaml` now gives the worker the secret `data_encryption_key`, which the API already has. Without it, imports and external sources wait.
- **Configuration**: two optional variables for `compose.yaml`. `AUTOMATION_RUNS_PER_HOUR` (2,000 by default) bounds the automations of an organization; `IMPORT_ALLOW_PRIVATE_ADDRESSES` (`false` by default) lets imports and external sources read addresses of a private network. No new secret.
- **Outgoing traffic**: the API and the worker read, over HTTPS, the addresses that organization admins enter for imports and external sources. Open your firewall if you use them.
- **Existing configurations** work as before: a transition keeps its roles and groups, and nothing is automated or calculated until someone sets it up.
- **Request portals**: a field fed by an external source can be put on a request form; whoever enters the portal can then search all the values of that source.
- **API clients**: no breaking change. A transition can now be refused with 409 `transition.condition_not_met`.

## [0.19.0] - 2027-01-01

Completes the MVP (L18): the export of a whole organization, the workload heatmap in real time, a home page and the administration of the platform on screen.

### Added

- **Administration** › **Export**: organization admins export all the data (JSON) and files of their organization in one archive, without any secret, kept 7 days. The platform super admin does it for any organization.
- **Platform**: the platform super admin manages the organizations (search, creation, invitation of the first admin, settings and quotas, export, deletion) and erases an account found by its email, without calling the API by hand.
- **Home** shows the dashboard of your choice, one of yours or shared with you; with none chosen, it creates one with your tickets in one step.
- The workload heatmap and the team workload gadget update on their own, within seconds, when someone changes an assignment, an absence, a capacity, a calendar or a recurring task.

### Fixed

- Removing an assignment takes its load out of the weekly and monthly heatmap, and out of the load of the project and its ancestors.
- The backlog and the boards no longer shift by a few pixels each time they are read again, which could make a drag miss its ticket.
- On the request portals, the note under **Attachments** says who sees the files; it was the one written for the team.
- Two members logging time on the same ticket at the same moment no longer lose one of the two entries to an error.

### Upgrading from 0.18.0

- **Migrations**: four, applied by `migrate`. They add two tables (the exports of organizations and the home dashboards) and the functions of the platform screens, and move no data.
- **Deployment files**: take those of this release, not only its images: the files backup drops the archives of organizations once they are deleted from the storage, instead of keeping them with the other deleted files.
- **Storage**: the archive of an organization weighs about as much as its files, and stays 7 days in the file storage and its backup. Check the free space before exporting a large one.
- **Configuration**: no new variable, no new secret.
- **First admin of an organization**: the platform super admin invites them by email from the organization's page, which needs a working email server. `api add-member` remains for installations without one.
- **API clients**: no breaking change; the new operations concern the exports, the home dashboard and the platform.

## [0.18.0] - 2026-12-30

Security release: upgrade as soon as you can, in particular an installation shared by several organizations or one with request portals. It hardens the accounts, the permissions, the portals, the worker and the deployment. It is also the first version under the AGPL.

### Added

- A **Source code** link in the footer of every page of the application and the portals, next to the accessibility statement.

### Changed

- **License**: the project moves from MIT to the GNU Affero General Public License v3.0 (`AGPL-3.0-only`). Whoever distributes a modified version, or lets users interact with one over a network, must offer them its source code. Versions up to v0.17.1 remain available under MIT.
- Turning on two-step verification asks for the account's password first, and the session goes on under a new token.
- Signed in through an organization's identity provider, **My account** and the notifications show that organization only. An API token reads the notifications of its organization only.
- The worker takes the jobs of each organization in turn.
- A search corrects the typos of its first 20 unknown words. PostgreSQL cancels a statement of the API after 30 seconds (`DATABASE_STATEMENT_TIMEOUT_SECS`).
- A member runs at most 5 bulk actions in the background and has at most 5 exports waiting at once; an account follows at most 20 real-time streams at once (`429 too_many_requests` beyond).
- External members no longer get the notifications of the internal application.
- Resetting a password revokes the account's API tokens and the applications it authorized; changing it does so when asked (`revokeAccess`). Passwords easy to guess are refused.
- An existing account that accepts an invitation joins the organization, then signs in as usual. A request portal asks for the verification code of an account with two-step verification.
- Backup codes have 20 characters. Those given before still work; turn two-step verification off, then on again, to get new ones.
- A session ends 3 days after sign-in at the latest, instead of 7 (`SESSION_MAX_AGE_HOURS`).
- With several organizations, identity providers on a private network need `OIDC_ALLOW_PRIVATE_ADDRESSES=true`.
- An application authorized again with fewer scopes loses the others at once.
- The reference items of the API are written by tenant administrators only.
- An `Idempotency-Key` belongs to the member or service account that sent it: the same key from someone else is another request. Permissions are checked before a stored answer is given again.
- Planning a ticket into a sprint needs its project under the board's node, or the permission to edit it or to manage its sprints.
- The heatmap, the search and the daily total of time entries count only the projects the reader sees.
- Request portals answer at most 120 requests a minute per address (`PORTAL_ADDRESS_RATE_LIMIT_PER_MINUTE`), besides their other limits.
- A file the antivirus cannot look into to the end (archives nested too deep, too large once unpacked) is refused.
- The history of tickets can only be added to: the database refuses any other change to the application.
- The page that authorizes an application shows the scheme of a desktop application's address, not its host, and asks before going back to an application that registered itself when its request is refused.
- Signing out forgets the account and its own themes at once.
- MCP: `get_ticket` marks the tickets and comments written by people outside the organization (`external`); the API does too (`externalReporter`, `external`).
- **Deployment**: every container runs without Linux capabilities, or with the few its start needs, and cannot gain any; the images are pinned by digest; the file storage's own services listen on a network of their own (`storage`); the access log leaves out the parameters of addresses.

### Fixed

- An occurrence moved to another project leaves its recurring series for good.
- The query field's help no longer runs over what follows it when it takes two lines, as on the Gantt above the dependencies not met.

### Upgrading from 0.17.1

- **License**: from this version on, the AGPL-3.0 applies. Running the published images unchanged asks nothing new of you; if you modify the project and let others use it, offer them your source code.
- **Migrations**: six, applied by `migrate`. One takes the occurrences already moved to another project out of their recurring series; the others move no data.
- **Deployment files**: take those of this release, not only its images. `compose.yaml` adds the `storage` network, where the file storage's own ports (9333, 8080, 8888) now answer: a script of yours that calls them on `seaweedfs` must join that network and call `seaweedfs-private`. The S3 API does not move. An image you replace in an override file no longer has root's privileges by default: add what it needs with `cap_add`.
- **Identity providers**: with `TENANCY_MODE=multi`, a provider on a private address is refused unless `OIDC_ALLOW_PRIVATE_ADDRESSES=true`. Set it before upgrading if members sign in through one.
- **Configuration**: new optional variables, with their defaults: `PORTAL_ADDRESS_RATE_LIMIT_PER_MINUTE` (120; raise it if many requesters share an address), `DATABASE_STATEMENT_TIMEOUT_SECS` (30), `OIDC_ALLOW_PRIVATE_ADDRESSES`. `SESSION_MAX_AGE_HOURS` goes from 168 to 72 by default. No new secret.
- **API clients**: no operation is removed. Writing reference items needs a tenant administrator, an `Idempotency-Key` is no longer shared between callers, and `429 too_many_requests` also answers too many bulk actions, exports or real-time streams at once. Resetting a password revokes the person's API tokens: create new ones afterwards.

## [0.17.1] - 2026-12-29

Security release: upgrade as soon as you can, in particular an installation shared by several organizations or one using single sign-on.

### Fixed

- On a board or its backlog, a ticket just moved no longer jumps back to where it was when the page was refreshing at the same moment.
- A fixed-time series overlapping a booking of a project the user does not see now shows it as busy time (`busy` in the API).
- Dates to plan with are now between 1970 and 2199, a sprint lasts two years at most, and an assignment spans ten years at most.

### Changed

- Platform administration asks to sign in with a password: a session opened through an organization's identity provider no longer reaches it.
- The monthly partitions of the daily load are kept within a window around the current month.
- The `web` image is built on the official nginx image, and the third-party images of the stack are updated (SeaweedFS 4.59, Keycloak 26.8, Grafana 12.4.18, Loki 3.7.11, Tempo 2.10.11, Alloy 1.23, Prometheus 3.17, Alertmanager 0.35.1). The CI scans our images for known vulnerabilities (`just images-test`).

### Upgrading from 0.17.0

- **Migrations**: one, applied by `migrate`. It replaces the function that creates the monthly partitions of the daily load, and moves no data.
- **Deployment files**: take those of this release, not only its images: `compose.yaml` names the new versions of the third-party images. With the `sso` profile, back up Keycloak's database before the upgrade.
- **Platform administration**: a platform administrator who signs in through an identity provider needs a password to reach it.
- **API clients**: dates outside 1970–2199, sprints longer than two years and assignments longer than ten years are refused as validation errors. In a `409 time_slot.conflict` or a preview of slots, a booking of a project the caller does not see comes with `busy` set, without its title or key.

## [0.17.0] - 2026-12-27

Work package **L17 Industrialization and acceptance**, the last of the MVP: performance measured against the targets, tenant isolation proved on every operation, a security audit, accessibility, backups restored by a timed drill, the installation, operations and user guides, and the tools to deploy, accept and roll back a release. It also brings the sharp theme and custom themes.

### Added

- **Themes**
  - **Sharp theme**: the theme menu of the application and the portals now offers the **Sharp** theme next to the standard one, with the same colors and nearly square corners, in light and dark mode.
  - **Custom themes**: tenant admins create themes for their organization and choose its default (Administration › **Themes**); everyone can keep up to 10 of their own and choose the theme they see (**My account**, or the theme menu). A theme is made from a main color and an accent, or color by color for the light and dark modes; colors that would be unreadable are refused. The API has the matching operations (`/themes`, `/theme-default`, `/me/themes`, `/me/theme-choice`).

- **Load tests** (#444, #445, #446, #447)
  - `just load-test` runs 1,000 members at work on 2,000 projects and 300,000 tickets against the production stack, and fails when a target of specification §19 is missed; the CI runs a reduced version. The heatmap, the Gantt and the initial load are measured too. Results: [load tests](docs/en/developer-guide/load-tests.md).

- **Backups and restore** (#459, #460, #461)
  - Database backups are now full weekly, differential daily and incremental every 6 hours. The new `files-backup` service copies the attachments continuously, and keeps deleted files 35 days.
  - `just restore` (`deploy/scripts/restore.sh`) restores the database and the files to a point in time or to the latest transaction, then checks them against each other (`storage-check`). `just restore-drill` times it; the CI runs it on a small dataset. Results: [restore drill](docs/en/developer-guide/restore-drill.md).
  - With the `observability` profile, failed or late backups raise alerts, which the new `alertmanager` service sends by email to `ALERT_EMAIL_TO`.

- **Accessibility** (#456, #457, #458)
  - An RGAA 4.1.2 (WCAG 2.1 AA) audit, and an accessibility statement linked from every page of the application and the portals. The version is partially compliant: a session ends after 8 hours without activity, with no warning. Every page is checked by axe-core in both modes and both languages.

- **Documentation** (#462, #463, #464)
  - The installation and operations guide ([English](docs/en/operations/README.md), [French](docs/fr/operations/README.md)) and the user guide with screenshots ([English](docs/en/user-guide/README.md), [French](docs/fr/user-guide/README.md)).
  - A help menu in the top bar opens the user guide of the installed version, in the user's language; `HELP_URL` points it elsewhere. `GET /api/v1/about` gives the version and these addresses.

- **Environments and acceptance** (part of #465, #466, #467, #468)
  - `just deploy`, `just env-check` and `just rollback` deploy, check and roll back an environment over SSH. Tags `vX.Y.Z-rc.N` publish release candidates, never as `latest`.
  - The acceptance catalog, one scenario per story ([English](docs/en/acceptance/README.md), [French](docs/fr/acceptance/README.md)), the checklist issue of each round (`just acceptance-round`) and the [go-live procedure](docs/en/operations/go-live.md).

### Changed

- **Files of a ticket are internal or public**, like comments. The team's files are internal until someone makes them public (`PATCH /api/v1/issues/{idOrKey}/attachments/{attachmentId}`); a requester's files are public. The portal shows the public ones only.
- **Upload limits**: at most 10 files announced and not yet sent per account, and 200 MiB a day per portal requester.
- **Faster**: searches, boards and the heatmap on large organizations. The icon font holds only the icons used: the first load goes from 4.4 MB to 524 KiB.

### Fixed

- Assigning a resource over periods that overlap said that it was absent; the message now names the other period.
- The light or dark mode chosen now applies to every page, sign-in included.
- Keyboard and screen readers: visible focus, skip link in the portals, focus kept after moving a Kanban card or closing a heatmap panel, pages usable 320 px wide, and lists that no longer act before a choice is made.

### Security

The [security audit](docs/en/developer-guide/security-audit.md) (#452, #453, #454, #455) found 2 high and 9 medium issues, all fixed with a test. Upgrade if you run an earlier version, in particular with several organizations or OAuth applications.

- **High**: a loopback redirect address could hide another host and receive an OAuth authorization code.
- **High**: a sign-in through one organization's identity provider also opened a session in the person's other organizations. Switching may now ask to sign in to the target organization.
- **Medium**: tries of passwords and codes in parallel passed the limits; public routes could escape the limit per address; the single sign-on callback and the organization switch were not bound to the browser; a file could be replaced after its antivirus scan; the storage quota could be passed; the portal served the team's files; an account could be erased from every organization by one organization's identity provider; HSTS was missing; a write could fail with a 502 or a 500 after another request was refused.
- Background jobs delete only the stored files of their own organization. Every operation of the API is now tested across organizations (#449, #450, #451).

### Upgrading from 0.16.0

- **Migrations**: six, applied by `migrate`. The first writes the project on every daily load row: it takes longer on a large installation. The others add the names read together, the index and visibility of attachments, the count of an account's organizations, and the themes.
- **Files on the portals**: files already attached by a ticket's reporter become public, all the others internal. Requesters no longer see those the team had attached: make public the ones they need.
- **Deployment files**: take those of this release, not only its images. `compose.yaml` now mounts `deploy/traefik/dynamic.yaml`, `deploy/files-backup/` and `deploy/observability/alerts/`.
- **Disk**: `files-backup` keeps a second copy of the attachments. Plan the room, and put its volume on another disk or copy it off the machine.
- **Configuration**: new optional variables, with their defaults: `BACKUP_INCR_HOURS` (6), `BACKUP_CHECK_SECONDS` (300), `FILES_BACKUP_RETENTION_DAYS` (35), `FILES_BACKUP_CHECK_SECONDS` (300), `ALERT_EMAIL_TO` and `ALERT_EMAIL_FROM` (no email unless the first is set), `HELP_URL`. If you raised `BACKUP_RETENTION_FULL` over 4 weeks, raise `FILES_BACKUP_RETENTION_DAYS` with it. No new secret.
- **HTTPS**: every answer now carries HSTS for a year, **subdomains included** (`deploy/traefik/dynamic.yaml`). Check that every subdomain of `MLBPP_DOMAIN` is served over HTTPS before upgrading.
- **API clients**: no operation is removed. Files uploaded to a ticket by a member are internal unless made public.

## [0.16.0] - 2026-12-17

Work package **L16 MCP server**: AI assistants that speak the Model Context Protocol search, read and change tickets, explore portfolios and workload, log time and assign people, in the name of the member who authorized them and with exactly their permissions. Twelve tools, none of which deletes or administers anything; every change shows in the history as made via MCP.

### Added

- **MCP server** (#428, #429, #430, #431)
  - `/mcp` on each organization's address speaks MCP over Streamable HTTP. It keeps no state between requests, so any instance answers any request (`--scale mcp=N`).
  - Clients authorize through the organization's OAuth 2.1 server (L15). They ask for a token for the MCP server (`resource`, RFC 8707), and the member grants it on the consent page with the scopes it needs. Without a valid token, `/mcp` answers `401` pointing to `/.well-known/oauth-protected-resource/mcp`.
  - Every request is checked with the API (`GET /api/v1/me/token`, which describes the credential of a request) and every tool calls the public API as the member. A token issued for the MCP server records its changes with the origin `mcp`, shown as **via MCP** in a ticket's activity.

- **Reading tickets** (#432, #433, #434)
  - `search_tickets` (the query language, in pages), `get_ticket` (fields, description, sub-tasks, links, assignments and comments, with its `version`) and `list_options` (a project's types, statuses, transitions, fields and their values, by stable key).
  - Answers are compact JSON within 40,000 characters, whatever the size of the project: long texts and lists are cut, say so, and can be read further. The API's problems reach the assistant as tool errors, an invalid query with its position, so that it can correct its call.
  - `GET /api/v1/projects/{key}/options`: the types, workflows (statuses, transitions and whether the member may run them) and fields of a project's published configuration, for whoever sees the project.

- **Exploring portfolios and workload** (#435, #436, #437)
  - `browse_hierarchy` (a portfolio, program or project by its key, and its children with their figures; confidential projects counted, without a name), `get_resource_load` (load against capacity of a resource or a team, by day, week or month depending on the period) and `find_availability` (who has free hours or days, in a team or not). Teams and resources are found by name.
  - `GET /api/v1/nodes?key=` finds a node by its key, never revealing a confidential project; `GET /api/v1/workload/heatmap?resourceId=` gives the row of one resource.

- **Changing tickets** (#438, #439, #440)
  - `create_ticket`, `update_ticket`, `transition_ticket` and `add_comment` (internal by default, or public). They take types, fields, list values and people by key, label or name (`me` for oneself), and plain text for descriptions and comments.
  - They are annotated as writing, so the client asks the user to confirm. Workflows, conditions, validators, required fields and permissions are the API's: a refused transition comes back with the reason and the transitions the member may run. `update_ticket` needs the `version` read: a ticket changed meanwhile is a `conflict`, and nothing is written. A creation that fails on the way is sent once more with the same `Idempotency-Key`, and is created only once.

- **Logging time and assigning resources** (#441, #442, #443)
  - `log_time`: time spent by the member, as people write it (`1h30`, `1.5`, `90m`), with a comment, whether it is billable and the remaining work.
  - `assign_resource`: a resource over one or more periods, in hours a day, percent of its capacity or total hours, provisional or firm. An overload refused in blocking mode comes back as its days in hours, with whether the member may force it.

- **Guide**: the MCP tools for users ([English](docs/en/mcp.md), [French](docs/fr/mcp.md)), which tool for what, each argument and the refusals, checked against the tools by the tests. An end-to-end test on the stack authorizes a client and goes through a search, a transition, time logged and a refused overload.

### Fixed

- The figures of portfolios, programs and projects (progress, open and late tickets) stayed at zero: nothing counted the tickets. They are now counted after any change to a ticket or to what makes it done, and a ticket becomes late at the change of day in the organization's time zone (checked every five minutes).

### Security

- Vite updated to 8.3.8 (GHSA-p4f5-76q4-ffq7). Vite is a build tool and is not shipped.

### Upgrading from 0.15.0

- **Migrations**: two. OAuth codes and tokens now keep the resource they were issued for (`tenant`, `api` or `mcp`); those issued before stay `tenant`, so an MCP client authorized before must authorize again. The hierarchy's ticket counts come with their tables and the worker's job; every existing project is marked to be counted, and its figures appear within minutes of the upgrade.
- **Configuration**: nothing new. The `mcp` service already had `MCP_BIND_ADDR` and `MCP_API_BASE_URL`. The bundled Traefik rules route `/mcp` to it, and `/.well-known/oauth-protected-resource/mcp` to the API. If you use your own `MLBPP_HOST_RULE` or another proxy, route `/mcp` to the `mcp` service.
- **MCP clients**: the server's address is `https://<organization address>/mcp`; the user guide lists the scopes each tool needs.

## [0.15.0] - 2026-12-15

Work package **L15 Public API and OAuth**: the REST API opens to scripts, automations and third-party applications, through personal API tokens with scopes, service accounts, and a built-in OAuth 2.1 server for applications and MCP clients. Bulk operations are idempotent and followed in real time, every caller has a rate limit, and the contract is published with its interactive documentation, a compatibility check and a guide.

### Added

- **Personal API tokens** (#397, #398, #399, #400, #401)
  - **My account › Personal API tokens** lists the member's tokens in every organization (organization, scopes, last day, last use) and revokes them. **Create a token** asks for a name, scopes within what the member may have, and a last day (30 days ahead by default, at most the organization's maximum); the value is shown once, and only a hash of it is kept.
  - **Administration › Authentication**: the longest token lifetime, 1 to 365 days (365 by default).
  - `Authorization: Bearer mlbpp_pat_…` works in the token's organization only, with its owner's live permissions narrowed to its scopes, without cookie or CSRF token; the history records the origin `api`. Refusals: `401 token.invalid` (unknown, expired, revoked, from another organization, owner suspended), `403 insufficient_scope`, `403 session_required` (account security, tokens, real-time events stay web only).
  - `GET|POST /api/v1/me/api-tokens`, `GET /api/v1/me/api-tokens/options`, `DELETE /api/v1/me/api-tokens/{id}`; 50 active tokens per member and organization (`api_token.limit`).

- **Scopes** (#402, #403, #404)
  - 13 scopes: `tickets`, `projects`, `workload`, `time`, `dashboards`, `notifications` (each `:read` and `:write`, a write scope giving its family's read) and `admin`. Every operation of the contract declares the scope it needs, at the end of its description in the documentation; a call needs both the scope and the member's permission on the node.
  - An external member (request portal only) gets no scope: they can neither create nor use a token.

- **OAuth 2.1 server** (#405, #406, #407, #408, #409, #410)
  - Third-party applications and MCP clients act in a member's name. Each organization is its own authorization server, at its own address: authorization code with PKCE (`S256`) only, consent page at `/oauth/authorize` (the application, the host it returns to, the scopes), opaque access tokens (1 hour) and rotated refresh tokens (30 days without use); a code or refresh token used twice revokes the whole grant.
  - Metadata (RFC 8414 and RFC 9728) under `/.well-known/oauth-…`, `POST /api/oauth/token`, `/api/oauth/revoke` (RFC 7009) and `/api/oauth/register` (dynamic client registration, RFC 7591, on by default; a tenant admin turns it off in **Administration › Authentication**).
  - **My account › Authorized applications** lists and revokes the applications a member authorized; **Administration › Authentication › OAuth applications** registers applications (redirect URIs, a confidential client's secret shown once) and deletes them.

- **Service accounts** (#411, #412, #413, #414)
  - **Administration › Service accounts**: tenant admins create accounts that automations act as, give them a tenant role and roles on nodes like a member, issue them API tokens (value shown once, 50 at most), disable and enable them. They never sign in to the application; what they do shows under their name, with the origin `api`. A disabled account's tokens are refused.
  - `GET|POST /api/v1/tenant/service-accounts`, `GET|PUT /api/v1/tenant/service-accounts/{id}`, `GET|POST /api/v1/tenant/service-accounts/{id}/tokens`, `DELETE …/tokens/{tokenId}`; grants accept `serviceAccountId`. Personal features (watching, notification preferences, saved filters, dashboards, exports, time entries) answer `403 service_account.not_allowed` to a service account.

- **Bulk operations followed and replayable** (#415, #416, #417, #418, #419)
  - `POST /api/v1/bulk-actions` takes `Idempotency-Key`: a replay starts nothing more and answers the action as it stands. Answers carry `Location`; the counts add `processed`, `succeeded` and `failed`, and `?outcome=refused` lists the failures only. Each ticket's history records whether the change came from the interface or the API.
  - A bulk action's page shows its progress live (real-time topic `bulk`, sent to its requester only, at most once a second), and the report can show only the tickets left unchanged.

- **Rate limits** (#420, #421, #422)
  - Per minute, on a sliding window shared by every API instance: each API token, service account token or OAuth application (600), all the tokens of an organization together (its quota, else 6,000), the web sessions of each person (1,200, never counted in the organization's quota), and requests without a valid credential per address (300). Counted answers carry `RateLimit-Limit`, `RateLimit-Remaining` and `RateLimit-Reset`; over a limit, `429 too_many_requests` with `Retry-After`. Request portals keep their own limits.
  - **Administration › Quotas** shows tenant admins the limits in force and the attachment storage used; `GET /api/v1/tenant/quotas`.

- **Published contract and API guide** (#423, #424, #425, #426, #427)
  - The contract (`/api/v1/openapi.json`, OpenAPI 3.1) and its interactive documentation (`/api/v1/docs/`, served by the API, loading nothing from elsewhere) carry an example for every request body.
  - `?fields=` selects the fields of every JSON `GET`. Creating comments, time entries, sprints, recurring series and portal comments takes `Idempotency-Key`.
  - The **public API guide** ([English](docs/en/api-guide.md), [French](docs/fr/api-guide.md)): authentication, scopes, pagination, field selection, idempotency, ETags, errors, rate limits, bulk operations and a BI extraction; its examples run in the CI against a real API.
  - Within `/api/v1`, the contract only grows: the CI compares it with the last release's and refuses removals that went through no deprecation (`deprecated` with an `x-sunset` date).

### Changed

- **Deleting a comment or a time entry requires `If-Match`** with the version deleted (`428 precondition_required` without it, `412 precondition_failed` if it changed; `If-Match: *` skips the check), like every other deletion of something that changes. The application sends it. **Breaking for API clients** that delete comments or time entries: send the `ETag` read, or `*`.
- The organization's API quota set by the platform super admin (`apiRateLimitPerMinute`): left empty, it now means the platform default (`API_TENANT_RATE_LIMIT_PER_MINUTE`), not unlimited.

### Fixed

- The notification bell read the unread count once per real-time notification: a burst of notifications sent hundreds of requests. It now reads at most once a second.

### Upgrading from 0.14.0

- **Migrations**: four, adding API tokens, the OAuth server (clients, grants, codes, tokens), service accounts (with a `principal` table that every "who did it" column now refers to) and bulk tracking, all under row-level security. Existing authors, reporters and creators are carried over as they are.
- **Configuration**: new optional variables of the `api` service, with their defaults: `API_TOKEN_RATE_LIMIT_PER_MINUTE` (600), `API_USER_RATE_LIMIT_PER_MINUTE` (1200), `API_ADDRESS_RATE_LIMIT_PER_MINUTE` (300) and `API_TENANT_RATE_LIMIT_PER_MINUTE` (6000); see `deploy/.env.example`. They need Valkey, already part of the stack.
- **Routing**: the API also serves `/.well-known/oauth-…` (the OAuth metadata). The bundled Traefik rule routes it; if you set your own `MLBPP_HOST_RULE` or put another proxy in front, route these paths to the `api` service too.
- **API clients**: deleting a comment (`DELETE /api/v1/issues/{idOrKey}/comments/{commentId}`) or a time entry (`DELETE /api/v1/time-entries/{id}`) now needs `If-Match`. Organizations whose API quota was left empty move from unlimited to the default, 6,000 requests a minute for all their tokens together.

## [0.14.0] - 2026-12-11

Work package **L14 Dashboards**: dashboards of gadgets on a grid, each member's own or shared with members, groups, teams or the whole organization; gadgets listing, counting and charting the tickets of a query or a saved filter, a sprint's burndown and a team's workload, refreshed in real time and always read with the reader's own rights.

### Added

- **Status category in the query language** (#382)
  - `statusCategory` (`todo`, `in_progress`, `done`) with `=`, `!=`, `IN`, `NOT IN` and `ORDER BY`, in completion and help as well: `statusCategory != done` finds what is not finished, whatever the workflow calls its statuses.

- **Personal dashboards** (#383)
  - **Dashboards** in the navigation: each member creates, renames and deletes their dashboards (50 at most), picks one in a selector, and finds the last one viewed when coming back (`/dashboards`, or `/dashboards/{id}` to open one).
  - Gadgets fill a 4-column grid, each 1 to 4 columns wide and 1 to 3 rows high (30 per dashboard). They are moved by dragging, and from the keyboard with each gadget's menu (earlier, later, wider, narrower, taller, shorter), the change announced to screen readers. On narrow screens the grid drops to 2 columns, then 1.
  - Changes are saved at once and in order; a change made meanwhile in another tab or window stops the editing with a Reload banner, never overwritten.
  - **My tickets**: the unresolved tickets assigned to the member, the most urgent first.
  - `GET|POST /api/v1/dashboards`, `GET|PUT|DELETE /api/v1/dashboards/{id}`, `POST /api/v1/dashboards/{id}/gadgets`, `PUT|DELETE /api/v1/dashboards/{id}/gadgets/{gadgetId}`, `PUT /api/v1/dashboards/last-viewed` (`If-Match` on writes); error codes `dashboard.limit`, `dashboard.gadget_limit`.

- **Gadgets fed by a query** (#386)
  - **Filter results** (the columns and page size chosen), **Counter** (a figure linking to the search) and **Chart** (bars or a ring, with the same counts as a table a button away). Each runs a query of its own, checked on save, or follows a saved filter: edited, the gadget follows it; deleted or no longer shared, the gadget says the filter is unavailable.
  - A chart counts tickets per value of any field that can be grouped: status, status category, type, priority, assignee, reporter, project, sprint, fix version, late, the dates (per day, week or month, in the member's time zone) and the custom fields (selects, cascading selects by their first level, users, groups, checkboxes, labels, dates, numbers by ranges of a chosen width), with a “None” bucket. It shows 5 to 20 values, the rest as “Others”.
  - `POST /api/v1/search/aggregate`: how many tickets of a query fall in each value of a field, with the member's rights.
  - Gadgets read their tickets again shortly after a ticket changes, without reloading the page.

- **Sprint burndown and team workload gadgets** (#390)
  - **Sprint burndown**: the active sprint of a Scrum board, in the board's points or hours, with its table of days and a link to the board's reports; without an active sprint, a link to the board.
  - **Team workload**: a team's occupation rate per resource and week over 2 to 12 weeks from the current one, a data table described in full to screen readers, linking to the full heatmap.
  - One column wide or one row high, they show their key figure instead: what remains of what was committed and the sprint's end; this week's average rate and how many resources are overloaded.
  - A board no longer seen or no longer Scrum, or a team deleted, is shown as unavailable to that reader only.

- **Shared dashboards** (#393)
  - **Share**, for the owner and editors, shares a dashboard with members, groups, teams (the members linked to their active resources) or the whole organization, each as **Can view** or **Can edit**; the strongest role a member gets wins. Editors rename the dashboard, change its gadgets and manage its shares; only the owner deletes it, or a tenant admin once it is shared.
  - The selector shows **My dashboards** and **Shared with me** apart; under the title, whose dashboard it is, read only for a viewer, and whom it is shared with. A viewer gets no edit control.
  - A share gives the layout, never the data: each gadget shows the reader only the tickets, filters, boards and teams they may see.
  - A dashboard changed elsewhere is read again on every page showing it; once a share is revoked, the dashboard is no longer available to that member, at once.
  - `POST /api/v1/dashboards/{id}/shares`, `PUT|DELETE /api/v1/dashboards/{id}/shares/{shareId}`, `GET /api/v1/dashboards/share-candidates`; error code `dashboard.share_limit` (50 shares); real-time event `dashboard` (`dashboard.updated`, `renamed`, `shared`, `deleted`, carrying the dashboard's id only).
  - A member leaving the organization, or erased, loses their dashboards shared with no one and the shares naming them; their shared dashboards stay, shown as a former member's.

### Fixed

- `lettre` 0.11.26 for RUSTSEC-2026-0665 to 0669 (SMTP command and header injection, file transport path traversal, quadratic line ending conversion, predictable MIME boundaries), and `serde` off a yanked version.

### Upgrading from 0.13.0

- **Migrations**: two, adding `dashboard`, `gadget`, `dashboard_last_viewed` and `dashboard_share`, all under row-level security. Nothing existing is converted.
- **Configuration**: nothing new. Dashboard events go through the existing real-time channel (worker and Valkey).
- **Dashboards** start empty: each member creates their own.

## [0.13.0] - 2026-12-09

Work package **L13 Portal**: request portals on a project, public, authenticated, internal or by invitation; request types with forms built from the project configuration; requests sent and followed by requesters with an account (external accounts invited or signed up, sign-in links sent by email) or without one (an email, a self-hosted proof-of-work captcha, a tracking link); emails to requesters with each portal's own templates; each portal's brand color, logo and welcome text, and request quotas.

### Added

- **Request portals: creation and access** (#349)
  - **Portals** in the navigation, for tenant admins only: the organization's portals with their target project, access and state; **New portal** creates a draft from a name, an address (`/portal/<slug>`, suggested from the name) and a project.
  - A portal's settings (tabs General, Request types, Invitations, Appearance, Emails). **General** sets who reaches it: **Public** (everyone, without an account if requests without an account are allowed), **Authenticated** (any account of the organization, internal or external), **Internal** (internal accounts) or **Invitation only** (invited accounts, invitations coming with the external accounts). Requests without an account are for public portals only, open sign-up for public and authenticated ones: the other combinations are turned off and refused.
  - **Publish** opens the portal to requesters; unpublished, its address answers “not found” to everyone but tenant admins, who preview it. The address of a published portal stays; the target project must be a live project; only an unpublished portal is deleted, the tickets it created staying in their project.
  - At `/portal/<slug>`, the portal says whether the visitor gets in, must sign in, or is refused.
  - `GET|POST /api/v1/portals`, `GET|PUT|DELETE /api/v1/portals/{id}`, `PUT /api/v1/portals/{id}/publication` (tenant admins, `If-Match`), `GET /api/v1/portal/{slug}` (for requesters, with or without a session); error codes `portal.slug_taken`, `portal.slug_locked`, `portal.published`, `portal.option_not_allowed`, `portal.sign_in_required`, `portal.access_denied`.

- **Request types of portals** (#354)
  - The **Request types** tab of a portal lists what requesters choose from, in an order set by dragging or with the arrow buttons; each has a name and description in French and English, an icon and the ticket type it creates (neither a sub-task nor a milestone type), 50 per portal at most.
  - Its **form** is built from the project configuration: the summary, always required; the description, priority and due date; the fields that apply to the ticket type and are not hidden at creation, except people, groups and ticket links. Each may be required and get its own label and help text. The fields the configuration requires stay on the form, required.
  - When the configuration changes, forms follow when read: fields no longer offered are left out, newly required ones added; a request type whose ticket type is gone, or that would need a field a portal cannot offer, is hidden from requesters and flagged in the tab.
  - **Status labels shown to requesters**: the portal's own label of each status, else the label set in the project configuration, else “Open”, “In progress” or “Done”; internal status names are never shown.
  - The portal home lists its request types in the requester's language. The target project of a portal with request types no longer changes.
  - `GET|POST /api/v1/portals/{id}/request-types`, `GET|PUT|DELETE /api/v1/portals/{id}/request-types/{requestTypeId}` (`If-Match`), `PUT /api/v1/portals/{id}/request-types/order`, `GET /api/v1/portals/{id}/request-type-options`, `GET|PUT /api/v1/portals/{id}/status-labels`, `GET /api/v1/portal/{slug}/request-types`; error codes `portal.project_locked`, `request_type.limit`; field errors `not_allowed` (`issueTypeId`), `missing_required`, `required_by_configuration`, `not_offered`.

- **Requests on portals** (#359)
  - The portal shows its name and who is signed in, with **My requests** and **Sign out**, or **Sign in**, which brings the requester back to the portal page they came from.
  - The portal home lists the request types as cards; each opens its **form**, built from the request type in its order (summary, description, priority, due date and custom fields, with their labels, help and required marks), with files to attach. The ticket is created in the portal's project, the requester as its reporter; files are then uploaded to it and scanned by the antivirus.
  - **My requests** lists every ticket the requester reported in the portal's project, newest first, with the status label requesters see. A request shows its status, description, files (downloadable once found clean) and its **public** comments only; the requester replies, and attaches files, even once it is done. In the application, the activity of a ticket says what came “via the portal”.
  - Custom field inputs and the placement of API errors on form fields move to the shared library, for the application and the portal alike.
  - `GET|POST /api/v1/portal/{slug}/requests`, `GET /api/v1/portal/{slug}/requests/{key}`, `POST /api/v1/portal/{slug}/requests/{key}/comments`, `POST /api/v1/portal/{slug}/requests/{key}/attachments`, `POST …/attachments/{attachmentId}/uploaded`, `GET …/attachments/{attachmentId}/content` (requesters signed in; `Idempotency-Key` on submission); `viewer` on `GET /api/v1/portal/{slug}`; history origin `portal`; field errors `unavailable` (`requestTypeId`), `not_offered`, `mentions_not_allowed`.

- **External accounts on portals** (#364)
  - Portal pages for external accounts: **sign in** with a password or a link sent by email (valid 15 minutes, once), **sign up** when the portal takes sign-ups (the email proven first, its link valid 24 hours), **forgotten password**. Members of the organization are sent to its own sign-in page, its SSO and multi-factor policy unchanged; external accounts are refused everywhere in the application.
  - The **Invitations** tab of a public, authenticated or invitation-only portal invites emails, sends an invitation again and revokes it; an invitation is valid 7 days. Accepting it creates the external account, or brings an existing member who keeps their own sign-in, and opens the portal until revoked.
  - `GET|POST /api/v1/portals/{id}/invitations`, `POST …/invitations/{invitationId}/resend`, `DELETE …/invitations/{invitationId}`; `GET /api/v1/portal/{slug}/entrance`, `POST /api/v1/portal/{slug}/invitation`, `…/invitation/accept`, `…/sign-up`, `…/sign-up/verification`, `…/sign-up/complete`, `…/sign-in`, `…/magic-link`, `…/magic-link/sign-in`, `…/password-reset`, `…/sign-out`.

- **Requests without an account** (#368)
  - A published public portal may take requests from an email alone. A captcha tells people from robots without asking anything: the browser solves a proof of work in about a second (self-hosted, no third party). Requests are limited per address and per email (5 an hour by default).
  - The requester receives a **tracking link** by email: it opens the request with its public status, description, public comments and files, and lets them reply. A link changed by hand, or one of an erased requester, is refused.
  - Once the email is proven (an invitation accepted, a sign-up finished, or a member opening a link), the requester's tickets go to that account, its reporter and watcher from then on.
  - In the application, such tickets and comments show the requester's email “(no account)”. Tenant admins erase a requester by email (GDPR): the email and links go, the tickets stay.
  - `GET /api/v1/portal/{slug}/captcha`, `POST …/anonymous-requests`, `POST …/tracking`, `…/tracking/comments`, `…/tracking/attachments/{attachmentId}/content`, `POST /api/v1/tenant/anonymous-requesters/erasure`; `anonymousRequester` on tickets and comments; error codes `portal.anonymous_disabled`, `portal.submission_rejected`, `captcha.invalid`, `portal.tracking_link_invalid`.

- **Emails to requesters** (#374)
  - A request sent through a portal, with an account or without one, emails its requester: the acknowledgment, a change of the status label requesters see, and each public reply of the team (not their own). Requesters without an account get a tracking link in each email, members a link to the request on the portal.
  - The **Emails** tab of a portal writes its own templates or keeps the default ones: a subject and a body in French and English, in plain or rich text, with the variables `{{portal}}`, `{{key}}`, `{{summary}}`, `{{status}}` and `{{comment}}`, previewed with sample values. The link to the request and a closing line are always added.
  - `GET /api/v1/portals/{id}/email-templates`, `PUT|DELETE …/email-templates/{notice}`, `POST …/email-templates/{notice}/preview`; field error `unknown_variable`.

- **Portal appearance and quotas** (#378)
  - The **Appearance** tab of a portal sets its **brand color** (the default theme, five presets or any color), from which the whole portal is themed, light and dark, with accessible contrasts; its **logo** (PNG, JPEG or WebP, 2 MB at most), scanned by the antivirus and redrawn by the server before it can be chosen; and the **welcome text** of its home in French and English. A preview shows the portal light and dark.
  - The portal shows its logo and name on every page, sign-in and tracking pages included, and welcomes visitors with its headline in their language.
  - **Quotas** on the portals' API: requests per minute per portal (300 by default; each portal may set its own in its General tab) and for all the portals of the organization (1,000 by default). Beyond, `429 too_many_requests` with `Retry-After`; every answer carries `RateLimit-*` headers. The application's own API is not counted.
  - `PUT /api/v1/portals/{id}/appearance` (`If-Match`), `POST /api/v1/portals/{id}/logos`, `GET …/logos/{logoId}`, `POST …/logos/{logoId}/uploaded`, `GET …/logos/{logoId}/content`, `GET /api/v1/portal/{slug}/branding`, `GET /api/v1/portal/{slug}/logo`; `rateLimitPerMinute` on portals; error code `portal.logo_not_scanned`.

### Fixed

- The notification bell's accessible name says the count its badge shows: "99+" beyond 99 unread, instead of the exact number (WCAG 2.5.3, *Label in Name*).

### Upgrading from 0.12.0

- **Migrations**: seven, adding the portals and their request types, status labels, invitations, sign-up and sign-in links, requesters without an account and their tracking links, email templates and logos, all under row-level security; the history origin `portal`; `issue.portal_id`, `issue.anonymous_requester_id` and `comment.anonymous_requester_id`. Nothing existing is converted.
- **Configuration** (api, all optional): `PORTAL_ANONYMOUS_HOURLY_LIMIT` (5), `PORTAL_RATE_LIMIT_PER_MINUTE` (300) and `PORTAL_TENANT_RATE_LIMIT_PER_MINUTE` (1000), described in `deploy/.env.example`. Captcha challenges and quotas use Valkey, already required.
- **Worker**: it now sends the requesters' emails (their links need `PUBLIC_URL`) and scans and redraws portal logos with ClamAV.
- **Portals** are reached at `/portal/<slug>` on the organization's host and created by tenant admins (**Portals** in the navigation); none exists after the upgrade.

## [0.12.0] - 2026-12-05

Work package **L12 Gantt**: a multi-project Gantt of a query's tickets grouped by project, with milestones and summary bars, drawn on canvases with only what is in view (5,000 tickets, gated in CI); bars moved and resized with or without their assignments (calendar or working days, overloads checked), finish-to-start dependencies with a lag drawn on the chart and those not met flagged, cycles refused; keyboard use and an equivalent table view; other members' changes shown live.

### Added

- **Multi-project Gantt** (#330)
  - **Gantt** in the navigation, and a **Gantt** button on the page of a project, a program or a portfolio, show the tickets of a query (`project IN descendantsOf("PROG-MODSI") ORDER BY start`), grouped by project: each project once (even reached through two programs) with a summary bar from its earliest start to its latest end and the share of its tickets done, then its tickets in the query's order.
  - A table part (key, title, start, end, assignee) scrolls with the timeline; a ticket's bar is filled as far as it is (the share of its children done, else 0, 50 or 100 % by its status category), a milestone is a diamond on its day, tickets without dates are listed without a bar, and the "blocks" and "depends on" links are drawn as finish-to-start dependencies.
  - The scale (day, week, month, quarter) and the query are in the address; without a query, the Gantt opens on the last one run in the browser. It shows the projects the member sees, 5,000 tickets at most, and says when the query matches more.
  - **Milestone types**: a type of a project configuration may be a milestone type (never a sub-task type); its tickets last one day, their start and due date the same. The default configuration gains a **Milestone** type, under an epic.
  - `POST /api/v1/gantt`; issue types carry `isMilestone`; field errors `milestone_one_day` (`dueDate`) and `subtask` (`isMilestone`).

- **Rescheduling on the Gantt** (#334)
  - Members who may edit a project's tickets move a ticket's bar with the mouse (or a pen) and resize it by its start or end edge; a milestone and a ticket with one date move only. The bar snaps to a day at the day and week scales, to a week at the month and quarter ones; a dashed outline shows where it goes, and Escape cancels.
  - A resize changes that date only: the assignments stay, those now outside the ticket's dates flagged as before.
  - A ticket moved with assignments asks first: its dates only, or its dates and its assignments, moved by the same offset in **calendar days** (the same weekdays) or in **working days** of each resource (weekends, public holidays and days off skipped, a segment keeping its number of working days). The dialog shows how each assignment moves and the days it would overload, by resource; in blocking mode the move is refused unless forced by a member with **Force an overload** (traced). Members who cannot assign resources move the dates only.
  - One request, one transaction, with the version read: a refused save puts the bar back and says why; a ticket changed meanwhile is loaded again. The ticket's history keeps the dates changed and, when they followed, the assignments' offset and how.
  - `POST /api/v1/issues/{idOrKey}/reschedule` (`If-Match`; `shift`: `none`, `calendar_days`, `working_days`; `force`), `POST /api/v1/issues/{idOrKey}/reschedule-preview`; Gantt projects carry `canEdit`, its tickets `version` and `assignmentCount`; history action `assignments_shifted`; field errors `no_dates` and `not_a_move` (`shift`).

- **Dependencies with a lag** (#338)
  - "Blocks" and "depends on" links are finish-to-start dependencies with a **lag** in working days of the organization's calendar (weekends, public holidays and closures skipped): the successor may start on the first working day after its predecessor ends, moved by the lag (+2 waits two more working days, −1 lets it start on the predecessor's last day), from −365 to +365.
  - On the Gantt, members who may edit both tickets draw a dependency from the handle past the end of a bar or a milestone onto another: its lag is asked, and it is saved as a "blocks" link. Dependencies not met are drawn in the error color, their successor outlined, and listed above the chart (the successor's start and the earliest it may start). Nothing moves on its own: planning stays manual.
  - A ticket's links show a dependency's lag; those who edit set it when linking and change it there.
  - A dependency that would close a cycle (a ticket ending up waiting for itself, across projects) is refused, wherever it is made. Cycles already in the data are left as they are.
  - `lagDays` on links (`POST /api/v1/issues/{idOrKey}/links`, read) and `PATCH /api/v1/issues/{idOrKey}/links/{linkId}`; Gantt dependencies carry `lagDays`, `earliestStart` and `violated`; error `issue_link.cycle`; field errors `not_a_dependency` and `out_of_range` (`lagDays`); event `issue.link_changed`, `issue.linked` carries `lagDays`.

- **The Gantt with the keyboard, and as a table** (#342)
  - The Gantt's ticket list is a grid with one stop in the tab order: ↑ ↓, Page up/down, Home and End move from ticket to ticket, the row focused outlined in the timeline too and brought into view. Screen readers hear each ticket's key, title, dates, assignee and dependencies (those it waits for, those waiting for it, one not met).
  - ← → move the ticket focused a step earlier or later (a day, or a week at the month and quarter scales), Shift + ← → its end date only: the move is previewed and said, Enter saves it as a drop would (the assignments' question included), Escape puts it back. With nothing moved, Enter opens the ticket or the project. Alt + ← stays the browser's Back.
  - D (or Shift + F10, or the Menu key) opens the ticket's dependencies: those it waits for and those waiting for it, each removed after confirming, and one added with another ticket of the Gantt, found by key or title, with its lag.
  - ? (or the keyboard button above the chart) lists the shortcuts.
  - **Table view** (`?view=table`): the same tickets in a table (virtualized), with their predecessors and lag and the dependencies not met; members who may edit change a start or end date with a date picker, saved as a resize (the assignments stay).

- **The Gantt follows other members' changes live** (#345)
  - A ticket of the Gantt rescheduled, linked, moved or deleted elsewhere, or a ticket created in one of its projects, shows within seconds without reloading: the Gantt reads its query again in place (scroll, day and focus kept) once a burst of changes has ended. Screen readers hear "The Gantt was updated with other members' changes", at most every ten seconds.
  - A change arriving while the member drags a bar, previews a move with the keys, draws a dependency or answers a dialog waits for it to end. A save racing a change made elsewhere is refused by the ticket's version, says so, and shows the ticket as it is now.
  - Real-time signals carry the ticket's `projectId`; a lag changed reaches those who see either end of the dependency, and a deleted ticket (an occurrence removed by a series edit) is signalled to its project.

- **The Gantt's rendering is a CI gate** (#348): the benchmark opens the real Gantt page (5,000 tickets, 2,000 dependencies, every scale, its API mocked) and fails the front-end job when the medians of three runs miss the gate: rows drawn within 1.5 s of the API's answer, 95 % of scrolled frames within two refreshes at 60 Hz (34 ms), at most 2 % over 50 ms. The benchmark page is removed.

### Fixed

- **A long Gantt draws only the rows in view** (#348): the table part beside the timeline grew as high as all its lines, rendering every row and leaving both parts without their own scrolling; the chart now stays as high as the screen allows and its two parts scroll together.

### Upgrading from 0.11.0

- **Migrations**: three, adding `issue_type.is_milestone`, the history action `assignments_shifted` and `issue_link.lag_days` (0 for existing links). Configurations created before keep their types, without a milestone type: their administrators add one (**Milestone type** in the type's panel) if they want milestones.

## [0.11.0] - 2026-12-04

Work package **L11 Recurrences, time slots**: recurring tasks with a previewed schedule (RRULE), their occurrences created as tickets ahead of time, their future load in the workload and the capacity checked over their horizon, changes and deletions for one, the following or all occurrences, missed occurrences flagged late or closed as not done, and fixed time slots booked without overlap.

### Added

- **Recurring tasks** (#300)
  - A project's page lists its **recurring tasks**; members who may create tickets and assign resources there create one with **New recurring task**: a title, a type (neither a sub-task nor an epic), the duration of an occurrence, and the recurrence: every N days, weeks (on chosen days), months (on the start's day, or on its weekday in the same week of the month: "the second Tuesday", "the last Friday") or years, from a start, ending on a date, after N occurrences or never.
  - What a non-working day does to an occurrence: moved to the next or the previous working day, or dropped. The working days are those of the series' first resource (public holidays, closures, part time), the organization's calendar without any.
  - The dialog shows the rule it generates (RRULE, RFC 5545) and the next occurrences, moved ones with their original day; an occurrence is removed from the series there, and restored.
  - The series keeps local dates in its time zone (the member's by default), so a daylight saving change never moves an occurrence. Its occurrences become tickets in the next stories of the work package.
  - `POST /api/v1/recurring-series/preview`, `GET` and `POST /api/v1/nodes/{id}/recurring-series`, `GET /api/v1/recurring-series/{id}`; event `series.created`; field errors `unknown_resource`, `before_start`.

- **Occurrences as tickets** (#305)
  - The occurrences of a recurring series become real tickets ahead of time, from today to the organization's window (90 days by default, 7 to 365, in **Administration › Workload**): saving a series creates them, the worker adds those entering the window every day, never twice. Past occurrences of a series started earlier get none.
  - Each occurrence has the series' title, type, priority and fields, its day as start and due date, the member of the series' first resource as assignee, and an assignment of the whole duration for each resource on its day; an assignment that would overload its resource is created **provisional**.
  - A ticket shows the series it is an occurrence of; the series' page lists its upcoming and past occurrences with their status and assignee; a resource's page gets a **Recurring tasks** tab.
  - `GET /api/v1/recurring-series/{id}/occurrences?when=upcoming|past`, `GET /api/v1/resources/{id}/recurring-series`; tickets carry their `series`; workload settings carry `occurrenceWindowDays`; job `series.materialize`.
- **Future recurring load** (#309)
  - The occurrences of a series not yet tickets count in the workload of its resources, up to its end, or 12 months ahead for a series that never ends (rolled on every day): in the heatmap, its cells (one line per series, linking to it), the aggregates, the availability search and the overload check of later assignments. An occurrence becoming a ticket hands its load over to its assignments, never counted twice; a capacity, calendar or absence change moves it with the occurrences.
  - The series dialog checks the capacity of its resources over that horizon as it is filled ("Capacity checked over 12 months: 1 conflict"), the conflicting days listed and the occurrences concerned marked. Saving follows the overload policy: in blocking mode a conflict refuses the series unless forced by a member with **Force an overload**; in warning mode it is saved.
  - The preview of a series carries `capacity` and each occurrence `conflict`; creating a series takes `force` and may answer `workload.overload`, whose days carry `resourceId` and `resourceName`; heatmap cell items carry `series`; `series.created` carries `forcedOverloads`. `resource_day_load` holds series rows (`series_id`, without assignment).
- **Changing and deleting a recurring series** (#313)
  - A series' page offers **Change** and **Delete…**, and an occurrence's ticket a menu on its badge, to those who create series in the project. The change applies to **this occurrence** (from its ticket: it takes the values and is detached from the series), **this one and the following ones** (the series ends the day before and a new one takes the values from there), or **all** occurrences. Deleting removes this occurrence's date, ends the series the day before, or deletes it.
  - Past and completed occurrences never change, nor those edited on their own: changing a ticket's title, priority, assignee, dates, fields or assignments detaches it from its series, as its history says. An open occurrence the new rule no longer holds, or a deleted one, is deleted when nobody worked on it (no comment, time, attachment, link, sub-task, sprint, status change), and detached otherwise.
  - The capacity is checked over the new horizon, as on creation.
  - `PATCH` and `DELETE /api/v1/recurring-series/{id}?scope=this|following|all&occurrenceDate=` (with `If-Match`); series carry `canChange`; tickets' `series` and occurrence lists carry `detached`; history action `series_detached`; events `series.updated`, `series.deleted`, `issue.deleted`.
- **Missed occurrences** (#317)
  - An occurrence still open the day after its day is **late**: its ticket, the series' page and search results show it, and its assignee is notified once (new notification rule **Late recurring occurrence**, by default the assignee). Done, it no longer is.
  - A series may instead close its missed occurrences, as **not done**, once the next occurrence's day comes (**If an occurrence is missed** in its dialog): the first done status of the workflow, a "Not done" chip and a history entry.
  - The query language's `late = true|false` finds them (`assignee = currentUser() AND late = true`).
  - Tickets' `series` carry `late` and `notDone`, search results and lists `late`; series carry `missed` (`stay_open`, `close`); notification event `occurrence_late`; history action `closed_not_done`; outbox event `occurrence.late`.
- **Fixed time slots** (#321)
  - A series may take place at a **fixed time**: weekly, a start and an end for each day it repeats on; daily, monthly or yearly, one slot for every occurrence. The times are local to the series' time zone, a daylight saving change never moves them (a skipped time moves forward, a doubled one is the first). Its occurrences load each resource with the length of their slot, instead of a duration.
  - Each occurrence ticket books its slot for each of its resources. A resource is never booked twice at once: the database refuses two overlapping slots, even saved at the same moment.
  - The dialog checks the slots as it is filled ("Time slots checked: 1 conflict"), against the booked ones and those to come of the other fixed-time series over the series' horizon, and names each overlapping booking (ticket, time, resource). An overlap refuses the series; it is never forced. A change of a series is checked without its own slots and load.
  - A slot goes with its assignment: it is released when the ticket's dates or the assignment change, or when the ticket is deleted. The series' page shows its fixed time.
  - Series and their body carry `fixedTime`; the preview carries `slots`, each occurrence its `start`, `end` and `overlaps`, and takes `seriesId` to preview a change; saving may answer `time_slot.conflict`, with the overlapping `slots`.

### Fixed

- A comment being edited is no longer lost when the ticket changes elsewhere (another member's change, the realtime refresh): the editor and its content stay, and the comments stay on screen while they are read again.
- Build and test tools: `calamine` 0.39 (RUSTSEC-2026-0628, test dependency only; never shipped), `pin-project-lite` 0.2.19 (0.2.17 yanked from crates.io).

### Upgrading from 0.10.0

- **Migrations**: seven, adding the recurring series (`recurring_series`, `series_assignment`) and the time slots (`time_slot`, with an exclusion constraint on `btree_gist`, already required since 0.8.0), all under row-level security. Tickets gain their series, occurrence date, detached, late and not done columns; `resource_day_load` also holds the load of series (its primary key becomes two unique indexes); organizations get the occurrence window (90 days). Nothing existing is converted.
- **Worker**: it now creates the occurrences of the series every day, keeps their future load and flags late occurrences: it must run.
- **Permissions**: no new permission. Recurring tasks are created, changed and deleted by members holding both **Create a ticket** and **Assign resources** on the project.
- **Notifications**: every project configuration gets the rule of the new **Late recurring occurrence** event (the ticket's assignee); adjust it in the configuration's notification rules if needed.
- **Workload**: once series exist, the heatmap, the aggregates, the availability search and the overload check count their occurrences up to 12 months ahead, not only the assignments.

## [0.10.0] - 2026-12-02

Work package **L10 Time tracking**: time logged on tickets (date, duration as typed, comment, billable), the remaining work re-estimated while logging or in place, and **My time**, a member's week of time by day with its totals.

### Added

- **Time logged on tickets** (#287)
  - Members with **Log time** on a project log the time they spent on its tickets, for themselves: the day (up to today in their time zone), the duration as they type it (`1h30`, `1.5`, `1,5`, `90m`, `1:30`, stored in minutes), a comment and a **billable** flag. From the ticket's **Log time** action or its new **Time spent** tab.
  - A person's entries on one day add up to 24 h at most, every ticket together; an entry lasts 1 minute to 24 h.
  - The **Time spent** tab lists the entries, newest day first, with who logged them and from where (the API, MCP), and the ticket's time spent with its billable part, also shown in the ticket's details. Logging shows in the **Activity** tab ("logged 3 h").
  - Authors change and delete their entries while they may log time there; project administrators change and delete anyone's. An archived project takes no more time.
  - An erased member's entries stay under their pseudonym; their comments go when the erasure purges comments.
  - `GET` and `POST /api/v1/issues/{idOrKey}/time-entries`, `PUT` and `DELETE /api/v1/time-entries/{id}` (with `If-Match`), `GET /api/v1/me/time-entries?from=&to=`; events `time.entry_created`, `time.entry_updated`, `time.entry_deleted`; field errors `day_limit` and `in_future`.

- **Remaining work re-estimated** (#293)
  - The log time dialog proposes the ticket's remaining work less the time typed (10 h left, 3 h logged: 7 h), which the member changes or keeps; the remaining work is set with the time, in one go. The ticket's details show it and re-estimate it in place.
  - Those who may log time or edit tickets on the project re-estimate. Remaining work stays the field **Remaining work** (hours): every change is in the ticket's history and the burndown in hours reads it on its day.
  - Time logged through the API without a remaining work lowers it by the time logged, never below zero, when the ticket holds some.
  - `PUT /api/v1/issues/{idOrKey}/remaining` (`remaining` as typed, or `remainingMinutes`); `remaining` / `remainingMinutes` when logging or changing time; the Time spent list carries `remainingMinutes` and `canEstimate`.

- **My time** (#297)
  - A new **My time** entry in the navigation shows the time the member logged over a week, Monday to Sunday in their time zone: entries grouped by day, each day's total, the week's total and its billable part. Previous and next week, back to this week; the week shown stays in the address.
  - Entries are changed and deleted from the list with the dialog of the ticket page; the totals and the ticket's time spent follow.
  - `GET /api/v1/me/time-entries` also returns the time per day (`days`), per ISO week (`weeks`, by their Monday) and over the period (`totalMinutes`, `billableMinutes`), whatever the page.

### Fixed

- A period moved later by typing its start first (after the end shown) no longer stays invalid once its end is typed: the availability search, the sprint dialog and the assignment dialog refused to send it.
- Build and test tools: `cross-spawn` 7.1.2 (GHSA-ghv9-86vm-4v8m, critical, Windows only; never shipped). The dated exception for `picomatch` is gone, the advisory no longer reported.

### Upgrading from 0.9.0

- **Migrations**: one, adding the time entries (`time_entry`, under row-level security) and the history action `time_logged`. Nothing existing changes.
- **Permissions**: the existing **Log time** permission now takes effect: the roles holding it (Contributor, Project manager and Node admin by default) log time; organization admins review the custom roles that should. Remaining work is re-estimated by holders of **Log time** or **Edit**.
- **Remaining work**: time logged through the API or MCP without a remaining work lowers the ticket's remaining work by the time logged (never below zero), when it holds some; integrations that keep it themselves send `remaining` with the time.
- **Navigation**: a new **My time** entry, after **My tickets**.

## [0.9.0] - 2026-11-30

Work package **L09 Scrum and versions**: Scrum boards with their backlog and sprints, the active sprint's board, estimation in points or hours per board, the burndown and the velocity, project versions with their releases and release notes, and the progress of epics.

### Added

- **Scrum backlog and sprint planning** (#261)
  - A board is now **Kanban** or **Scrum**, chosen at creation. A Scrum board opens on its backlog: its open sprints, each with its tickets and total in the board's estimation (points or hours), then the backlog of the tickets of its filter in no open sprint, finished ones left out. Sub-tasks follow their parent and show as a count on its row.
  - A ticket is in one open sprint at most. Another board whose filter holds it shows that sprint read-only, with the board planning it.
  - Members with **Manage sprints** on the board's node create, change and delete (while not started) sprints: a name ("PLAT Sprint 4" when left empty), a goal and dates. They drag tickets between the backlog and the sprints, or reorder them; each ticket's menu does the same with the keyboard (to a sprint or the backlog, up, down, top, bottom). Others see the changes as they happen.
  - The rank is kept per board, as lexicographic ranks (a move writes one row). **Kanban** cards follow it too: planners reorder the cards of a column, dragged or through the card's menu.
  - Every stay of a ticket in a sprint is kept (added, removed), for the burndown and the velocity to come.
  - The query language runs `sprint = "PLAT Sprint 4"`, `sprint IN openSprints()`, `sprint IS EMPTY`; a sub-task follows its parent. `fixVersion` still answers `query.unsupported` until the versions.
  - `GET /api/v1/boards/{id}/backlog`, `POST /api/v1/boards/{id}/sprints`, `/api/v1/sprints/{id}` (read, change, delete), `POST /api/v1/boards/{id}/backlog/moves`, `POST /api/v1/boards/{id}/rank`; boards carry their `kind` and `canPlan`; problems `board.not_scrum`, `sprint.closed`, `sprint.not_future`, `sprint.foreign`, `sprint.subtask`.
- **Running and closing sprints** (#265)
  - Planners start a future sprint from the backlog when the board has none active (`sprint.active_exists` otherwise): its dates are required (two weeks from today by default), and its tickets become its committed scope, with their estimates.
  - A Scrum board then opens on its **active sprint**: the board's columns with the sprint's tickets and their sub-tasks only, under a header with its dates, the days left and its goal. A toggle switches between **Backlog** and **Active sprint**; without an active sprint the board opens on its backlog.
  - Adding a ticket to the active sprint or taking one out asks first: it changes the scope of a sprint under way. Every change is kept for the burndown.
  - **Close the sprint** (from its board or the backlog) keeps its finished tickets (status of the Done category) as its completed scope, with their estimates, and sends the unfinished ones to the backlog, a future sprint of the board (the next one by default) or a new sprint.
  - The backlog lists the **closed sprints** on demand, each with the points and tickets it committed to and completed; its scope shows every ticket, committed or added later, done, not done or taken out.
  - `POST /api/v1/sprints/{id}/start`, `POST /api/v1/sprints/{id}/close`, `GET /api/v1/boards/{id}/sprints?state=open|closed`, `GET /api/v1/sprints/{id}/scope`; sprints carry their committed and completed scope; a Scrum board's cards carry its active `sprint`; problems `sprint.not_active`, `sprint.active_exists`.
- **Estimation in points or hours** (#270)
  - A new system field, **Original estimate** (hours, on every type), added to every configuration, its drafts and its general screens. Boards estimated in hours now sum it, for their columns, sprints, backlog and the committed and completed scope of their sprints; **Remaining work** stays for the burndown. Upgrade: tickets with remaining work and no original estimate get their remaining work as original estimate, which hour boards summed until now.
  - Every column of a board shows the total estimate of its cards, with those not estimated counted apart; estimates read with their unit ("5 pts", "7.5 h"), in the member's locale. The board settings choose the unit with a toggle; workload always stays in hours, through assignments.
  - Board cards' columns carry their `estimate` and `unestimated`.
- **Sprint burndown** (#273)
  - A Scrum board gets a third view, **Reports**, with the burndown of its active sprint (or of a sprint it closed, to pick): what remained at the end of each day, in story points on a points board, in the remaining work entered on tickets on an hours board, done tickets counting for nothing; against the ideal line, which falls from what remained at the start to zero over the working days of the tenant calendar, flat on weekends and public holidays.
  - The history is replayed from the sprint's start: tickets added or taken out, estimates changed, tickets done or reopened, each on its day (scope added, removed or completed). A sentence tells where the last day stands ("8 pts left on 10 Nov., 2 pts more than the ideal line").
  - The chart (SVG, the theme's colors) has an equivalent table, a toggle away; it is a reusable component of the UI library for the dashboards to come.
  - `GET /api/v1/sprints/{id}/burndown`; problem `sprint.not_started`.
- **Velocity** (#277)
  - The reports of a Scrum board show its **velocity**: the committed and completed estimates of its last closed sprints (3, 6, 9 or 12; 6 by default), side by side, the oldest first, against their average ("Average: 31 pts completed per sprint"). The chart has an equivalent table, a toggle away; it is a reusable component of the UI library.
  - A sprint now keeps the estimation it started with, and closes in it, even if its board changed from points to hours meanwhile. A sprint estimated otherwise than its board now is shows in the table as such, with no bars, and stays out of the average. Upgrade: the sprints started before get their board's current estimation.
  - `GET /api/v1/boards/{id}/velocity?last=N` (1 to 50).
- **Versions and releases** (#280)
  - A project's page lists its **versions** (also in the reports of its Scrum boards): status (planned, in progress, released, archived), release date and progress by tickets done. Members with the new **Manage versions** permission create, change, release, unrelease, archive and delete them.
  - A ticket may be delivered in **several versions** of its project, as in Jira (a fix and its backport): set from its page with **Edit**, kept in its history, found with `fixVersion = "2.1"`, `IN`, `IS EMPTY`. A ticket moved to another project loses them.
  - **Releasing** a version moves its open tickets to another unreleased version (each change kept in their history) or leaves them in it.
  - **Release notes**: the done tickets grouped by type, in French or English, the others apart; copied as Markdown.
  - `GET|POST /api/v1/nodes/{id}/versions`, `GET|PATCH|DELETE /api/v1/versions/{id}`, `POST /api/v1/versions/{id}/release|unrelease`, `GET /api/v1/versions/{id}/release-notes?language=`, `PUT /api/v1/issues/{idOrKey}/fix-versions`; tickets carry their `fixVersions`; problems `version.name_taken`, `version.not_unreleased`, `version.not_released`.
  - Upgrade: roles that manage sprints (the default Project manager and Node admin among them) get **Manage versions**.
- **Epic progress** (#284)
  - An epic's page shows its **progress**: the tickets under it at any depth (sub-tasks left out) by status category, done, in progress and to do, as a segmented bar with the share done; only the tickets of projects the reader may see count.
  - The **backlog** of a Scrum board lists the epics of its tickets with their progress; one click shows only the tickets of an epic (dragging is off while filtered), another shows them all again.
  - The segmented bar is a reusable component of the UI library, colored with new `--app-status-*-bar` tokens.
  - `GET /api/v1/issues/{idOrKey}?expand=progress` (counts, story points and hours by category, `donePercent`); backlogs carry their `epics`.

### Upgrading from 0.8.0

- **Migrations**: they add sprints and their history, the backlog rank, the original estimate, versions and the versions of tickets. Existing boards stay **Kanban**; their cards now follow the board's manual rank, the tickets not ranked yet after in the filter's order, as before.
- **Original estimate**: every project configuration (published version and drafts) gets the new system field on every type and on its general screens. Tickets with remaining work and no original estimate get their remaining work as original estimate, so that boards estimated in hours, which now sum the original estimate, show the same totals as before.
- **Permissions**: roles that manage sprints (the default Project manager and Node admin among them) get the new **Manage versions**; organization admins review the custom roles that should have it.
- **Query language**: `sprint` and `fixVersion` now run (they were refused with `query.unsupported`); saved filters and boards using them start finding tickets.

## [0.8.0] - 2026-11-27

Work package **L08 Assignments, workload**: assignments of resources to tickets by segments, the daily load, the overload check, absence conflicts, the workload heatmap, load against capacity by portfolio, program, project and team, replacing a generic resource with a person, provisional booking and the availability search.

### Added

- **Assignments** (#220)
  - A resource is assigned to a ticket through one or more successive segments, each with its period and mode: a percentage of each day's actual capacity (50% of a 3.5 h Friday is 1 h 45, a public holiday 0), hours per working day, or a total effort spread evenly over the working days. One assignment per resource and ticket; segments never overlap (`assignment.segments_overlap`) and stay within the ticket's dates when it has them (`assignment.outside_issue_dates`); a resource is assigned once per ticket (`assignment.resource_taken`), never a team.
  - The ticket page shows an **Assignments** card: one block per resource with its segments, their load and the ticket's planned total; members with **Assign resources** on the project add, change and remove assignments in the **Assign a resource** dialog. Segments left outside dates changed since are flagged.
  - Every change is recorded in the event outbox (`assignment.changed`, with the days concerned) for the daily load of L08.
  - `/api/v1/issues/{idOrKey}/assignments` (list, create) and `/api/v1/assignments/{id}` (read, change, delete).
- **Daily load** (#225)
  - The load of each resource is kept day by day: one row per assignment and day, recomputed in the same transaction when an assignment is written, and by the worker within seconds when a capacity period, a calendar exception or holiday set, an absence or the default capacity changes (job `workload.recompute`, for the resources and days concerned). Deleting an assignment, or its ticket, removes its rows. The overload check and the heatmap read it.
  - The table is partitioned by month; the worker creates the partitions of the year before and the two years after, and a write creates the ones it needs.
- **Overload check** (#229)
  - Every assignment write compares the resulting load of each day with the resource's capacity (public holidays, closures and absences deducted) plus the organization's tolerance, under a lock per resource: two project managers assigning the same person at the same time never exceed their capacity together. A day is in conflict when the assignment adds load to it.
  - Blocking mode (the default) refuses the assignment with `workload.overload`, listing each day with the hours planned and available. Members with **Force overload** on the project (organization admins always) force it with `force: true`; the write is traced in the ticket's history (**forced an overload of…**) and in **Administration › Forced overloads**. Warning mode saves it; either way the ticket's **Assignments** card flags the resources taking part in an overload, with their days.
  - The **Assign a resource** dialog previews, for each day, the existing load, this assignment's and the total, overloaded days marked in text and color, with the blocking message and the **Force overload** button for those allowed. It now also has the **Provisional assignment** switch.
  - A new workload setting tells whether provisional assignments count in the check (they do by default).
  - `POST /api/v1/assignments/preview`, `GET /api/v1/tenant/forced-overloads`; assignments carry their `overloads`; the workload settings gain `overloadCountsProvisional`.
- **Absence conflicts** (#234)
  - Hours planned in hours per day or total effort that an absence leaves no room for are a conflict, per assignment and day: all the hours of a day off, only those beyond the capacity left on a half day; percentages never conflict. Conflicts follow the daily load: opened when an absence or a segment puts hours there, resolved by themselves when no longer, reopened if they come back.
  - A new notification event, **Absence conflict**, in the rules of every project configuration: by default the ticket's assignee and the Project manager role ("7 h to reschedule on PROJ-42 (absence of Nathan Roux)"), in the application and by email unless the member chooses otherwise. Only days still to come are told.
  - The resource page shows the hours in conflict on each absence; the ticket's **Assignments** card lists the days and hours to reschedule.
  - `GET /api/v1/workload/conflicts` (by resource, project and status; the tickets the member sees); assignments carry their open `conflicts`, absences their `conflictMinutes`; notifications gain `absence_conflict` and its `conflict`.
- **Assignments of a resource** (#239)
  - The resource page has two tabs: **Capacity and calendar**, and **Assignments**, which lists its assignments by project with their tickets, periods, values and load, provisional ones and those in overload or absence conflict marked; ongoing and upcoming ones first, past ones on demand. Members who assign resources on a project change an assignment there through the **Assign a resource** dialog (with the same overload check) or remove it after confirmation.
  - Time on tickets the member does not see, on a confidential project or one not granted to them, shows as **Busy**: its periods and hours, without ticket nor project.
  - `GET /api/v1/resources/{id}/assignments` (period, pages, `expand=issue`).
- **Workload heatmap** (#242)
  - The **Workload** menu opens on a heatmap of the active resources by day, week or month, each cell colored by occupation (under 40%, 40 to 70%, 70 to 95%, 95 to 100%, overload beyond the capacity plus the tolerance), absences and non-working periods shown apart, provisional load and load on tickets the member does not see hatched. Filters by team, and by portfolio, program or project (the resources with load there, their whole load shown); provisional load in or out; a team average row.
  - A cell, clicked or opened with the keyboard (arrows, Home/End, Page Up/Down, Enter, the focused cell said by screen readers), shows in a side panel the capacity, the planned hours and the gap, the overloads forced there, and the tickets behind the load, those the member does not see as **Busy (confidential)**. A **Table** view gives the same data in an accessible table.
  - The heatmap is drawn on a canvas, only what is in view: 200 resources over 3 months read in about 150 ms. Weekly and monthly sums are precomputed for a year back and two years ahead, kept up to date by the worker within seconds of a change of load or capacity.
  - `GET /api/v1/workload/heatmap`, `GET /api/v1/workload/cell`.
- **Load against capacity by node and team** (#248)
  - Portfolio, program and project pages, and team pages, show a **Load and capacity** card: per month (or week), the hours planned against the capacity, with the share used and overloaded periods said in words.
  - A node sums its distinct projects, a project reached twice once, each with the weighting of its link; confidential projects count without detail. A project's capacity is its resources' capacity in proportion to their load there, so that a person shared between two programs is never counted twice. A team sums its active members.
  - The planned load and capacity of the hierarchy's indicators are now fed by the assignments, and kept up to date within seconds.
  - `GET /api/v1/nodes/{id}/workload`, `GET /api/v1/teams/{id}/workload`.
- **Replacing a generic resource with a person** (#252)
  - Organization admins and resource managers replace a generic resource with a person from its page (**Replace with a person**). Its assignments move to the person from today on: days before today stay on the generic resource, a segment across today is cut (a total effort shared in proportion to its working days), and segments join the person's assignment of the same ticket when there is one. Tickets of archived projects stay.
  - Before replacing, the dialog previews the assignments that move, the tickets where the person's segments and the moved ones would take a same day (which refuse the replacement, `assignment.segments_overlap`) and the person's days it would overload, checked as for an assignment: in blocking mode, forcing needs **Force overload** on every project concerned, and is traced.
  - Each ticket's history records it (**replaced … with …**). The generic resource is deactivated afterwards, unless unchecked.
  - `POST /api/v1/resources/{id}/replacement`, `POST /api/v1/resources/{id}/replacement/preview`.
- **Confirming a provisional assignment** (#255)
  - A provisional assignment (hatched in the heatmap, counted in the overload check or not by the organization's setting) gets a **Confirm** button on the ticket's Assignments card and on the resource's Assignments tab: it becomes firm and is checked for overload as a firm assignment. In blocking mode, those with **Force overload** are asked whether to force it (traced); the others are told the days.
  - `POST /api/v1/assignments/{id}/confirm` (with `If-Match`).
- **Availability search** (#258)
  - A new **Availability** tab of the Workload screen finds who has a number of free days (working days entirely free, not necessarily in a row) or free hours over a period of up to 92 days, optionally in a team, most free time first, with their free time, free days and planned load against capacity. Free time is the capacity (absences, public holidays and closures deducted) less the load, day by day; the overload tolerance is not counted as free time. Provisional load counts unless left out. Load on tickets the reader does not see reduces it without naming them.
  - Each resource found opens in the heatmap on its days, with its details; the heatmap now opens from a link on a scale, period, team and resource.
  - `GET /api/v1/workload/availability` (also for the MCP tool `find_availability`, L16).

### Upgrading from 0.7.0

- **Migrations**: they add assignments, the daily load (partitioned by month), the absence conflicts and the precomputed load sums. No existing data is converted; the worker computes the load sums and keeps the partitions, so it must run.
- **Overload check**: it applies from this version, in **blocking** mode with no tolerance unless an organization admin changed them in 0.7.0; provisional assignments count by default. Organization admins review the mode, the tolerance and the provisional setting in Administration, Workload, and give **Force overload** to the roles that may go beyond capacity.
- **Notifications**: every project configuration gets the rule of the new **Absence conflict** event (the ticket's assignee and the Project manager role); adjust it in the configuration's notification rules if needed.
- **Indicators**: the planned load and capacity of portfolios, programs and projects are now fed by the assignments; they fill in within seconds of the first assignments.

## [0.7.0] - 2026-11-24

Work package **L07 Resources and capacity**: resources (persons and generic roles) and teams, weekly capacity historized by effective date, calendars with French public holidays and sites, absences by whole or half days, and the capacity of each day, read for one resource or for hundreds at once.

### Added

- **Resources** (#194)
  - Persons, linked to a member's account or not (a subcontractor who never signs in), and generic resources (an unnamed role such as "Rust developer"), with an optional job title. A linked person shows the member's name; a member is linked to one resource at most (`resource.account_taken`), and only an internal member of the organization. Resources are deactivated, never deleted.
  - A member who leaves the organization leaves their resource behind, unlinked and inactive, under the name it showed; erasing the member (in the organization or everywhere) replaces that name by their pseudonym.
  - A new organization role, **Resource manager**, manages resources as the organization admin does; every internal member reads them.
  - The **Workload** menu opens on the resources (filters by kind and status, search, pages), with a dialog to create and edit them and a page per resource.
  - `/api/v1/resources` (list, create, read, change) and `GET /api/v1/resources/linkable-accounts`. `TenantRole` gains `resource_manager`.
- **Teams** (#198)
  - Teams group resources for views and filters; a resource may belong to several teams, and leaving one keeps its assignments. A team has a translatable name, unique in the organization, and an optional description. Organization admins and resource managers manage them; every internal member reads them.
  - The **Workload** screen has two tabs, Resources and Teams. The resource list filters by team, a resource's page lists its teams, and each team has a page where its resources are added (found by name) and removed.
  - `/api/v1/teams` (list, create, read, change, delete) and `PUT`/`DELETE /api/v1/teams/{id}/members/{resourceId}`; `GET /api/v1/resources?team=`. A resource now tells its `teams`.
- **Weekly capacity** (#202)
  - A resource's hours per weekday, historized by effective date: "Part time 80% from 1 March". Before its first period, or without any, the organization's default applies as it stands. One period per resource and date (`capacity_pattern.date_taken`); durations are kept in minutes.
  - The resource page shows a **Weekly capacity** card: each period with its hours per day ("7 h", "3 h 30") and weekly total, its label, and "planned" when it starts later. Hours are typed as 7, 3.5, 3,5 or 3:30. Organization admins and resource managers add, change and delete periods.
  - A **Workload** tab in Administration lets organization admins change the default capacity, the overload tolerance and the overload mode (used from L08).
  - Every change is recorded in the event outbox (`resource.capacity_changed` with the days concerned, `tenant.capacity_changed`) for the load computation of L08.
  - `/api/v1/resources/{id}/capacity-patterns` (list, create, change, delete) and `GET`/`PUT /api/v1/tenant/workload-settings`.
- **Calendars and public holidays** (#207)
  - Every organization has its calendar, with the French public holidays computed for any year; sites ("Paris", "Strasbourg") have theirs, with the organization's holidays, the Alsace-Moselle ones or none. A resource belongs to a site, or to none.
  - Dated exceptions at three levels — the organization, a site, a resource — the closest deciding: a holiday added, a closure, or a day worked that cancels a holiday. Working weekdays stay those of the capacity.
  - A **Calendars** tab in Workload lists the calendars; each has a page with its holidays and exceptions by year. The resource page shows its site and a month grid (holidays, closures, days not worked, its own exceptions), navigable with the keyboard; managers add an exception by choosing a day.
  - Every change is recorded in the event outbox (`calendar.changed`, `resource.capacity_changed`) for the load computation of L08.
  - `/api/v1/calendars` (list, create a site, read, change, delete), `GET /api/v1/calendars/{id}/year`, `/api/v1/calendars/{id}/exceptions` and `/api/v1/resources/{id}/exceptions` (create, change, delete), `GET /api/v1/resources/{id}/days` (each day's status and capacity). A resource takes a `calendarId` and tells its `site`.
- **Absences** (#212)
  - Leave, training or other time off, from a first to a last day, possibly starting or ending at noon; a half day removes half of the day's capacity, a whole day all of it. Absences of a resource never overlap (`absence.overlap`).
  - The person linked to a resource declares their own, from the resource page or **My absences** in My account; organization admins and resource managers declare anyone's and are recorded as the declarer. Everyone sees the dates and kind; the comment is for the person and the managers, and goes when the person is erased.
  - The resource page shows an **Absences** card and the absences on its month grid; `GET /api/v1/resources/{id}/days` tells each day's absence and remaining capacity.
  - Every change is recorded in the event outbox (`resource.absence_changed`) for the load computation of L08.
  - `/api/v1/resources/{id}/absences` (list, declare, change, delete) and `GET /api/v1/resources/mine`.
- **Capacity of each day** (#216)
  - A single computation of a day's capacity — the weekly pattern, less the public holidays and closures of the resource's calendars, less its absences — shared by every screen and, from L08, by the load. A morning off and an afternoon off on the same day take the whole day.
  - The resource page shows the hours left on a half day off, the month's total under its grid, and a **Capacity over the next 4 weeks** card, week by week.
  - `GET /api/v1/capacity`: the minutes of each day and the days off of many resources at once — named ones, a team's, or every active resource —, 200 per page, up to 366 days; 200 resources over 3 months are read in under 200 ms.

### Fixed

- The API and the worker listen for SIGTERM and Ctrl+C from the start of their startup: a stop requested while they start (migrations, connections, storage check) is now a graceful shutdown, no longer an abrupt kill. This also fixes the worker test `stops_cleanly_on_sigterm`, which failed now and then under load.

### Security

- **cookie 0.18.3 and url 2.5.9** (backend dependencies): fix RUSTSEC-2026-0594 and RUSTSEC-2026-0592, published after 0.6.0.

### Upgrading from 0.6.0

- **Resources**: the migrations add resources, teams, capacity periods, calendars and absences; no existing data is converted, and the workload screens start empty. Organization admins create the resources (linking members' accounts where relevant) and the sites; to let someone else manage them, give them the new **Resource manager** role in Administration, Members.
- **Calendars**: every existing organization gets its calendar with the French public holidays. Organizations in Alsace-Moselle, or with closures or bridge days, adjust it in Workload, Calendars.
- **Default capacity**: resources without a capacity period work the organization's default week (7 h × 5 days unless changed). Organization admins review it in Administration, Workload, with the overload tolerance and mode that L08 will use.


## [0.6.0] - 2026-11-19

Work package **L06 Search and Kanban**: a query language with a visual builder and suggestions, full-text search with typo correction, saved and shared filters, Kanban boards, CSV and Excel exports of list views, and bulk actions on a search result.

### Added

- **Search with the query language** (#168)
  - A JQL-like language (specification §6): comparisons, `IN`, `IS EMPTY`, `~` on text, `AND` / `OR` / `NOT` and parentheses, durations (`created > -7d`), `currentUser()`, `now()`, `startOf…()` and `endOf…()` (day, week, month, year), `descendantsOf("PORTF-HR")`, and `ORDER BY`. Fields and values are stable keys; dates are read in the member's time zone.
  - `POST /api/v1/search` with `{query, fields, expand, cursor, limit}`: the tickets of the projects the member sees, the total on the first page, a cursor for the next ones. A query that cannot run answers `query.invalid` with the reason, the character position and what was expected.
  - The Search screen (mockup 15): the query runs on Enter and stays in the address (`/search?q=…`); results in a virtualized table with the total, the next page loaded while scrolling, columns chosen from a menu (kept in the browser), and sorting a column sorts the query. A refused query is explained at its position, the part concerned selected in the field.
  - `sprint` and `fixVersion` are understood but answer `unsupported` until sprints and versions come (L09); `text ~` matches the summary and the description until full text comes (#177).
- **Writing queries without knowing the syntax** (#173)
  - A visual builder: projects, types, statuses, assignees ("Me" included), priorities, due date and creation date (presets such as "Overdue" or "Last 7 days", or a custom range), text; it writes the query, and reads back a query made of such criteria. Any other query stays in the editor, with a word why. The screen opens in the last mode used (the builder the first time).
  - The query editor suggests what may come at the cursor: fields (custom ones included), the operators of a field, keywords, functions, and values with their labels (statuses, types, priorities, members, the projects and nodes the member sees). Arrows, Enter and Escape, or Ctrl+Space to ask.
  - `POST /api/v1/search/suggestions` (`{query, cursor}`) and `POST /api/v1/search/parse` (the query as a tree).
- **Full-text search** (#177)
  - `text ~ "outage"` searches the title, the description and the comments, with French and English stemming, accents ignored. Without `ORDER BY`, the most relevant tickets come first, those holding the words in their own text before those holding them in a comment only.
  - Typos are corrected against the words already written in the organization, by edit distance (swapping two letters counts as one edit): none under 4 letters, one edit up to 7, two beyond. Corrected matches rank below exact ones.
- **Saved filters** (#180)
  - A query is saved under a name and an icon, private or shared with groups or the whole organization; the panel of the Search screen lists the member's own and those shared with them. Its owner alone changes it; an organization admin may delete a shared one. A member who leaves takes their private filters with them; shared ones stay.
  - `/api/v1/saved-filters` (list, create, read, change, delete) and `GET /api/v1/saved-filters/share-groups`.
- **Kanban boards** (#183)
  - A board belongs to a portfolio, program or project, and shows the tickets of its filter in columns mapped to statuses (by key, across configurations). A column may cap its work in progress: reached, then highlighted once exceeded. Cards are grouped in swimlanes by assignee or by epic, narrowed by the board's quick filters, and show their type, blockers, epic, estimate (points or hours, per board), priority and assignee.
  - Dragging a card to another column runs the transition of its workflow that leads there, with its conditions, validators and post-functions; a transition with fields opens its form first, several leading there are offered to choose from. Where none leads, or its condition is not met, the card goes back and the reason shows. Each card's menu moves it with the keyboard alone. Moves by others show as they happen.
  - Whoever sees the node sees its boards, each seeing only the tickets they may see; the new permission **Manage boards** on the node creates, configures and deletes them. A new board starts with a column per status category and the quick filters "My tickets" and "Bugs". The boards of a node are a link away from its page.
  - `/api/v1/boards` (list, create, read, change, delete), `GET /api/v1/boards/statuses`, `GET /api/v1/boards/{id}/cards` and `POST /api/v1/boards/{id}/moves`.

- **CSV export of list views** (#188)
  - An **Export** menu on the Search screen and on My tickets: the tickets of the query as the member sees them, with the columns displayed, headers in their language. UTF-8 with a byte order mark, ISO dates and times, dot decimals; a text starting like a formula (`=`, `+`, `-`, `@`) is neutralized.
  - Up to 1,000 tickets, the file downloads at once. Beyond, the worker writes it and the member is notified when it is ready: a new **Export ready** notification, in the bell and by email as the member chooses (in the application only by default; emailed at once, never in the digest). Up to 100,000 tickets; the file is kept 24 hours, for its requester only.
  - `POST /api/v1/exports` (`201` ready, `202` queued, `422` `export.too_large`), `GET /api/v1/exports`, `GET /api/v1/exports/{id}` and `GET /api/v1/exports/{id}/file` (a short-lived link to the storage). Notifications may now be about something else than a ticket: `MemberNotification` gains `export`, and its `issueId`, `issueKey` and `issueSummary` are `null` for an export. Member notifications and preferences use the event type `MemberNotificationEvent` (the ticket events and `export_ready`); configuration rules keep `NotificationEvent`.
- **Excel export of list views** (#191)
  - The Export menu offers an Excel file (`.xlsx`) beside CSV, with the same columns, headers and limits, in the background beyond 1,000 tickets. Cells are typed: numbers as numbers, due and start dates as dates, creation and change times as date-times in UTC (said in their header); texts stay texts, never run as formulas. `POST /api/v1/exports` takes `"format": "xlsx"`.
- **Bulk actions on a search result** (#528)
  - The Search screen gains a selection column: tick tickets, or every loaded one, then all the results of the query. A bar shows the count and the actions **Modify**, **Change status** and **Move**.
  - Modify sets the priority, assignee, start and due dates, and the custom fields shared by every selected ticket. Change status offers only the statuses a transition reaches, each ticket running its own workflow's transition. Move uses one type and status mapping for the batch; sub-tasks follow their parent.
  - Each ticket is changed in its own transaction, with its version check, history line and notifications. Tickets the member may not change, or that a transition or validator refuses, are left unchanged; the report lists what became of each, with the reason or the new key.
  - Up to 100 tickets, the action runs within the request and its report shows at once. Beyond, the worker runs it (at most 10,000 tickets) and the member is notified when it is done: a new **Bulk action done** notification, in the bell and by email as the member chooses (in the application only by default; emailed at once, never in the digest), leading to the report's page. Reports are kept 7 days, for their requester only.
  - `POST /api/v1/bulk-actions/options`, `POST /api/v1/bulk-actions/move-plan`, `POST /api/v1/bulk-actions` (`200` done, `202` running, `422` `bulk.too_many`) and `GET /api/v1/bulk-actions/{id}`. `MemberNotification` gains `bulk`; `MemberNotificationEvent` gains `bulk_done`.

### Changed

- **Every node has a key** (#168): portfolios and programs now carry one too (2 to 20 capitals, digits and dashes, such as `PORTF-HR`), unique in the organization together with project keys, so that queries can name them (`descendantsOf("PORTF-HR")`). It is entered in the creation dialog and may be changed in the General tab; a project's key still never changes. API: `key` is required to create any node and always present in node responses; `PUT /nodes/{id}` accepts a new `key` for a portfolio or program.

### Fixed

- The owners field of a node's General tab no longer breaks the accessibility rules once an owner is chosen (the search input sat inside the chip grid).

### Upgrading from 0.5.1

- **Manage boards**: the migration gives the new permission to every role that manages sprints (the default "Project manager" and "Node admin" roles among them). Review the roles that should manage boards in Administration, Roles. Permissions cached before the upgrade expire within 5 minutes.
- **Full text**: the migration indexes the text of every existing ticket and comment, and builds each organization's word list for typo correction; on large organizations, it takes a few minutes.
- **Exports and bulk actions**: large exports and bulk actions over 100 tickets run in the worker, which must be running. Export files go to the existing object storage bucket (under `<organization id>/exports/`) and are deleted after 24 hours; bulk action reports are deleted after 7 days. Members get the two new notifications, **Export ready** and **Bulk action done**, in the application only until they choose email in their preferences.
- **Node keys**: the migration gives every existing portfolio and program a key made of its type and name (`PORTF-RESSOURCES-HUM`, `PROG-MODERNISATION-D`, numbered when taken). Administrators should review them in each node's General tab before saving filters that use them.

## [0.5.1] - 2026-11-18

Security fix of 0.5.0: the email client had known vulnerabilities, and the dependency checks no longer passed.

### Security

- **lettre 0.11.24** (#537), the SMTP client sending every email (invitations, password resets, notifications): fixes RUSTSEC-2026-0560 to 0565. These cover STARTTLS response injection by a man in the middle, SMTP command injection through bare CR or LF, a quoted local part sent to another address, panics on an `EHLO` reply or a display name holding CR or LF, and unbounded buffering of an SMTP reply.

### Fixed

- **The status menu of a ticket** no longer closes by itself right after a transition (#526). The page reads the ticket again on the real-time echo of the member's own change; meanwhile the menu turned into a plain status for an instant, which closed it when it was open. It now keeps the transitions shown until the new ones are read.
- **The up and down buttons of the configuration lists** (fields of a screen, post-functions of a transition, issue types) move the item pressed, even pressed again before the list is drawn anew (#532). They used the row's position as last drawn: two quick presses could move another item, or reorder the issue types twice from the same order.

### Changed

- **Dates and times** are handled by `time` instead of `chrono` (#531), which is no longer maintained (RUSTSEC-2026-0543). The API answers exactly as before: times in RFC 3339 (UTC), dates as `YYYY-MM-DD`, the same OpenAPI contract.
- **npm audit** (#535): a high or critical advisory with no fixed version may be accepted in the build and test tools only, until a review date (`web/audit-exceptions.json`). What ships still has no exception. Accepted until 2027-01-15: picomatch (GHSA-fc5q-39xc-vjpf, ReDoS on crafted glob patterns), which never ships and only reads the glob patterns of the project's own configuration.

### Upgrading from 0.5.0

- Nothing to do besides pulling the 0.5.1 images: no migration, no new secret, no configuration change.
- Signed-in members stay signed in: sessions written by 0.5.0 are read as they are.

## [0.5.0] - 2026-11-16

Work package **L05 Tickets and collaboration**: tickets with their fields, workflow and relations, rich comments with mentions, attachments scanned by an antivirus, the history of every change, notifications in the app and by email, real-time updates, and the migration of tickets when a configuration change is published.

### Added

- **Tickets** (#130)
  - Created from a project page ("New ticket") or from "My tickets", with the type's creation screen; keys per project (`PLAT-142`) allocated without gaps under concurrency; a fixed priority list of five levels.
  - The description is rich text (Tiptap editor), stored as a document and rendered by the server to sanitized HTML.
  - The ticket page (mockup 03): type and key, summary, status, description, details and custom fields, project.
- **Editing and moving** (#136)
  - An "Edit" dialog shows the type's view screen for the current status; saving checks the version read (`If-Match`, 412 when someone changed it meanwhile).
  - A ticket moves to another project with its sub-tasks: new keys, the former ones still open it; values of fields the target configuration lacks are listed, then dropped.
- **Links and sub-tasks** (#140)
  - Blocks, depends on, duplicates and relates to, each read from both tickets; sub-tasks added from their parent; the parent changes within the project, the type hierarchy enforced. A minimal ticket search (key, former key or summary) finds what to link.
- **Status transitions** (#515)
  - The transitions the workflow offers from the current status, as buttons on the ticket page; who may take each, the fields it asks for (transition screen), the fields required at the target status, then its post-functions (assign, set or clear a field, add a comment).
- **Comments** (#144)
  - Rich text with @mentions, internal by default or public; the author edits and deletes theirs, moderators delete any (a placeholder stays).
- **Attachments** (#148)
  - Uploaded and downloaded directly from the S3 storage with presigned URLs, on the application's own origin; every file is scanned by ClamAV before it can be downloaded, an infected one deleted. Image thumbnails, a size limit and a storage quota per tenant, one stored copy of a file uploaded twice.
- **History** (#153)
  - Every change of a ticket is recorded with who made it, when and from where (interface, API, MCP, import, system): the Activity tab tells it in sentences, a description before and after on demand, deleted comments for moderators only.
- **Notifications** (#157)
  - Ticket created, assigned, status changed, commented and mentioned notify the people the configuration's rules name, watchers included (Watch / Unwatch on the ticket page). A bell with the unread count, a notifications page, and preferences per event for the app and email, with an optional daily digest.
- **Real time** (#163)
  - The ticket page and the bell follow changes as they happen (Server-Sent Events); while a form is open, someone else's change shows a warning instead, the input kept.
- **Migrating tickets on a configuration change** (#125, #127)
  - The mapping wizard counts the tickets of every project of the configuration; once confirmed, the worker moves them batch by batch, each change in their history by the system, then publishes the draft. A migration interrupted midway resumes without moving a ticket twice. Publishing directly is refused while tickets use a removed status or type (`config.migration_required`).

### Upgrading from 0.4.0

- **Migrations** run at start-up (`migrate` service): tickets, links, comments, the history (`audit_log`) and the event outbox (both partitioned by month), attachments, watchers and notifications, all protected by Row-Level Security.
- **New secrets** `s3_access_key` and `s3_secret_key`: run `deploy/scripts/generate-secrets.sh` again. An installation from 0.4.0 already has `seaweedfs_s3_config`: the script takes both keys from it, so the storage keeps its identity.
- **Attachments** use the `seaweedfs` and `clamav` services and Traefik's route of the `/mlbpp-attachments/` prefix (all in `deploy/compose.yaml`). A proxy in front of Traefik must keep the Host header. On its first start ClamAV downloads its signatures for a few minutes: uploads stay "Scanning" meanwhile. Back up the `seaweedfs-data` volume besides the database (see "Attachments" in `deploy/README.md`).
- **New variables** (optional): `ATTACHMENT_MAX_BYTES` (50 MB by default, at most 100 MB); the worker now reads `PUBLIC_URL` for the links of notification emails, and `CLAMAV_ADDR` (set by `compose.yaml`).
- **Real time** goes through Valkey (one stream per tenant) and long-lived `GET /api/v1/events` connections: a proxy in front of Traefik must not buffer them.

## [0.4.0] - 2026-11-14

Work package **L04 Project configuration**: shared project configurations with their issue types, workflows, fields, transition rules, screens and notification rules, edited in a draft and published to every project at once, with the status and type mapping wizard.

### Added

- **Project configurations** (#95)
  - A configuration gathers a project's issue types, fields, workflows, screens and notifications; several projects share one, each project has exactly one. Every tenant gets a default configuration, which existing and new projects use.
  - Changes go to a draft shared by the configuration admins (tenant admins and configuration admins); publishing applies them to every project at once, after the list of the projects affected. A project detaches by duplicating its configuration.
  - Administration › Project configurations, the configuration page with its tabs, and the Configuration tab of a project's settings. Labels are translatable (French and English) everywhere.
- **Issue types** (#100)
  - Epic, Story, Task, Bug and Sub-task by default, each with its icon, color and the types it may sit under; sub-tasks always have a parent. Types are reordered by drag and drop or with the keyboard.
- **Workflows** (#109)
  - Statuses in three categories (To do, In progress, Done) with a portal label, and transitions from a status or from any; a standard workflow (mockup 11) for every type, more workflows added or copied.
  - Edited in tables, shown as a read-only graph. What keeps a workflow from being published (no initial status, a status nothing leads to…) is listed, and publishing waits for it (`workflow.invalid`).
- **Custom fields** (#104)
  - The 14 field types of the MVP with their options; the system fields Points and Remaining work.
  - Hidden, visible or required per issue type and per workflow step, in one grid per workflow; a published list value is deactivated rather than removed.
- **Transition rules** (#114)
  - Who may take a transition (roles on the project or groups), the fields it requires, and post-functions run in order: assign, set or clear a field, add a comment. Tickets (L05) apply them.
- **Screens** (#118)
  - General creation and view screens, screens for one type, and named transition screens attached to transitions; the field rules win over a screen (hidden fields left out, required ones added).
- **Notification rules** (#122)
  - Whom ticket created, assigned, status changed, commented and mentioned notify: the reporter, the assignee, watchers, the people mentioned, roles, groups or members; never the author of the change. Jira-style defaults; tickets (L05) send them.
- **Status and type mapping wizard** (#126, #128)
  - When a draft removes statuses or types that tickets use, publishing maps each to one the draft keeps (mockup 13; `mapping_incomplete` until all are) and migrates in the background, publishing once done.
  - Moving the tickets themselves comes with tickets in L05 (#125, #127, #129): until then no ticket needs moving.

### Upgrading from 0.3.0

- **Migrations** run at start-up (`migrate` service): the configuration tables (versions, types, workflows, fields and their rules, screens, notification rules, migrations), all protected by Row-Level Security. Every tenant gets its default configuration, which its projects use.
- No new secret nor variable. The worker runs the new `config.migration` job; nothing to configure.

## [0.3.0] - 2026-11-13

Work package **L03 Hierarchy**: portfolios, programs and projects, several weighted parents, roles granted on nodes and inherited, confidential projects, aggregated indicators, and archiving.

### Added

- **Portfolios, programs and projects** (#71)
  - Nodes with a name, a project key unique per tenant, description, objectives, dates, health (on track, at risk, off track) and owners, under `/api/v1/nodes`.
  - The attachment matrix and cycle prevention are enforced in the database; a closure table answers ancestors and descendants.
  - Settings of a node at `/nodes/:id/general`, and "Add a child", which creates the node and its link.
- **Several weighted parents** (#75)
  - A node is linked to several parents, each link with a weighting (0 to 100 %, default 100).
  - The "Attachments and permissions" tab: Parents card with the weighting and detach, a parent search that says why a candidate is refused, Children card.
  - Errors `node.parent_not_allowed` and `node.cycle` (409); two concurrent links closing a cycle are serialized.
- **Roles granted on nodes** (#80)
  - A role granted to a member or a group on a node applies to it and to everything below; with several parents, access is the union of every path.
  - Tenant admins, and members who manage the members of a node, grant roles within their own permissions only.
  - The "Effective access" card says where each role comes from (direct, or inherited from which node), and grants or revokes roles.
- **Confidential projects** (#84)
  - A confidential project only hears the roles granted on it, which still apply below it; the switch is audited.
  - A member who sees a parent without access to the project finds it veiled: "Confidential project", with no name, key, owner or real id. No name of a node a member cannot see leaves the API.
  - `node.confidential_lockout` (409): an administrator whose role is only inherited cannot shut themselves out.
- **Aggregated indicators** (#87)
  - A node shows its planned load, consumed capacity, open and late tickets over its distinct descendant projects: a project reached through several paths counts once, the weighting applies at its parent only, archived projects are left out, confidential ones counted apart.
  - Precomputed by the worker a couple of seconds after a change (`node.aggregates` job, changes in a burst share one job). See `docs/en/developer-guide/aggregates.md`.
  - `/nodes/:id` is now the view of a node (indicator cards and the tree of what is under it); the Portfolios page shows the top of the hierarchy as the same tree. `GET /api/v1/hierarchy` browses it one level at a time.
  - Tickets (L05) and workload (L08) will feed the figures; until then, indicators show the number of projects and zeros.
- **Archiving** (#92)
  - A project is archived or restored from the "Archiving" tab of its settings, after a confirmation; the change is audited.
  - An archived project is read-only (`node.archived`, 409, on every write on it, its links and its children), leaves the active lists and its ancestors' indicators, and comes back once restored. Sub-projects are archived first and restored after.
  - The Portfolios page switches between the hierarchy and the archived projects (`GET /api/v1/nodes?archived=true`).

### Fixed

- Deleting a group now forgets the cached permissions of its members at once (#498).

### Security

- OIDC sign-in: `jsonwebtoken` 10.4 (GHSA-h395-gr6q-cpjc, CVE-2026-25537: a time claim of the wrong type skipped its check). Its signatures are checked with `ring` through the application's own provider, keeping the `rsa` crate and `aws-lc` out; ID tokens not valid yet (`nbf`) are refused too.
- Development tools: `minimatch` 11 forced under eslint and typescript-eslint (denial of service through glob patterns); nothing of it ships.

### Upgrading from 0.2.0

- **Migrations** run at start-up (`migrate` service): the hierarchy, node grants and aggregates tables, all protected by Row-Level Security.
- No new secret nor variable. The worker runs the new `node.aggregates` job; nothing to configure.

## [0.2.0] - 2026-11-12

Work package **L02 Identities, roles, permissions**: accounts and tenants, sign-in (password, two-step verification, the organization's identity provider), members and groups, node roles and the permission engine, My account, and the GDPR rights.

### Added

- **Tenants** (#34)
  - Platform super admins create, change and delete tenants through `/api/v1/platform/tenants`. A deleted tenant stops resolving at once and is purged in the background.
  - Settings per tenant: language, time zone, default capacity, overload tolerance and mode, quotas.
  - The first tenant and its super admin are bootstrapped at the first start (`BOOTSTRAP_*`).
- **Local sign-in** (#38)
  - Global accounts with Argon2id passwords, and memberships per tenant (internal or external, tenant role).
  - Sessions in Valkey, behind `HttpOnly` cookies with a CSRF token.
  - Password reset by email, through the worker's job queue; sign-in and reset requests are rate-limited.
- **Two-step verification** (#44): authenticator app (TOTP) with 8 single-use backup codes; a tenant can require it.
- **Single sign-on** (#48)
  - OIDC providers per tenant (Entra ID, Google, Keycloak…), with encrypted client secrets.
  - Members are matched by their verified email or a directory claim.
  - A tenant can require SSO for its internal members; local accounts (contractors, the bootstrapped admin) keep their password.
- **Several tenants per account** (#52): the organization selector switches tenants through a one-time link, under the target tenant's policy. External accounts never reach the internal application.
- **Members and groups** (#55)
  - Administration › Members: search, filters, invitations by email (accepted on a page that creates or joins the account), access changes and removal. The last tenant admin always stays.
  - Administration › Groups.
- **Node roles and permissions** (#60)
  - A fixed permission catalog, and roles as sets of permissions edited in Administration › Roles. Four default roles per tenant.
  - The permission check answers 403 `permission.denied`; effective permissions are cached in Valkey and invalidated by changes. Grants on hierarchy nodes come with L03.
- **My account** (#64)
  - Language and time zone of the account, applied in every tenant.
  - Password change, which ends the other sessions.
  - Two-step verification, and the open sessions with their device and latest activity, ended one by one.
- **GDPR** (#67)
  - Export of one's personal data as JSON.
  - Erasure by anonymization: the account itself (with its password, or a recent SSO sign-in, and its email typed) or a platform super admin erases a global account; a tenant admin erases a member from their tenant only. Erased members appear as "Deleted user #N"; every erasure is audited.
  - Technical logs, which hold client IP addresses, are rotated and kept 6 months by Loki.
- **Development** (#487, #489, #491): `just clean-cache` frees the build caches; the local stack also answers on https://127.0.0.1:18443.

### Changed

- Debug builds keep line tables only, and no debug information for dependencies: the build caches are about three times smaller.

### Upgrading from 0.1.0

- **New secrets**, created by `deploy/scripts/generate-secrets.sh`:
  - `data_encryption_key`: encrypts the TOTP and OIDC client secrets; keep a copy with the backups;
  - `bootstrap_admin_password`;
  - `smtp_url`: a placeholder, to replace with your SMTP server.
- **New variables:** `PUBLIC_URL` (links of the emails) and `MAIL_FROM`; `BOOTSTRAP_ADMIN_EMAIL` to bootstrap the first super admin. The worker now also needs `VALKEY_URL` (compose provides it).
- **Migrations** run at start-up (`migrate` service). See `deploy/README.md` and `deploy/.env.example`.

## [0.1.0] - 2026-11-10

Work package **L01 Technical foundation**: the base every later work package builds on. It ships no business feature yet: the screens are placeholders, and the only API resource is the reference resource that new endpoints copy.

### Added

- **Backend** (Rust workspace: `domain`, `infra`, `api`, `worker`, `mcp`; #1)
  - Configuration from environment variables, with secrets read from files (`*_FILE`); graceful shutdown.
  - PostgreSQL 18 with migrations, two roles (owner, runtime without `BYPASSRLS`) and row-level security on every business table; the tenant is set per transaction and cannot be forgotten (`TenantTx`); single- or multi-tenant mode (#5).
  - RFC 9457 Problem Details errors with a catalog of stable codes, including for framework errors; reference resource `/api/v1/reference-items` showing every API convention: validation with field errors, `ETag`/`If-Match`, `Idempotency-Key`, cursor pagination, field selection, translated labels (#10).
  - OpenAPI 3.1 contract generated from the code, served at `/api/v1/openapi.json`, with self-hosted interactive documentation at `/api/v1/docs/` (#14).
  - Health endpoints `/health/live` and `/health/ready` in every service; JSON logs with a correlation ID (`x-request-id`); OpenTelemetry traces and metrics exported in OTLP when configured (#31).
- **Front end** (Angular 22 workspace: `app`, `portal`, `ui`; #14, #17)
  - Typed API client generated from the contract, with errors turned into translated `ApiProblem`s.
  - Material 3 theme with light and dark modes from tokens only; self-hosted Roboto and Material Symbols.
  - Application shell with the navigation of the mockups, translations in French and English (Transloco), locale-aware date and number formatting (planning dates never converted through UTC).
  - Shared status and type chips, empty, error and loading states.
- **Deployment** (#22)
  - Production images: non-root, distroless for the Rust services, nginx with a strict Content-Security-Policy for the front end, PostgreSQL with pgBackRest; an SBOM for each.
  - Docker Compose stack: Traefik (TLS, load balancing), web, api, worker, mcp, PostgreSQL, Valkey, SeaweedFS, ClamAV; profiles `sso` (Keycloak) and `observability` (Prometheus, Loki, Tempo, Alloy, Grafana with a dashboard); `api` and `worker` scale horizontally.
  - Scheduled, encrypted pgBackRest backups with WAL archiving; technical log retention of 6 months by default.
- **Quality** (#26)
  - Unit, integration (real PostgreSQL), end-to-end (Playwright) and accessibility (axe-core) tests.
  - License policy enforced on Rust crates and npm packages, RustSec and npm advisories, secret scan of the git history.
  - CI: every step a `just` recipe (`just ci` locally), GitHub Actions only calls them; release workflow publishing the images to GitHub Container Registry.

[0.20.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.20.0
[0.19.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.19.0
[0.18.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.18.0
[0.17.1]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.17.1
[0.17.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.17.0
[0.16.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.16.0
[0.15.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.15.0
[0.14.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.14.0
[0.13.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.13.0
[0.12.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.12.0
[0.11.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.11.0
[0.10.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.10.0
[0.9.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.9.0
[0.8.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.8.0
[0.7.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.7.0
[0.6.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.6.0
[0.5.1]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.5.1
[0.5.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.5.0
[0.4.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.4.0
[0.3.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.3.0
[0.2.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.2.0
[0.1.0]: https://github.com/argoleon/MyLittleBigProjectPlanner/releases/tag/v0.1.0
