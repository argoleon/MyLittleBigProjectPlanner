# Bulk actions

Several tickets modified, moved through their workflow or moved to another project at once (L06-US08), from the search screen or from a script (L15-US05). Specification §6 and §15.

## The request

`POST /api/v1/bulk-actions` takes a selection (`issueIds`, or a `query` of the search language) and an action (`modify`, `transition` or `move`; `POST /bulk-actions/options` and `/move-plan` prepare them). Only the tickets the caller sees are selected.

- **Up to 100 tickets** (`domain::bulk::SYNC_MAX`): changed within the request, each in its own transaction, and the report answered with `200`.
- **Beyond, up to 10,000** (`MAX`): `202`, one `bulk.item` job per ticket for the worker, and the requester notified (`bulk.done`) once every ticket is done.
- A member has at most 5 background actions running at once: beyond, `429 too_many_requests` with `Retry-After`.
- Both answers carry `Location: /api/v1/bulk-actions/{id}`.

Each ticket is checked on its own, as its own edit, transition or move would be (sight, `edit` permission, archived project, version lock, workflow, field rules). A refused ticket is reported with a stable `reason` and never undoes the others. For a transition whose condition is not met, `conditions` names what is missing, kept in both languages (`bulk_action_item.conditions`). Each change is written to the ticket's history with the origin of the request: `interface` for a session, `api` for a token (`bulk_action.origin`).

Tokens need the `tickets:write` scope; service accounts can run bulk actions too.

## Idempotency

With an `Idempotency-Key` header, a request sent again starts nothing more: it answers the action started first, **as it stands now** (the status code of the first answer, `Idempotent-Replayed: true`). The key is the caller's: the same key with another body gets `422 idempotency_key.reused`, and from another member it is another key. Once the action has expired (7 days), the replay answers what was stored.

The key is completed in the transaction that opens the action, before any ticket is changed, so a request cut halfway through the synchronous run never leaves the key "in flight": a replay answers the partial report, its `waiting` tickets included.

## Following progress

`GET /api/v1/bulk-actions/{id}` (the requester only, for 7 days) gives:

- `status`: `running` or `done`;
- `counts`: `changed`, `unchanged`, `refused`, `withParent`, `waiting`, and the totals `processed`, `succeeded` (changed, unchanged or moved with the parent) and `failed` (refused);
- `items`: every ticket in order; `?outcome=refused` lists the failures only, the counts staying those of all.

A script polls it until `status` is `done`. A browser also gets a `bulk` signal on `/api/v1/events`, its requester's only: `bulkId`, and `kind` `bulk.progressed` or `bulk.completed`. The worker sends it at most once a second per action (`SIGNAL_EVERY_MS`, `bulk_action.signalled_at`), and always for the last ticket, so that a large action does not crowd out the tenant's event log. The page `/bulk-actions/:id` reads the action again on each signal, every 3 s while the stream is cut, and every 15 s anyway in case a signal was missed.

## The worker

`bulk.item` jobs are claimed with `SKIP LOCKED`, so two workers never run the same ticket. Recording an outcome (`infra::bulk_actions::record`) only counts down the action's `remaining` when the item had no outcome yet, in the ticket's own transaction. A job retried after a crash, or a dead worker's job claimed again after its lease, therefore never changes or counts a ticket twice.
