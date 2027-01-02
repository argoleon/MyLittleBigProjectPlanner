# Project configurations

A project configuration gathers what a project works with: issue types, fields, workflows, screens and notifications (specification §5). Several projects share one; each project has exactly one. This page explains how its content is stored, for the stories that add that content (L04-US02 onwards).

## Versions

What a configuration holds lives in **versions** (`project_config_version`), never in the configuration row itself:

| State | How many | Who uses it |
| --- | --- | --- |
| `published` | exactly one | the projects and their tickets |
| `draft` | at most one | the configuration admins, who edit it together |
| `retired` | any | nobody: former published versions, kept for history |

- `infra::configs::open_draft` copies the published version into a new draft (`copy_content`).
- `infra::configs::publish` retires the published version and publishes the draft, in the caller's transaction: a failure leaves the published version as it was.
- `infra::configs::discard_draft` deletes the draft; the published version stays.
- The name of a configuration is not content: renaming applies at once.

## Adding a kind of content

Issue types (`issue_type`, L04-US02: `infra::issue_types`, `api::issue_types`) are the first kind of content and the model to follow. A content table (`field_def`, `workflow`…) follows these rules:

1. **It belongs to a version**: a `version_id` referencing `project_config_version (tenant_id, id)` with `ON DELETE CASCADE`, plus `tenant_id` and row-level security like every business table.
2. **Its items keep a stable identifier across versions** (`item_id`), distinct from the row's own `id`: the copy in a new draft gets new rows with the same `item_id`. Tickets reference the stable identifier, so that a publication does not orphan them, and the migration wizard (L04-US08) maps removed items to others.
3. **`copy_content` copies its rows** from one version to the next, keeping `item_id`.
4. **Every edit goes to the draft**: the endpoint opens it if needed (`open_draft`), changes the draft's rows only, then calls `record_change(draft, Item { kind, id })`. The draft chip counts each changed item once, however many edits it had.
5. **Removals tell the publish impact**: `domain::configuration::publish_impact` takes the items the draft removes with the tickets that still use them (`Removal`). Only a removed type or workflow that tickets use calls for the migration wizard (L04-US08); until tickets exist (L05) the count is 0, so nothing blocks a publication.
6. **Defaults**: a new configuration (`infra::configs::insert`) and the tenant's default configuration (`app_seed_default_config`) get the default content of the story, through a SQL function such as `app_seed_default_issue_types(version)`, kept in step with a list in the domain (`domain::issue_types::DEFAULT_TYPES`) by an integration test. A duplicate copies its source instead.

## Workflows

Workflows (L04-US04: `infra::workflows`, `api::workflows`) hold statuses and transitions, all with stable identities; each issue type follows one (`issue_type.workflow_id`). Rules worth knowing:

- **Copies go workflows first, then types**: the types refer to the workflows of their version (`copy_content`), and the seed creates the standard workflow before the default types.
- **A draft may be incomplete**: a new status before its transitions, no initial status for a moment. `domain::workflows::problems` lists what is missing (no status, no initial status, a status nothing leads to, a repeated transition); `GET …/workflows` returns it with each workflow, the publish impact lists it as `workflowProblems`, and publishing answers 409 `workflow.invalid` with each problem as a field error (`workflows.standard.statuses.in_review`).
- **A removed status counts like a removed type**: the publish impact lists it with its tickets, and only statuses in use call for the migration wizard.
- **The diagram** (P02-US01): each status keeps its place in `workflow_status.layout_x` / `layout_y`, null for a computed one (`workflow-layout.ts` in the application). `PUT …/workflows/{workflowId}/layout` replaces every place at once, against the version of the workflow, and counts as one change of it. Copies, duplicates and publications carry the places. The application undoes a change by writing back what it touched (`workflow-undo.ts`), and gives up if someone changed the same thing; a removal is never undone, since a status created again would be another one for its tickets.
- A transition may show a transition screen (`rules.screenId`, stored in `workflow_transition.screen_id`), see Screens below.

## Screens

Screens (L04-US06: `domain::screens`, `infra::screens`, `api::screens`) list fields in their order:

- **A general creation screen and a general view screen** per version, seeded with every field (`app_seed_default_screens`, in step with `domain::screens::DEFAULT_SCREENS`), never removed. A type may get its own creation or view screen (`issue_type_id`), which takes over for it (`domain::screens::pick`) and goes with the type.
- **Transition screens** are named and attached to transitions. One a transition shows cannot be removed (409 `screen.in_use`, naming the transitions); the foreign key from `workflow_transition.screen_id` is checked at commit, because copying a version copies the transitions before the screens (last in `copy_content`).
- **Fields follow**: a new custom field is appended to the general creation and view screens (`infra::screens::append_field`), a removed one leaves every screen (`forget_field`).
- **Resolution** (`domain::screens::resolve`, `GET /project-configs/{id}/resolved-screen`): the field rules win. A field hidden for the type and the step is left out; one required there but missing is added at the end. The step is the creation for a creation screen, the ticket's status for a view screen, and the target status of the transition for a transition screen. Tickets (L05) and portal forms (L13) resolve the published version the same way.

## Transition rules

A transition carries its rules (L04-US05: `domain::transitions`, `infra::transition_rules`, `api::transition_rules`) in `workflow_transition.rules`, copied with the transition:

- **Conditions**: roles and groups of the tenant. None: whoever may edit the ticket; otherwise one of the roles on the project, or one of the groups, is enough. A role or group deleted since matches nobody, and the workflow list (`references`) no longer names it.
- **Conditions in groups** (P02-US02: `domain::conditions`): `conditions.group` holds a tree of groups (`all` or `any`) and tests: roles, groups, assignee, reporter, field value, status categories of the sub-tasks or linked tickets. 50 at most, on 5 levels. A group that only says what `roleIds` and `groupIds` can is stored and returned in that simple form, and `group` is then absent, so older clients see no change; giving both forms is refused (`not_applicable`). An empty first group asks nothing; an empty one inside it is refused. A field removed from the draft takes its tests along, and the groups they leave empty.
- **Unmet conditions** are told in words by `domain::condition_text`, in the language of the request (member `conditions` of the problem). The web editor has its own summary (`configuration/conditions.ts`), since it describes what is not saved yet.
- **Validators**: fields of the configuration that must hold a value.
- **Post-functions**, in their order: assign (to whoever takes the transition, the reporter, a member, or nobody), set or clear a field, add a comment. A value set must fit its field (`domain::fields::validate_value`).
- **`domain::transitions::evaluate`** is what tickets (L05) call: from the rules, a snapshot of the ticket and the actor, it returns why the transition is refused (the part of the condition not met; every required field missing) or the changes to apply in one transaction, in order.
- Changing a transition without `rules` keeps them. A field removed from the draft leaves them (`infra::workflows::forget_field`). Configuration admins pick roles, groups and members from `GET /project-configs/transition-roles` and `/transition-candidates`.

## Fields

Fields (L04-US03: `domain::fields`, `infra::fields`, `api::config_fields`) are the system fields (Points, Remaining work) and the custom ones, with whether each is hidden, visible or required per issue type and workflow step. Rules worth knowing:

- **Copies go workflows, types, then fields**: a field lists its types (`field_def.issue_type_ids`, or `all_types` for every type, the ones added later included), and its rules (`field_rule`) name a type and a status of that type's workflow, or the creation (`status_id` null).
- **Only Hidden and Required cells are stored**: a cell nobody set is Visible, statuses added later included. `domain::fields::mode` resolves a cell; a type the field does not apply to is Hidden everywhere. Tickets (L05) and portal forms (L13) read it, and check their values with `domain::fields::validate_value`.
- **The rules follow the types and statuses they name**: a status or a type removed takes its cells (foreign keys); a type removed also leaves the types of its fields (`infra::fields::forget_type`); a type moved to another workflow loses its cells on the statuses of the former one (`infra::fields::prune_rules`).
- **List values keep their identity**, in `field_def.options` with an `active` flag. A value of the published version that a change leaves out is put back, deactivated (`domain::fields::keep_published`): tickets may hold it, and `Options::value` still resolves it. A value added in the draft and never published goes for good. The API marks each value `published` so the interface knows which.
- **The key and the type of a field are set once.** A system field keeps its label and options too (409 `config_field.system`), and cannot be removed; its types and rules change like any field's.

### Calculated fields

A field with a `formula` in its options is calculated (P02-US04: `domain::formula`, `infra::calculated`, `api::formulas`):

- **The language** is parsed and typed in the domain: `Formula::read` gives the expression or the reason, position and length of the problem; `Plan::of` orders the fields of a version so that each comes after those it reads, and finds the cycles. Positions count characters, not bytes nor UTF-16 units.
- **Computed on write**: every function that writes a ticket ends with `infra::calculated::refresh`, in the same transaction. A new way to write a ticket must call it too. It changes only `fields`: no version, no event, no history, and `touch_updated_at` leaves `updated_at` as it was.
- **Computed again** by the job `fields.recalculate`, in batches of 500, queued by a publication and by a project that changes configuration.
- **Never entered**: `ConfigField::is_calculated` keeps it out of the creation form, the transition screens, the bulk edit, the portal forms, the import targets, and what rules and automations set or watch. A value sent is refused with `calculated`.
- **Trying a formula** (`POST /project-configs/{id}/formula-preview`) reads the draft with the field as it is being edited, and writes nothing.
- **Removing a field a formula reads** answers 409 `config_field.used_in_formula`, each reader in `errors`.

### Values from an external source

A list field with a `sourceId` in its options takes its values from a source of the organization (P02-US05: `domain::external_sources`, `infra::external_sources`, `worker::external_sources`, `api::external_sources`):

- **Out of the versions**: the configuration holds `sourceId` only, set when the field is added. `infra::fields::list` puts the values of `external_value` into `Options.values` when it reads the fields (`fill`), so what checks, shows and searches values needs to know nothing of sources. Never write them back into a configuration.
- **Identity**: a value is matched by its key in the source and keeps its id for good; tickets hold that id. Gone, it is `active = false` and nothing else: *obsolete*. Values are never deleted one by one.
- **Reading**: the worker claims one due source at a time (`app_claim_external_source`, a lease, across tenants), reads it without a transaction through the SSRF-safe client, then stores everything or nothing. A failure changes no value; `failing_since` makes the admins receive one email per streak. An empty list is a failure.
- **Secret**: `Authorization` is encrypted with the id of the source as associated data, returned as `hasAuthorization` only, and must be given again when the origin of the address changes. Configuration admins read sources without their address.
- **Long lists**: a form holds the first 50 values, those the ticket holds, and `searchable: true`; the others come from `GET /projects/{key}/fields/{fieldId}/values` or, on a portal, `GET /portal/{slug}/fields/{fieldId}/values`. In the front end, `ui-field-input` takes the search to use, and `app-source-values-field` picks values in a configuration.

## Notification rules

Notification rules (L04-US07: `domain::notifications`, `infra::notification_rules`, `api::notification_rules`) say whom each ticket event notifies:

- **One rule per event and version, always there**: created, assigned, status changed, commented, mentioned (`notification_rule`, unique per version and event). No recipient: the event notifies nobody. A new configuration gets Jira's defaults (`app_seed_default_notifications`, in step with `domain::notifications::DEFAULT_RULES`). The draft counts a change per event (`ItemKind::Notification`, `Event::index`).
- **Recipients**: people of the ticket (reporter, assignee, watchers, the people mentioned, the last for comments and mentions only), roles of the tenant, groups and members. The list names them in `references`, like the workflows.
- **`domain::notifications::resolve`** is what the L05 dispatcher calls: from the rule, the people of the ticket, the holders of each role on the ticket's project (granted there or above) and the members of each group, it returns the accounts to notify, never the author of the change. Each member's own preferences filter them further (L05).

## Automations

Automations (P02-US03: `domain::automation`, `infra::automations`, `infra::automation_runs`, `api::automations`) are rules of a version that act on its tickets:

- **Versioned, but for the switch**: `automation_rule` is copied like the rest of the content and keeps its item id from one version to the next. `automation_off` is by configuration and item, outside the versions, so switching off needs no publication.
- **From an event to a run**: the dispatcher of an outbox event (`infra::notifications::dispatch`) queues one `automation.run` job when a published rule of the configuration may start from it. The job reads the enabled rules, judges every condition on the ticket as the change left it, then runs those that hold, in order. What a rule does writes outbox events of its own, one step deeper (`outbox_event.automation_depth`, from the transaction setting `app.automation_depth`); past `MAX_DEPTH` (5) the run is logged `stopped`.
- **Once each**: `automation_run` is unique per rule, cause (`run_of`) and ticket, so a job run again does nothing twice. A failed rule is undone to its savepoint and logged; the others go on.
- **The identity**: one principal of kind `automation` per tenant, created at its first run. It has no account, session, token nor role. `app.automation_rule` gives the name of the rule to `audit_log.rule_name`.
- **Schedules**: the worker looks every minute for what is due (`app_scheduled_automations`), takes the day's slot (`automation_slot`) and queues `automation.schedule`. It catches up one day at most, never a time before the publication, and a day passed while switched off stays passed.
- **Checks**: `domain::automation::validate` checks a rule against its version. A later change of the draft can break one (a field removed): the list gives its `problems`, the publish impact `automationProblems`, and publishing answers 409 `automation.invalid`.
- **Trying a rule** runs the same code in a transaction that is never committed.
- **The log** is purged after 30 days by the worker. `AUTOMATION_RUNS_PER_HOUR` bounds the runs of a tenant; one `limited` row per rule and hour says it was reached.

## Migrating tickets

When a draft removes statuses or types that tickets use, publishing goes through the mapping wizard (L04-US08: `domain::migration`, `infra::config_migrations`, `api::migrations`):

- **The plan** (`GET /project-configs/{id}/migration-plan`) lists each removed status and type with its tickets (over the projects of the configuration, archived ones included: `infra::config_migrations::ticket_counts`), the targets it may map to (the statuses of its workflow if the draft keeps it, else all; the draft's types), the new ones marked, and a suggestion (`domain::migration::suggest_status` / `suggest_type`: same identifier, else same category or sub-task-ness). `ticketTotal` counts each ticket once, even when both its status and its type go (`domain::migration::tickets_to_move`). The publish impact counts the same way and sets `needsMigration`.
- **Publishing directly** (`POST /project-configs/{id}/publish`) is refused while tickets use a removed status or type: 409 `config.migration_required`.
- **Starting** (`POST /project-configs/{id}/migrations`, `If-Match` the plan's version) checks every removed item is mapped to one of its targets (400 `mapping_incomplete`, each item in `errors`), records a `config_migration` (one at a time per configuration, 409 `config.migration_running`) and queues the `config.migration` job. Its progress is read at `GET …/migrations/{migrationId}`.
- **The job** (`infra::config_migrations::run`, in the worker) moves one batch per run (`BATCH_SIZE`, 500), in the job's transaction: the tickets still in a mapped status or type, their rows locked (`domain::migration::moves`), each with its version bumped and one change in its history (the old and new status and type with their labels, origin `system`, no actor). It adds them to `tickets_migrated` and queues the next run; the run that finds no more than a batch left moves it, publishes the draft and marks the migration done. A run killed midway rolls back whole and the retried job resumes: no ticket moves twice. Tickets that come into a removed status meanwhile move too (`ticket_total` grows with them); once done, `ticket_total` is what actually moved. Running it again once over does nothing, and it fails without publishing if the draft changed meanwhile.
- **No notifications nor real-time signals** for the moved tickets: the migration writes no outbox event, only their history.

## Who does what

- Tenant admins and configuration admins (`domain::configuration::manages_configurations`) manage configurations; the others get 403.
- Whoever sees a project reads which configuration it uses (`GET /nodes/{id}/configuration`).
- In the lists of a configuration, a project the member does not see comes veiled: counted, without name or real id.
