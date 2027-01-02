# Performance and load tests

The targets of the specification (§19) are checked by three tools, all run through `just`:

| Target (§19) | Checked by | Where |
| --- | --- | --- |
| API reads, 95th percentile < 200 ms | load test | `just load-test`, CI job "deploy" (reduced) |
| Writes with load check, 95th percentile < 500 ms | load test | same |
| Aggregate update after a change: a few seconds | load test (probe, 95th percentile < 5 s) | same |
| 1,000 concurrent users | load test, full scale: a thousand members at work, each acting every 5 to 15 s (about 100 requests a second) | `just load-test` (local, acceptance) |
| Heatmap of 200 resources over 3 months < 1 s | load test (the answer, every resource, < 500 ms) and heatmap bench (the drawing, < 500 ms after the answer) | both |
| Initial interface load < 2 s | initial load, on the production stack | `just compose-e2e initial-load-stack`, CI job "deploy" |
| Gantt: 5,000 rows, smooth scrolling | Gantt bench | `just web-bench`, CI job "web" |

## Load test

`backend/crates/loadtest` is a crate of the workspace that never ships: the images build `api`, `worker` and `mcp` only, and its tools run from an image of their own (`deploy/docker/loadtest.Dockerfile`, `just loadtest-image`), never published. It depends on [Goose](https://github.com/tag1consulting/goose) (Apache-2.0), which brings two dependencies the license policy accepts for this crate only (see `backend/deny.toml` and CLAUDE.md).

### The dataset: `seed`

`seed` writes a deterministic dataset straight into PostgreSQL through `infra`, under row-level security, as the application would: the same seed gives the same projects, tickets, summaries, dates, comments, time entries, assignments and series (ids and tokens are random).

| Scale | Large tenant | Other tenants |
| --- | --- | --- |
| `full` | 1,000 members (one tenant admin, the others project managers on one portfolio each), 10 portfolios × 10 programs × 20 projects = 2,000 projects of 150 tickets (300,000 tickets: epics, stories, tasks, bugs, sub-tasks, in every status, 80 % dated), comments, time entries, 500 resources (4 in 5 linked to members) in 25 teams, 20 % of the dated tickets assigned, 40 weekly series | `load-b` and `load-c`: 50 members, 20 projects of 100 tickets each |
| `ci` | 30 members, 12 projects of 40 tickets, 24 resources in 2 teams, 25 % assigned, 2 series | `load-b`, small |

The tenants around the large one are there for isolation under volume: the integration test (`backend/crates/loadtest/tests/seed.rs`) checks that each tenant sees only its own rows. Node keys, emails and team names start with the scale's letter (`F` for `full`, `C` for `ci`), so both scales can live in one tenant; a tenant that already holds a dataset of the same scale is refused. The large tenant gets an API quota of 1,000,000 requests a minute (the default for a tenant, 6,000, is shared by all its tokens) and blocking overloads with a 10 % tolerance. Each member gets an API token (tickets, projects, workload and time scopes, 90 days); the manifest (`manifest-SCALE.json`) lists the tenants, members and their tokens, the projects with their boards, the resources and the teams. It holds working tokens: keep it out of the repository (`deploy/build/` is ignored).

```text
seed --scale full|ci [--seed 42] [--today YYYY-MM-DD] [--tenant load] [--parallel 8] --out manifest.json
```

The database is reached with `LOADTEST_OWNER_URL` (creates the tenants) and `LOADTEST_APP_URL` (everything else, under RLS), or files holding them (`…_FILE`).

### The scenarios: `load`

Each simulated member signs in with its own token and works on the projects of its portfolio, waiting 5 to 15 s between requests (`LOADTEST_THINK_TIME`). "1,000 simultaneous users" (§19) is read as a thousand people working at once, about 100 requests a second, not a thousand requests a second (decided on 2026-12-18):

| Request (weight) | Target |
| --- | --- |
| `read: ticket` (6, plus one before each assignment) | 200 ms |
| `read: search` (4): open tickets by priority, a word of the summaries, late tickets, a former status of linked tickets, tickets done over a period | 200 ms |
| `read: board` (2): the cards of a Kanban board | 200 ms |
| `read: heatmap (team, 3 months)` (2) | 200 ms |
| `read: heatmap (all resources, 3 months)` (1) | 500 ms |
| `write: ticket` (1): a new priority | 500 ms |
| `write: time entry` (1): up to an hour, in the last 60 days; refused when the member's day passes 24 h (expected) | 500 ms |
| `write: assignment (load check)` (1): 2 h a day over up to 5 days within the ticket's dates; refused when it overloads the resource or the resource is already on it (expected) | 500 ms |
| `write: assignment removal`: the assignment just made, so that the data stays as generated | 500 ms |

Beside them, a probe cancels a ticket every 5 seconds and measures how long until the open tickets of its project's aggregate say so (`aggregates after a change`, 5 s at the 95th percentile, a wait past 30 s counted as a failure). A ticket it cannot cancel (already done, say) is passed over for another; the report says how many and why.

Goose sends the requests and measures them; `load` computes the 95th percentile of each request from Goose's histograms (the upper bound of the bucket, never faster than it was) and fails (exit status 1) when one misses its target, when more than 1 % of its answers are unexpected, or when a request never ran. Goose's options set the load (`--users`, `--increase-rate`, `--run-time`, `--report-file`); the metrics restart once every member has started, so the ramp-up is not measured. The settings come from `LOADTEST_MANIFEST`, `LOADTEST_BASE_URL`, `LOADTEST_TENANT`, `LOADTEST_INSECURE`, `LOADTEST_CONNECT_TO` and `LOADTEST_THINK_TIME` (see `src/bin/load.rs`). The report's title gives the requests a second reached. Before the run, it checks that the API takes the manifest's tokens.

### Running it

`just load-test` starts the local production stack (`just compose-up`), builds the tools' image, writes the dataset into the stack's `default` tenant from the backend network (with the stack's own database credentials), then runs the scenarios from the edge network, through Traefik and nginx:

```sh
just load-test                            # full: 1,000 members, 20 started a second, 10 minutes, 5-15 s between requests
just load-test full 1000 20 30m           # longer
just load-test full 1000 20 5m 2-6        # members acting more often (about 250 requests a second)
just load-test ci 30 10 90s 0.5-1.5       # what the CI runs (just load-test-ci)
```

The full dataset takes a while to write; its manifest is kept in `deploy/build/loadtest/` and later runs reuse it. After `just compose-reset`, delete the manifest (`load` says so when the tokens are refused). The run writes `deploy/build/loadtest/report-SCALE.md` (the verdict, also added to the CI job's summary) and Goose's `report-SCALE.html`.

The full run is the acceptance test of §19: run it on a machine of the production profile before a release that touches performance, and keep its report with the release notes. The CI job "deploy" runs the `ci` scale, 30 members waiting 0.5 to 1.5 s for 90 seconds (so that the short run gathers enough requests), against the same stack and with the same targets.

### Results (L17-US01, 2026-12-18)

On a laptop (Intel Core i5-13420H, Docker Desktop with 6 CPUs and 12 GB for the whole stack and the load generator), full dataset, `just load-test`: 1,000 members for 10 minutes, 110 requests a second, every target of §19 met, no unexpected answer.

| Request | Requests | 95th percentile | Target |
| --- | ---: | ---: | ---: |
| `read: ticket` | 22,364 | 11 ms | 200 ms |
| `read: search` | 12,651 | 21 ms | 200 ms |
| `read: board` | 6,668 | 26 ms | 200 ms |
| `read: heatmap (team, 3 months)` | 6,749 | 25 ms | 200 ms |
| `read: heatmap (all resources, 3 months)` | 3,756 | 115 ms | 500 ms |
| `write: ticket` | 3,854 | 30 ms | 500 ms |
| `write: time entry` | 3,827 | 22 ms | 500 ms |
| `write: assignment (load check)` | 3,691 | 65 ms | 500 ms |
| `write: assignment removal` | 2,732 | 13 ms | 500 ms |
| `aggregates after a change` | 87 | 3.1 s | 5 s |

Beyond it, members acting every 2 to 6 s (260 requests a second): still no error, but every request waits, 0.6 to 1.4 s at the 95th percentile. The machine's processors are the limit there, PostgreSQL using four of the six: a pool of 30 connections instead of 10 did no better.

## Front-end benchmarks

`just web-bench` serves the application built for production and runs `web/bench/*.bench.ts` in Chromium, the API answered by Playwright routes, three runs on fresh pages each, gated on the medians; `just web-bench heatmap` runs one. Reports in `web/dist/bench/` (JSON and Markdown, added to the CI job's summary, artifact `web-bench`).

- **Gantt** (`gantt.bench.ts`, L12): see [CI](ci.md#front-end-benchmarks).
- **Heatmap** (`heatmap.bench.ts`): 200 resources at the day, week and month scales. The cells must be on screen within 500 ms of the API's answer (the other half of the second goes to the answer, checked by the load test), 95 % of the frames within 34 ms while scrolling through the 200 rows, and the canvas never larger than the view.
## Initial load

`web/e2e/initial-load-stack.spec.ts` measures it where it matters, on the production stack: the build served compressed by nginx behind Traefik, the real API. A signed-in member opens the application cold (cache disabled) over a standard connection (10 Mbit/s down, 2 up, 40 ms round trip, Chromium's network emulation), three times. The median of the later of "home page up" (its heading shown, fonts loaded) and the largest contentful paint must come within 2 s. It runs with the stack's end-to-end tests (`just compose-e2e initial-load-stack`, CI job "deploy") and writes `web/dist/bench/initial-load.md` with the heaviest files. A bench against `ng serve` would not tell: it serves the files uncompressed.

The icon font is the self-hosted Material Symbols cut down to the icons the code uses (`just icons`, #474): see [the icons](#icons).

## Findings and fixes

Each bottleneck found by these runs is fixed with a test, and the fix names the measure before and after (L17-US01-T04):

| Finding | Before | Fix | After |
| --- | --- | --- | --- |
| The tenant's default API quota (6,000 requests a minute for all its tokens) answers 429 to a thousand members | – | the load tenant's own quota; production tenants with many API users set theirs (L15-US06) | – |
| PostgreSQL compiled the recursive query of what a member sees (`infra::grants::sight`) with its JIT at every request: its estimated cost passes `jit_above_cost` | ~300 ms a request, mostly compiling; every request of the first full run failed | the JIT off on the services' connections (`infra::db::connect_lazy`; test `the_application_pools_run_without_the_jit_compiler`) | 3 to 9 ms |
| A word searched in comments (`text ~ …`) read every matching comment of the tenant (`i.id IN (SELECT …)`), whatever the other conditions | 4.0 s for one project (42,000 matching comments); 2.8 s over the tenant | a correlated `EXISTS`: PostgreSQL probes the comments of the tickets kept, or hashes the matching ones when they are many (`infra::full_text`) | 9 ms; 0.9 s |
| The readiness check ran `SELECT 1` through the busy pool: under load it failed, Traefik took the API out until its next check, and every request got 503 meanwhile | up to half the requests answered 503 at 100 requests a second | its own connection (`infra::health`; test `ready_while_every_connection_of_the_pool_is_busy`) | no 503 |
| The heatmap left out the load on projects a member does not see by joining each daily load row to its ticket: the whole `issue` table read and hashed at each request (prepared statements get a generic plan) | 245 ms for 500 resources over 3 months, 224 ms a call on average under load, two thirds of the database's time | the project on each daily load row (migration `20270116000001`, kept by triggers when a row is written and when a ticket moves; test `each_row_carries_the_project_of_its_ticket_even_once_moved`); at the week and month scales, the hidden part read from the project shares stored with the sums (test in `api/tests/heatmap.rs`) | 4 ms a call (day scale); the heatmap of every resource 123 ms at the 95th percentile under load |
| Tickets read by the hundred (boards, searches) named their reporter and assignee with `app_member_name`, twice a ticket, about 0.2 ms a call | 41 ms a read on average under load | names read once per person, by one set-based function `app_member_names` (migrations `20270116000002`; tests `several_tickets_read_at_once_name_their_people_as_one_read_alone`, `a_service_account_shows_under_its_name_one_account_or_many_at_a_time`) | 4.8 ms → 0.8 ms for 150 tickets |
| Searches through the history (`status WAS`, `CHANGED`, P03-US01), with `i.id IN (SELECT …)`: two conditions on many changes read them again for every ticket | up to 0.9 s over 100,000 tickets and 600,000 changes | a correlated `EXISTS`, room in memory for the tickets the changes name (`work_mem` raised for these searches only), the total counted with the first page, and an index on the field and the date of the changes (migration `20270203000001`) | 30 to 190 ms, 0.3 s for the tickets whose status never changed |
| The icon font (Material Symbols, every icon, 4 axes) was 3.9 MB of the 4.4 MB of the first load | 4,044 ms (median, standard connection), 4.4 MB transferred | the font cut down to the icons the code uses (195 icons, 20 KiB), `just icons` / `just icons-check` (#474) | 805 ms, 524 KiB |

The pool of 10 connections (`DATABASE_MAX_CONNECTIONS`) holds once these are fixed: no request waited for a connection at 110 requests a second, and 30 did no better at 260. PgBouncer is not needed for the production profile of the MVP, one API, one worker and one MCP server on one machine, whose pools stay well under PostgreSQL's 100 connections; it becomes worth it with several API instances.

## Icons

The applications use about 200 of the 3,800 Material Symbols. `web/scripts/icons.mjs` finds them in the sources (the text of `<mat-icon>`, attributes named after an icon, string literals under a name holding "icon"), `web/scripts/subset-icons.py` (fontTools, in the web development image) cuts the font down to them, at weight 400, grade 0 and optical size 24, the fill axis kept. The result, `web/projects/ui/styles/icons/`, is committed with its record (`subset.json`: the names and the font's SHA-256) and the names list the code reads (`projects/ui/src/lib/icons/icon-names.ts`).

- `just icons` cuts the font again: run it after using a new icon.
- `just icons-check` (in `just web-check` and the CI job "web") fails when the code uses an icon the font lacks, keeps one it no longer uses, or when the font is not the one recorded.
- An icon chosen through the API (an issue type's, a request type's) may name any symbol: `iconOrFallback` and the `uiIcon` pipe show `help` for one the font lacks, rather than its name as text.
