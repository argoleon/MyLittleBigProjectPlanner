# Tickets

A ticket (`issue`) belongs to one project and follows the **published** version of that project's configuration (specification §5, §15). This page explains how tickets are stored and created (L05-US01), for the stories that edit, link, comment on and notify about them.

| Layer | File | Holds |
| --- | --- | --- |
| Rules | `backend/crates/domain/src/issues.rs` | Keys, priority, `validate_new` (summary, type, parent, dates, custom fields) |
| Rules | `backend/crates/domain/src/rich_text.rs` | The rich text document, its limits and its HTML rendering |
| Tables | `backend/migrations/*_issues.sql` | `issue`, `project_issue_counter`, `issue_key_alias`, `external_ref`, `outbox_event` |
| SQL | `backend/crates/infra/src/issues.rs` | `create` (with its key), `find`, `id_of_key`, `of_account` |
| SQL | `backend/crates/infra/src/rich_text.rs` | Tiptap JSON read into the document, with an allow-list |
| SQL | `backend/crates/infra/src/outbox.rs` | `record`, `ensure_partitions` |
| Rules | `backend/crates/domain/src/audit.rs` | History: origins, actions, fields, `diff` |
| Tables | `backend/migrations/*_audit_log.sql` | `audit_log`, `app_member_name` |
| SQL | `backend/crates/infra/src/audit.rs` | `record`, `of_issue`, `names`, `ensure_partitions` |
| Job | `backend/crates/worker/src/lib.rs` | `keep_partitions` (outbox and history), every 12 hours |
| Rules | `backend/crates/domain/src/attachments.rs` | Attachments: statuses, size and quota, names, images, who removes |
| Tables | `backend/migrations/*_attachments.sql` | `attachment` |
| SQL, scan | `backend/crates/infra/src/attachments.rs` | Metadata, quota, deduplication, `scan`, `expire`, `delete_objects` |
| Storage | `backend/crates/infra/src/storage.rs`, `antivirus.rs` | S3 (presigned URLs, `rusty-s3` over hyper), ClamAV (`INSTREAM`) |
| HTTP | `backend/crates/api/src/issue_attachments.rs` | Announce, uploaded, list, download, thumbnail, remove |
| Rules | `backend/crates/domain/src/notify.rs` | Notifications: events of a change, one per recipient, preferences and defaults, digest time |
| Tables | `backend/migrations/*_notifications.sql` | `issue_watcher`, `notification`, `notification_settings`, cross-tenant read functions |
| SQL, dispatch | `backend/crates/infra/src/notifications.rs`, `watchers.rs` | `dispatch` (outbox → notifications and emails), reads, preferences, digest |
| HTTP | `backend/crates/api/src/notifications.rs` | `/me/notifications…`, `/me/notification-preferences`, watchers |
| Real time | `backend/crates/infra/src/events.rs`, `api/src/events.rs` | Event log per tenant (Valkey Stream), `GET /events` (SSE) |
| HTTP | `backend/crates/api/src/issues.rs` | Creation, reading, the creation form, "my tickets", assignable people |

## What a ticket references

- **Type and status** are the stable `item_id`s of the configuration (see [Project configurations](configurations.md)), never the rows of a version: a publication does not orphan tickets. A type or status the published version no longer has is the job of the migration wizard (#125); until then, ticket counts in the publish impact and the migration plan are still 0.
- **Custom field values** are in the `fields` JSONB column, keyed by the field's `item_id`, as the field takes them (`infra::fields::value_of`): text, number, boolean, list value ids, account ids. Only values given are stored. A GIN index (`jsonb_path_ops`) serves the search of L06.
- **Priority** is a fixed list of five levels (`highest` … `lowest`, `medium` by default), not part of configurations.
- **The parent** is a ticket of the same project; the type hierarchy of the configuration says which types a type may sit under, and a sub-task needs one.
- **People** (`reporter_id`, `assignee_id`) reference accounts with `ON DELETE SET NULL`: an erased account leaves its tickets.

## Keys

A ticket's key is its project key and a number (`PLAT-142`), unique in the tenant. `infra::issues::create` takes the next number from `project_issue_counter` with an `INSERT … ON CONFLICT DO UPDATE … RETURNING`: the counter row stays locked until the transaction ends, so two creations in one project never share a number. A rolled-back creation leaves a gap, never a duplicate.

When a ticket changes key (a move to another project, L05-US02), its former key goes to `issue_key_alias`: `id_of_key` finds a ticket by its key or a former one, and `GET /issues/{idOrKey}` answers for both.

`external_ref` holds the identifiers of the ticket in another tool, and what the last import brought of it: the version and a hash of its values at the source, the version of the ticket here at that time, and the comments, time entries, files and links already brought. An import run again compares them to tell what changed on which side (`domain::import::settle`).

## Validation at creation

`POST /api/v1/projects/{key}/issues` checks, and reports every problem at once as field errors (400 `validation_failed`):

1. The project is visible (404 otherwise), the member has `create_ticket` on it (tenant admins always), it is not archived (409 `node.archived`).
2. The type exists in the published configuration; a sub-task has a parent; the parent is in the same project and its type is allowed (`parentId`: `required`, `not_found`, `not_allowed`, `other_project`).
3. Custom fields follow the rules of the type at creation (`domain::fields::mode`, step `Creation`): `fields.{id}`: `not_found`, `not_applicable`, `required`, or the value code of the field (`wrong_type`, `too_long`, `unknown_value`…; `unknown_member`, `unknown_group`, `unknown_issue` for users, groups and tickets that do not exist).
4. The description is a valid document (`description`: `invalid`, `too_long`, `too_deep`); the assignee is an active member (`assigneeId`: `unknown_member`); the due date is not before the start date.

The ticket gets the initial status of its type's workflow. The creation is idempotent with an `Idempotency-Key` header.

`GET /projects/{key}/issue-form?typeId=` returns what the creation dialog shows: the types, and the fields of the type's creation screen resolved with its rules (`domain::screens::resolve`), hidden ones left out, required ones marked.

`GET /projects/{key}/options` (`api::project_options`, L16-US02) tells whoever sees the project what its tickets can be, from its published configuration: types, workflows (statuses, transitions and whether the member may run them) and fields with their rules and active values. The configuration endpoints (`/project-configs/…`) are for administrators, and the creation form for those who may create.

## Editing (L05-US02)

`PATCH /api/v1/issues/{idOrKey}` (`api::issue_changes`) takes only what changes; `null` clears a nullable value (`present` tells an absent field from `null`). It requires `If-Match` (428 without it): the ticket row is locked (`infra::issues::lock`, `FOR UPDATE`) and its version compared with the one read (412 when stale), so two edits never overwrite each other silently.

- The rules are those of the type **at the ticket's status** (`domain::issues::validate_changes`, step `Status`): a hidden field takes no value, a required one is not cleared, a deactivated list value is accepted only if the ticket already holds it. Only the fields given are checked: a rule added later does not block other edits.
- Type, status and parent are not edited here: status changes are transitions (L05-US09, #515), sub-tasks are L05-US03.
- `issue.updated` goes to the outbox with each changed field, `{field, old, new}` (`summary`, `priority`, `assigneeId`, `fields.{id}`…): the history (L05-US06) records the same changes in `audit_log`. Nothing changed: nothing written, same version.
- `GET …/edit-form` returns the fields of the type's **view** screen at the ticket's status (`screen_fields`), with the deactivated values the ticket holds still offered.
- Field values carry `references` (id and name of the members, groups or tickets they name), so the client can show and edit them without another lookup.

## Moving (L05-US02)

`POST /api/v1/issues/{idOrKey}/move` (with `If-Match`) moves a ticket to another project; `POST …/move-plan` (same body, changes nothing) tells the dialog what it takes.

- `edit` on the ticket's project and `create_ticket` on the target; both active.
- A sub-task does not move alone (409 `issue.subtask_moves_with_parent`): its parent moves, **with its sub-tasks**. The ticket moved leaves the one it sat under (an epic stays in its project).
- Each ticket gets the next key of the target project (`infra::issues::move_to`, same counter as creation); its former key goes to `issue_key_alias`, so every former key keeps resolving.
- Types and statuses are stable identities: those the target configuration has keep their identity (same configuration: nothing to map). Others are mapped (`typeMappings`, `statusMappings`), checked by `domain::issues::plan_move`: the ticket lands on a type that is no sub-task, its sub-tasks on sub-task types allowed under it, each status in the workflow of its new type. The plan suggests a mapping (same key, else same category) and reports what the move would refuse.
- Values of fields the target lacks, that do not apply to the new type, or no longer fit, are dropped (`kept_values`); the plan lists them, and `issue.moved` (one per ticket) carries `droppedFieldIds` with the former and new keys and projects.

## Links, sub-tasks and parents (L05-US03)

`issue_link` stores a link from a source ticket to a target, across projects of the tenant (`api::issue_links`, `infra::links`, `domain::links`).

- **Four kinds, each read two ways**: blocks / blocked by, depends on / required by, duplicates / duplicated by, relates to (the same both ways). The API speaks in relations as read from the ticket at hand (`relation: "blocked_by"`); `Link::new` turns one into the stored source, target and type. "Blocks" and "depends on" are also the Gantt's finish-to-start dependencies (below).
- **Each link once**: never a ticket to itself (`issue_link_not_self`), each kind once per direction (`issue_link_unique`), "relates to" once per pair whatever its direction (`issue_link_relates_once` on `LEAST`/`GREATEST`). `domain::links::validate_link` checks the same before writing, for a clear error (`issue` `self`, 409 `issue_link.exists`).
- **Rights and sight**: adding or removing a link takes `edit` on **both** tickets' projects. A link shows only to those who see both tickets: `link_views` leaves out the others, and a target out of sight is `not_found`.
- `GET /issues/{idOrKey}?expand=parent,children,links` returns the parent, the sub-tasks (`children`) and the links, the other ticket each time with its project, type and status (`RelatedView`, read in its own project's configuration).
- **Dependencies (L12-US04)**: a "blocks" link runs from its source (predecessor) to its target (successor), a "depends on" link the other way (`domain::gantt::finish_to_start`). They carry `lag_days` (−365 to 365, 0 for other kinds: `issue_link_lag_range`, `issue_link_lag_dependency`), set on creation and changed with `PATCH /issues/{idOrKey}/links/{linkId}` (`issue.link_changed`). A new dependency closing a cycle is refused (409 `issue_link.cycle`): `infra::links::lock_dependencies` serializes the checks of a tenant (advisory transaction lock), `dependencies_from` follows the dependencies forward from the successor (recursive CTE, terminating on cycles already stored), and `domain::dependencies::closes_cycle` decides. The lag counts working days of the organization's calendar (`infra::day_capacity::load` with no resource, then `default_calendar`): `domain::dependencies::earliest_start` is the first working day after the predecessor's last date moved by the lag, and `violated` compares the successor's first date with it. `POST /gantt` returns both per dependency; nothing is rescheduled for them.
- **Parents**: `PUT /issues/{idOrKey}/parent` (with `If-Match`) changes the parent within the project: a type the ticket's type may sit under, never the ticket itself or one below it (`infra::issues::is_below` walks up the parents), and a sub-task always keeps one. It writes `issue.updated` with `{field: "parentId", old, new}`.
- **Finding a ticket**: `GET /issues?search=&projectKey=` returns at most ten tickets of projects the member sees: its key or a former key first, then summaries holding the text, most recently updated first. It is a stopgap until the query language of L06.

## Status changes (L05-US09)

A ticket changes status only through a transition of its type's workflow (`api::issue_transitions`); `PATCH` never changes it.

- `GET /issues/{idOrKey}/transitions` lists the transitions that leave the ticket's status (or any status, `fromId` null) and whose condition is met: by the member (roles on the project with `GrantSource::roles_of`, inheritance included, and groups) and by the ticket as stored (people, fields, sub-tasks, links). Tenant admins meet what is asked of whoever takes it, not what is asked of the ticket. Each comes with the fields it takes, resolved at the **target** status: those of its transition screen, its validators (marked required), then those required at the target status. With none, the client runs it at once; otherwise it shows them first, so that a missing value is named next to its field.
- `POST /issues/{idOrKey}/transitions` (`edit` and `If-Match`) runs one, in this order:
  1. The values given: only fields the transition takes (`not_applicable` otherwise), checked with the rules of the target status (`validate_changes`).
  2. `domain::transitions::evaluate`: the condition (403 `permission.denied` when only roles or groups are missing, else 409 `transition.condition_not_met`; both list what is not met in `conditions`), the validators (`fields.{id}` `required`), then the post-functions in order.
  3. `domain::issues::missing_required`: the fields required at the target status must hold a value once the screen and post-functions have applied.
  4. The status, assignee and values are written (`infra::issues::transition`), and `issue.transitioned` goes to the outbox with `fromStatusId`, `toStatusId`, the changes (`{field, old, new}`) and the comments of "add a comment" post-functions.
- "Add a comment" post-functions write internal comments (`source = 'transition'`) in the same transaction, the member who ran the transition as their author (`issue_comments::write`).
- The board card transition (L06, #185) uses this endpoint.

## Comments (L05-US04)

`comment` (`api::issue_comments`, `infra::comments`, `domain::comments`) holds the comments of a ticket: the document (Tiptap JSON), its HTML rendered when written, the accounts it mentions, internal or public.

- **Rights**: writing takes `comment` on the project (tenant admins always). The author edits and deletes their own while they still hold `comment`; those who administer the project (`administer_node`, tenant admins) delete anyone's, for moderation, never edit them. Each comment tells the reader `canEdit` and `canDelete`.
- **Deleted**: a placeholder stays (author, date), its content goes; the database keeps that consistent (`comment_content_or_deleted`).
- **Visibility**: internal by default. Members see both; the portal (L13) must only ever read public ones (`infra::comments::of_issue(…, public_only: true)`).
- **Mentions and references**: `mention` nodes name accounts, which must be active members (`content` `unknown_member`). Ticket keys typed in text (`PLAT-120`, whole words, not in code nor in a link) or picked (`issueRef` node) become links to `/issues/{key}` (`domain::rich_text::key_spans`).
- **Events**: `comment.created` (mentions, ticket references, text), `comment.updated` (text before and after, `addedMentions`: only those newly mentioned are to be notified), `comment.deleted` (the text it had). Notifications (L05-US07) read them; the history (L05-US06) records each with its content.

## Time logged (L10-US01)

`time_entry` (`api::time_entries`, `infra::time_entries`, `domain::time_tracking`) holds the time members spent on tickets: a local work date, minutes, a comment, a billable flag, the origin, the account that logged it and its resource when it has one (for the planned vs. actual comparison to come).

- **Rights**: logging takes `log_time` on the project (tenant admins always), for oneself only. The author changes and deletes their entries while they still hold `log_time`; those who administer the project change and delete anyone's. Each entry tells the reader `canChange`; a ticket's page tells `canLog` (false on an archived project).
- **Rules**: a duration is sent as typed (`duration`: `1h30`, `1.5`, `1,5`, `90m`, `1:30`, parsed by `domain::time_tracking::parse_duration`, mirrored by `parseDuration` in `ui`) or in `minutes`, not both. An entry lasts 1 to 1,440 minutes; the work date is at most the person's today (their time zone, else the tenant's); a person's entries on one date add up to 24 h at most (`day_limit`), checked under a transaction-level advisory lock on the person and the date. A change checks the entry's author's day, the entry itself left out.
- **History and events**: logging records `time_logged` (the minutes) in the ticket's history; changes and deletions are not shown there but write `time.entry_updated` (with the values before) and `time.entry_deleted` to the outbox, like `time.entry_created`, and an audit log line with the origin.
- **Lists**: per ticket, newest work date first, with `totalMinutes` and `billableMinutes`; per member over a period (`GET /me/time-entries`, a year at most), oldest first, on the tickets they still see, with the totals of the whole period per local day (`days`), per ISO week (`weeks`, by their Monday; a week only partly in the period counts its days in it, `domain::time_tracking::Totals`) and in all. Both page on `(work_date, id)`.
- **My time (L10-US03)**: the `/time` screen (`time/my-time-page`) reads a Monday-to-Sunday week (`?week=` holds its Monday, never after the current week in the member's time zone) and groups the entries by day (`time/my-time.ts`); it changes and deletes entries with the ticket page's dialog, reading the ticket's time spent and remaining work first.
- **Erasure**: the `time_entries` step empties the member's comments when `purgeComments` is asked; the entries stay, under the pseudonym.
- **Remaining work (L10-US02)**: the system field `remaining` (hours, two decimals), not a table of its own: set through `infra::tickets::edit::apply` (`api::remaining_work::set`), so its rules, its history (replayed by the hours burndown) and `issue.updated` follow. Holders of `log_time` or `edit` re-estimate it (`PUT /issues/{idOrKey}/remaining`, or `remaining` / `remainingMinutes` with a time entry, in the same transaction). Logging without it lowers it by the time logged, never below zero (`domain::time_tracking::suggest_remaining`), when the ticket holds some; a rule of the field refusing the value leaves it unchanged.

## Recurring series (L11-US01)

`recurring_series` (`api::recurring_series`, `infra::recurring_series`, `domain::recurrence`) is the template of a project's occurrences, each a real ticket: summary, type (`item_id`, neither a sub-task nor an epic), priority, the duration of an occurrence, its resources in order (`series_assignment`), and its recurrence.

- **Rule**: the form (frequency, interval, weekly days, monthly day or nth weekday, start, end on a date or after N) is a `domain::recurrence::Rule`, stored as the RRULE it writes (`Rule::to_rrule`, the subset `Rule::parse` reads back) with `starts_on` as its `DTSTART`. `Rule::dates` gives the rule's local dates; `schedule` removes the exceptions (`exception_dates`, rule dates), applies the non-working day policy (next, previous, skip, a month at most) and merges two occurrences moved onto one day. `COUNT` counts the rule's dates, as in RFC 5545.
- **Working days**: those of the first resource's calendar (`ResourceCalendar::day(..).scheduled > 0`: holidays, closures, part time; absences do not count), the tenant calendar and default week without resources.
- **Time zone**: the series' own (the member's, else the tenant's, by default), checked against `pg_timezone_names`. Dates are local, so daylight saving changes never shift them.
- **Rights**: `create_ticket` and `assign_resources` on the project (tenant admins always) create; whoever sees the project reads; any member previews.
- **Occurrences (L11-US02)**: `issue.series_id` and `issue.occurrence_date` (the rule's date, not the moved one), one ticket per series and date; a ticket detached from its series keeps its date. `infra::occurrences::materialize` creates the missing ones from today to `tenant.occurrence_window_days` ahead (in the series' time zone), the series row locked `FOR UPDATE` so that concurrent runs create each once: summary, type, priority, fields, start = due = the day, reporter = the series' creator, assignee = the first resource's member; one `hours_per_day` assignment of the whole duration per resource placeable that day, provisional when `infra::overload` finds the day overloaded; history and outbox as the system. The job `series.materialize` runs it: queued when a series is created or the window changes (`app_update_workload_settings`), and for every tenant with series by the worker's twice-daily round (`app_queue_series_materialization`).
- **Future load (L11-US03)**: `domain::recurring_load` (horizon: the series' end, 12 months from today or its start when endless, ten years at most; the occurrences not yet tickets; their load per resource as their assignments will put it; the conflicts with a resource's capacity). `infra::series_load` keeps it in `resource_day_load` as rows with `series_id` and no assignment (a CHECK keeps a row one or the other; unique per assignment and day, or per series, resource and day), which every reader of the table counts; those joining the ticket take the project from the series. `refresh` replaces a series' rows under its row lock: on creation (in the request, after the capacity check), on every materialization run (cleared first so that the tickets created never meet their own occurrence's load), and from `day_load::run` for the series of the resources a capacity, calendar or absence change touches. The preview and the creation check the capacity with `series_load::conflicts` under the resources' locks, refused in blocking mode unless `force` (`force_overload`).
- **Edits (L11-US04)**: `domain::series_edit` plans a change or a deletion by scope: `plan` (open, attached, not past tickets from a rule date on: updated when the new schedule still holds their rule date, else removed, or detached when worked on), `split_end` (the old series ends the day before), `split_rule` (the new series starts on the form's first date from the split, a count reduced by the dates before). `infra::series_edits` reads the tickets with their state (`tickets_of`: worked = comment, time entry, attachment, link, sub-task, sprint, or a status other than the first), updates one (`update`: type remapped when the workflow differs, then `tickets::edit::apply`, assignments rewritten through `occurrences::assign`), detaches one (`detach`: `issue.series_detached`, history `series_detached`) or removes one (`remove`, `issue.deleted`). A detached ticket keeps `series_id` and `occurrence_date`, so materialization never creates it again and the future load never counts it. The API clears the tickets' assignments and the series' load before re-checking the capacity (`check_capacity` with the series left out and the kept tickets' dates), then applies the plan; `PATCH` and `DELETE /recurring-series/{id}` take `scope` and `occurrenceDate`. A ticket edit of a series-owned field (`issue_changes::update`) and any assignment write on it detach it.
- **Missed occurrences (L11-US05)**: `domain::missed` (late from the day after its day, in the series' time zone; `to_close`: a late occurrence followed by one whose day has come). `infra::missed::run`, after each materialization round of all series: marks open past occurrences late (`issue.late_since`, outbox `occurrence.late`, notified through the `occurrence_late` rule), closes those of `missed = 'close'` series (first done status of the workflow, `issue.not_done`, history `closed_not_done`, `issue.transitioned`), and unmarks done ones. "Late" is always `late_since` set and a status not done: the API views and the query language's `late` (`LATE_SQL` in `infra::search`) check both, so closing a ticket clears it at once.

## History (L05-US06)

`audit_log` (`infra::audit`, `api::issue_history`) records who changed what on a ticket, when and from where, **in the transaction of the write**: a refused or failed write records nothing.

- **Entries**: `updated`, one per changed field, with its old and new values (`field`: `status`, `summary`, `dueDate`, `fields.{id}`…); `created`; `moved` (old and new keys); `link_added` / `link_removed` (on both tickets, each with its own reading: `blocks` on one, `blocked_by` on the other); `comment_created` / `comment_updated` / `comment_deleted` (the comment's id and content); `time_logged` (the entry's id, work date and minutes). Entries of one write share `change_id`.
- **Diff**: a write takes a snapshot of the ticket before and after (`issue_history::snapshot`) and records what `domain::audit::diff` finds; a field absent or null is the same. Types and statuses are stored with their labels of the time, since the configuration may change or the ticket move; other values as the ticket holds them, resolved when read (names, keys, list labels of the current configuration).
- **Origin**: `TenantTx::author()` gives the actor and the origin: `interface` for a session today; API tokens (L15) and the MCP server (L16) will set `api` and `mcp`; jobs record `system` with no actor.
- **Every write path calls it**: creation, edit, move (each ticket moved, sub-tasks included), transition, parent, links, comments. A new write path must call `issue_history::record` too.
- **Reading**: `GET /api/v1/issues/{idOrKey}/activity`, newest first, keyset pagination on `(created_at, id)` (ids of one change are generated in reverse so that its fields read in order). Links to tickets the reader does not see are left out; the content of a deleted comment shows to moderators only.
- **Names and erasure**: names come from `app_member_name(account)`: "Deleted user #N" once erased in the tenant, null for an account no longer a member. Tickets (reporter, assignee) and comments use it too. The erasure job's `comments` and `history` steps empty the member's comments and strip their content from the history when `purgeComments` is asked; their other entries stay, under the pseudonym.
- **Partitions**: by month on `created_at`, like the outbox (`app_ensure_audit_partitions`, a default partition), with the index `(tenant_id, entity_id, created_at)`.

## Attachments (L05-US05)

Files never go through the API: the browser uploads and downloads them directly with presigned URLs (`infra::storage`). They are relative, path style (`/mlbpp-attachments/<tenant id>/uploads/<attachment id>?X-Amz-…`), and signed for the Host through which the browser reached the API, so the browser resolves them on its own origin, whatever address it uses (not `PUBLIC_URL`, which a browser behind another address would miss). The reverse proxy routes `/<bucket>/` to the storage, keeping the Host header the signature covers (Traefik in `deploy/compose.yaml`, the Angular dev server's proxy in development). Every object sits under its tenant's id: purging a tenant removes its prefix.

1. `POST …/attachments` (`edit`): the name keeps its last path component (`domain::attachments::clean_name`); the size is checked against `ATTACHMENT_MAX_BYTES` and the tenant's quota (`check_upload`; the quota counts each object once, pending uploads included). The row is `pending`; the answer holds the upload URL, whose signature covers the size (the storage refuses another). An `attachment.expire` job forgets it after an hour if the upload never comes.
2. `POST …/{id}/uploaded` (its uploader): the storage must hold the file whole (`size_of`); the row turns `scanning`, `attachment.scan` is queued, the history and the outbox record it.
3. The scan job (`infra::attachments::scan`, worker) streams the upload to ClamAV while hashing it (SHA-256) and counting its bytes. Another size: `rejected`. A signature: `infected`. Clean: if the tenant already stores that content, the attachment points to that object (and thumbnail) and its own upload is removed; otherwise an image (told by its bytes: PNG, JPEG, GIF, WebP; SVG never) gets a 320 px PNG thumbnail (`image` crate, bounded size and dimensions). Objects are removed by `storage.delete` jobs queued in the same transaction, and only once no attachment holding content refers to them.
4. `GET …/{id}/content` redirects (303) to the file once `clean`, served as bytes (an image as itself) and always as a download (`Content-Disposition: attachment`); `…/thumbnail` likewise, inline.

Integration tests use the SeaweedFS and ClamAV of `deploy/compose.dev.yaml` (`testkit::storage`, `testkit::clamav_addr`); the development ClamAV knows the EICAR test signature only (`deploy/dev/clamav.Dockerfile`), so it starts in seconds; `testkit::eicar()` builds the test file. A test reaching a presigned URL sends it to the storage with the Host it was signed for, as the proxy does.

## Notifications (L05-US07)

Every outbox event queues an `outbox.dispatch` job in its own transaction (`infra::outbox::record`). The worker's `infra::notifications::dispatch`, in the tenant's transaction:

1. turns the event into a change, **as of the event** (`change_of`: the assignee the event set, not the ticket's current one; the worker may run after later changes), then into its events (`domain::notify::events_of`: mentioned, assigned, status changed, commented, created);
2. resolves each event's recipients with the rule of the project's **published** configuration (`domain::notifications::resolve`: reporter, assignee, watchers, people mentioned, role holders on the project or above, groups, chosen members), never the author; at creation, only the reporter and assignee watch;
3. keeps one notification per recipient, the event that concerns them most (`one_per_recipient`: a mention before a comment), drops those who do not see the project (tenant admin, or a role with `view`), and applies each one's preferences (`Preferences`: in the application, by email, daily digest);
4. writes the notifications, queues the emails (`email.send`, in the recipient's language, with a link to the ticket when the worker knows `PUBLIC_URL`), and marks the event processed. Running it again does nothing.

- **Watchers** (`issue_watcher`): the reporter and the assignee at creation, a new assignee, and whoever comments start watching; anyone who sees the ticket watches or stops (`PUT`/`DELETE …/watch`).
- **Preferences** belong to the account, for every organization (`notification_settings`, row-level security on `app.account_id`). Absent choices take the defaults of `domain::notify` (mockup 16).
- **Reading across organizations**: `app_my_notifications`, `app_my_unread_notifications`, `app_mark_my_notifications_read` are `SECURITY DEFINER` and answer for the signed-in account only, in the tenants where it is an active member; the `notification_platform` policy lets them (owned by `mlbpp_owner`) read past the tenant policy. Nothing else reads notifications across tenants.
- **Daily digest**: the worker checks every 5 minutes (`worker::send_digests`); a member who asked for it gets, each working day from 8:00 in their time zone (else their first organization's), one email gathering the notifications waiting for email, of all their organizations. Emails then no longer go one by one.
- **GDPR**: an erased member's notifications and watches are removed in the tenant (erasure step `notifications`).

## Real time (L05-US08)

A change reaches the browsers that follow it within seconds, whatever API instance they are connected to:

1. The outbox dispatch (`infra::notifications::dispatch`) builds **signals**: which tickets changed, with their project (both ends of a link added, its lag changed or removed; a ticket deleted is named from its event, being gone), and which members have new notifications in the application. It queues them as an `events.publish` job in its own transaction, so they go once it committed.
2. The worker appends them to the tenant's **event log**, a Valkey Stream `<prefix>events:<tenant>` capped at `infra::events::MAX_LEN` entries (`XADD MAXLEN ~`). A stream rather than pub/sub: a browser that comes back resumes exactly where it was.
3. Each API instance runs **one reader per tenant** its browsers follow (`api::events::Realtime`: a blocking `XREAD` on a connection of its own, handing entries to a broadcast channel), stopped when the last browser of that tenant leaves.
4. `GET /api/v1/events` (Server-Sent Events, session cookie) gives each browser the signals it may see: tickets of projects it sees (permissions rechecked every minute), its own notifications. It starts with `ready` (its id is where the stream starts); with `Last-Event-ID`, it replays what was missed, or sends `resync` when the log no longer holds it. A comment every 15 s keeps proxies from closing it; it ends after 10 minutes, and the browser reconnects at once (its session checked again). Every member also gets the `workload` signals, which carry days only (see [aggregates](aggregates.md)).

Signals carry **no data**, only the ticket, its project and who changed it: the browser reads again through the API, with its rights and language. In the application, `Realtime` (`ui`) wraps `EventSource` (the browser reconnects by itself, `Last-Event-ID` included; when it gives up, the service opens the stream again after a growing delay and asks for a resync). The ticket page reads itself and its parts again on a signal for it; while a form is open (a dialog), it shows a warning instead and keeps the input. The bell reads its count again on `notifications`. The Gantt (L12-US06) reads its query again in place on a signal about one of its tickets or projects (`concernsGantt`), once a burst has ended and after any gesture in progress (a drag, a preview, a dependency drawn, a dialog, a date typed): its saves carry the version read, so a racing change is refused (412) rather than overwritten. Specs fake the stream with the `EVENT_SOURCE` token; mocked end-to-end tests get a quiet stream from `e2e/fixtures.ts`.

## Rich text

The description is a Tiptap document. The server never stores HTML it received:

1. `infra::rich_text::parse` reads the JSON into `domain::rich_text::Doc`, refusing any node or mark outside the allow-list (paragraphs, headings 1 to 4, lists, quotes, code blocks, rules; bold, italic, strike, code, links). Links are limited to `http`, `https` and `mailto`.
2. `Doc::validate` limits the text to 100,000 characters and the nesting to 10 levels.
3. The document is stored as it is written back (`to_json`), so what is stored is exactly what is rendered.
4. `Doc::to_html` renders escaped HTML, links with `rel="noopener noreferrer nofollow"`; the API returns it as `descriptionHtml`.

Comments (L05-US04) reuse the same pipeline, with two more inline nodes: `mention` (`attrs.id`: an account) rendered as `<span class="mention">@Name</span>`, and `issueRef` (`attrs.id`: a ticket key) rendered as a link. Ticket keys typed as text are linked too.

## The event outbox

Every change writes its event with `infra::outbox::record` **in its own transaction** (`issue.created` today). Real time, notifications and webhooks will read this one stream (L05-US07, US08), so it never misses nor invents a change.

`outbox_event` is partitioned by month on `created_at`:

- `app_ensure_outbox_partitions(months_ahead)` creates the missing partitions of the current month and of the next ones, each secured like a business table (`app_secure_partition`: row-level security forced, `tenant_isolation` policy). It is `SECURITY DEFINER` so the application role can run it.
- The migration creates three months ahead; the worker checks again at start and every 12 hours (`keep_partitions`). A default partition takes the events if a month is ever missing.
- Old partitions will be dropped once their events are processed.

## Adding a ticket endpoint

Follow [Adding an endpoint](new-endpoint.md), and:

- Load the ticket with its project through `visible_issue`: a ticket of a project the member does not see answers 404, like one of another tenant.
- Read the configuration through `Content::of(project)` (published version only).
- Write the change's event to the outbox and its history entries (`issue_history::record`) in the same transaction; queue storage removals (`delete_objects_later`) there too, never delete files before the transaction commits.

## In the application

| What | Where |
| --- | --- |
| Rich text editor (form control, Tiptap) | `web/projects/ui/src/lib/components/rich-text-editor.ts`, imported from `ui/rich-text` |
| Rich text shown (`descriptionHtml`) | `ui-rich-text` in `ui` |
| Priority label | `ui-priority` in `ui` |
| Creation dialog, opened by `createIssueFlow` | `web/projects/app/src/app/issues/issue-dialog.ts`, `issue-flow.ts` |
| A custom field by kind, people and groups | `field-input.ts`, `people-picker.ts`, values in `issue-fields.ts` |
| Ticket page, "My tickets" | `issue-page.ts` (`/issues/:key`), `my-tickets-page.ts` (`/tickets`) |
| Activity and Comments tabs of the ticket page | `issue-activity.ts`, sentences in `activity-sentence.ts`; `issue-comments.ts` |
| Attachments of the ticket page; sending a file | `issue-attachments.ts`; `AttachmentUploader` in `ui` |

- **Keep Tiptap out of the initial bundle.** The editor is not exported from `ui` but from its own entry point, `ui/rich-text`: a barrel export would pull Tiptap and ProseMirror (about 430 kB) into every page. The creation dialog is loaded on first use by `createIssueFlow`; a new screen that edits rich text (comments, L05-US04) imports `ui/rich-text` from a lazily loaded component too.
- The editor only offers what the server accepts (no underline, headings 1 to 4, links to `http`, `https` and `mailto`), so a document is never refused for its form.
- The dialog reads the form for the type chosen (`GET …/issue-form?typeId=`) and keeps a value when the next type has the same field. Errors of the API go to their control (`fields.{id}` included) through `placeApiErrors`.
- The Activity tab builds each sentence in the browser (`sentenceOf`) from the entry's action, field and values, in the current language and time zone: the API returns labels and names, never sentences. Planning dates go through `formatLocalDate`, instants through `formatInstant`. The tab reads the history again whenever the ticket is read again, or a comment changes (`IssueComments.changed`).
- `AttachmentUploader` announces the file, `PUT`s it to the presigned URL, then completes the upload. It sends through its own `HttpClient` on an XMLHttpRequest backend (`UPLOAD_BACKEND`): the application's `fetch` backend cannot report upload progress, and the storage must not receive the session's CSRF header. Tests provide the testing backend for `UPLOAD_BACKEND`. The attachments card reads the list again every few seconds while a file is being scanned (real-time signals do not cover scans); downloads are plain links to `…/content`, which redirects to the storage.
