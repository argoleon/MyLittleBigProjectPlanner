# Hierarchy aggregates

A portfolio, program or project shows its planned load, consumed capacity, progress, open and late tickets, summed over its **distinct descendant projects** (specification §4). These figures are precomputed: a view reads one row per node, whatever the size of the tenant.

| Layer | File | Holds |
| --- | --- | --- |
| Rules | `backend/crates/domain/src/aggregates.rs` | The aggregation over the graph, the debounce, no I/O |
| Tables | `backend/migrations/*_node_aggregates.sql`, `*_hierarchy_ticket_counts.sql` | `project_figure`, `node_aggregate`, `node_aggregate_stale`; `project_ticket_stale`, `late_ticket_round` |
| SQL | `backend/crates/infra/src/aggregates.rs` | `mark_stale`, `mark_tickets_stale`, `queue_late`, `recompute`, `find` |
| Job | `backend/crates/worker/src/jobs.rs` | `node.aggregates` runs `recompute` in its tenant |
| Round | `backend/crates/worker/src/lib.rs` | `count_late_tickets` looks for the tickets that became late |
| HTTP | `backend/crates/api/src/hierarchy.rs` | `GET /hierarchy`, `GET /nodes/{id}/aggregate` |

## Rules

- A project reached through several paths counts once.
- The weighting of a link applies to the aggregates of **that link's parent only**. Higher up, the project counts whole. A project that is both a direct child and reached through a longer path counts whole too. A project never counts for more than 100 %.
- The weighting applies to amounts (planned load, capacity). Tickets are counted whole.
- A project aggregates itself and its sub-projects.
- Archived projects leave the aggregates of their ancestors.
- Confidential projects are counted like the others. Their number and their open tickets are also kept apart, so that a view can say what is anonymous. A member who sees a node sees its totals; a confidential project they have no access to shows as a veiled row with its planned load only.

## Where the figures come from

`project_figure` holds what is measured on a project by itself: planned minutes, capacity minutes, tickets by status category, late tickets. A project without a row counts as a project with nothing measured.

- **Load and capacity** are written by `infra::load_aggregates`, which then calls `mark_stale`. In the same transaction, that job (`workload.aggregates`) queues one `workload` signal for the browsers (`GET /api/v1/events`), with the first and last days of the weeks and months it recomputed and nothing else: no resource, ticket or project, so it can go to every member. The heatmap and its gadget read their data again (`web/projects/app/src/app/workload/workload-refresh.ts`), at most once every 2 s. Whatever changes the load or the capacity must call `load_aggregates::mark_stale`: the signal follows from it.
- **Tickets** are counted by the `node.aggregates` job itself, for the projects marked in `project_ticket_stale`. Whatever changes the number of tickets of a project, their status, their due date or what their statuses mean calls `infra::aggregates::mark_tickets_stale` in its own transaction: creating, editing, transitioning, moving or deleting a ticket, publishing a configuration, giving a project another one. The functions of `infra::issues`, `infra::series_edits` and `infra::configs` already do it. Marks are rows without a unique key, so two people changing tickets of the same project never wait for each other.

A ticket is **open** until the category of its status is "done", and **late** when it is open and its due date is before today in the tenant's time zone. This is not the `late` field of the query language, which is about missed recurring occurrences.

A ticket becomes late without being changed. Every five minutes, the worker calls `infra::aggregates::queue_late`: for each tenant whose day has changed since its last round (`late_ticket_round`), it marks the projects with tickets due in between. A worker that was stopped catches up.

`infra::aggregates::set_figures` writes the figures of a project directly, for tests.

## Keeping aggregates up to date

A change that may alter aggregates calls `infra::aggregates::mark_stale` **in its own transaction**: a link added or removed, a weighting, the confidentiality of a project, its archiving or restoring, its load. The repository functions of `infra::nodes` already do it; a new kind of change must do the same.

`mark_stale` writes the changed nodes to `node_aggregate_stale` and makes sure a `node.aggregates` job is queued for the tenant:

- no job queued: one is queued `RECOMPUTE_DELAY` (2 s) later;
- a job already queued within that delay: nothing more, it will take this change too. Changes made in a burst share one recompute;
- the queued job is locked (`FOR SHARE`) until the transaction ends, so that no worker claims it before the change is committed;
- a job already running does not count: it may have read the hierarchy before the change, so another one is queued.

The job takes every mark of its tenant, loads the links and the projects, and recomputes the marked nodes **and all their ancestors**. It only writes the rows that changed. Recomputes of a tenant run one at a time (advisory lock). With the worker polling every second, aggregates follow a change within about three seconds.

`infra::aggregates::mark_all_stale` asks for a full recompute of a tenant.

## Measures

Measured by the integration tests, on a developer machine, debug build:

| What | Test | Result |
| --- | --- | --- |
| Full recompute of a tenant of 1,000 projects (1,110 nodes, 2,100 links, each project under two programs) | `infra/tests/aggregates.rs` | about 40 ms |
| Recompute after one project changed (5 nodes) in that tenant | same | about 10 ms |
| `GET /hierarchy` and `GET /nodes/{id}/aggregate` on a portfolio of 1,000 projects, 95th percentile | `api/tests/hierarchy.rs` | under 20 ms (target: 200 ms) |

The tests fail above 3 s for the recompute and above 200 ms for the endpoints.
