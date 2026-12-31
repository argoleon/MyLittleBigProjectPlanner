# Continuous integration

Every CI step is a `just` recipe. GitHub Actions only prepares the runner (checkout, `just`, caches, registry login, and the `ci-disk-*` and `ci-dev-image` recipes) and calls them, so the pipeline runs the same way on a laptop and stays portable to another CI.

```sh
just ci            # the whole pipeline, as GitHub Actions runs it
just ci-backend    # or one job at a time
```

The GitHub CI is the gate before a pull request: its four jobs run in parallel on clean runners, with a fresh stack database, where `just ci` runs them one after another (and the local stack keeps the data of earlier runs). While developing, run locally only what the change touches; before opening the pull request, run the CI on the branch, which a push to a `feature/` branch does not do:

```sh
git push -u origin feature/L08-US02-daily-load
gh workflow run ci.yml --ref feature/L08-US02-daily-load
gh run watch "$(gh run list --workflow ci.yml --branch feature/L08-US02-daily-load --limit 1 --json databaseId -q '.[0].databaseId')"
```

Keep `just ci` and the `ci-*` recipes to reproduce a failing job locally.

## Jobs

`.github/workflows/ci.yml` runs on every pull request to `develop` and `main`, on pushes to `develop`, `main`, `release/**` and `hotfix/**`, and on demand (`workflow_dispatch`, e.g. on a feature branch before its pull request). Its four jobs run in parallel:

| Job | Recipe | Checks |
| --- | --- | --- |
| Secrets (gitleaks) | `just ci-security` | No secret in the whole git history (`just gitleaks`), with a self-test proving that a committed private key fails the scan |
| Backend | `just ci-backend` | `cargo fmt`, clippy (warnings are errors), domain purity, `.sqlx` up to date, unit tests (among them, `backend/openapi.json` up to date with the code), integration tests on a real PostgreSQL with RLS (`just check`); licenses, RustSec advisories and crate sources with cargo-deny, plus a fixture proving that a GPL dependency is rejected (`just deny`); compatibility of the API contract with the last release, with oasdiff (`just contract-check`, and `just contract-check-selftest` on its fixtures, see `backend/contract/README.md`) |
| Front end | `just ci-web` | ESLint (accessibility rules included) and stylelint, translation keys, the icon font against the icons the code uses (`just icons-check`), generated client up to date with `backend/openapi.json` (no Rust in this job), npm licenses (with fixture tests), Vitest, Playwright with axe-core (`just web-check`); `npm audit` (`just web-audit`); the front-end benchmarks and their gates: Gantt, heatmap (`just web-bench`, see below) |
| Deployment | `just ci-deploy` | shellcheck, actionlint and compose validation (`just deploy-lint`); the documentation against the code: every variable in the configuration reference and `.env.example`, every page in French, every link found (`just docs-check`); unit tests of the deployment's scripts, alert rules (promtool) and Alertmanager configuration (`just deploy-unit`); production images: health, non-root, no secret, SBOM, no critical vulnerability with a fix available (`just images-test`; accepted ones in `deploy/tests/grype.yaml`, third-party images reported by `just images-scan-stack`); the compose stack: smoke, backups, scaling, profiles, Playwright on the production build behind nginx and Traefik, the initial load's gate among them (`just compose-test`, see below); the reduced load test against the targets of §19 (`just load-test-ci`, see [Performance and load tests](load-tests.md)); the security scan: headers, cookie flags and OWASP ZAP, failing on a High alert (`just dast`, see [Security audit](security-audit.md)); the `dast` artifact keeps its reports 30 days; last, the restore drill: to a point in time, then after a crash, RPO and RTO checked (`just restore-drill`, see [Restore drill](restore-drill.md)) |

Artifacts: the SBOM of each image (`sbom`, every run), and the Playwright traces and screenshots when an end-to-end test fails (`e2e-results`, kept 14 days).

### Front-end benchmarks

`just web-bench` runs the benchmarks of `web/bench/`: the Gantt's below and the heatmap's (L17-US01, see [Performance and load tests](load-tests.md#front-end-benchmarks)); `just gantt-bench` runs the Gantt's alone. Their Markdown reports go to the job's summary, and the `web-bench` artifact keeps `web/dist/bench/` 30 days.

The Gantt's (L12-US01, #348, ADR [0001](../adr/0001-gantt-rendering.md)) serves the application built for production and opens the real Gantt page, its API answered by Playwright routes (`mockApi` of the end-to-end fixtures, and a synthetic Gantt: 5,000 tickets in 50 projects, 2,000 dependencies, deterministic). At each scale, three runs on fresh browser contexts measure: the first render (rows drawn, in milliseconds after the API's answer), then the interval between animation frames while scrolling (wheel input, frame by frame, jumps), Chromium's long animation frames and the rows in the page. It writes `web/dist/bench/` (`gantt.json`, `gantt.md`, a screenshot per scale, the week scale in dark mode too, and a Chromium trace of the week scale), prints the table and adds it to the job's summary.

It is a gate, on the medians of the three runs: at each scale, the rows drawn within 1.5 s of the API's answer, 95 % of the scrolled frame intervals within two refreshes at 60 Hz (34 ms, so that a frame one refresh late passes, timer jitter included), at most 2 % of them over 50 ms, and fewer than 100 rows in the page (only those in view). A missed gate fails the job after the report is written.

`.github/workflows/release.yml` runs on a version tag (`vX.Y.Z`, set on `main` when a release is finished) and on a release candidate (`vX.Y.Z-rc.N`, set on a `release/X.Y.Z` branch for the acceptance environment): it tests the images, publishes them to GitHub Container Registry (`ghcr.io/argoleon/mlbpp-*:vX.Y.Z`, plus `latest` for a release, never for a candidate) and keeps their SBOMs for a year. `just contract-check` compares with the last release, never with a candidate.

### CodeQL

`.github/workflows/codeql.yml` runs GitHub's static security analysis on every pull request to `develop` and `main`, on pushes to the long-lived branches, and every week; its alerts are in the repository's Security tab. It is the one workflow without a `just` recipe: CodeQL only runs through its own action. It needs CodeQL's *default setup* to be off (Settings › Advanced Security), as GitHub refuses the results of a workflow while it is on.

Rust test code is left out, since its fixed passwords and assertion messages look like leaks: the `tests/` directories, `testkit` and `loadtest` by `.github/codeql/config.yml`, the `#[cfg(test)]` modules by the extractor's option `cargo_cfg_overrides` in the workflow. An alert on code that ships is fixed, or dismissed in the Security tab with the reason.

### Policies enforced

- **Licenses** (CLAUDE.md, "Licensing"): `backend/deny.toml` for crates, `web/scripts/check-licenses.mjs` for npm packages, the latter checking the shipped bundles themselves for tools-only licenses.
- **Vulnerabilities**: any RustSec advisory or yanked crate fails; npm: any known vulnerability in what ships, high or critical ones in build and test tools (`web/scripts/check-audit.mjs`). An advisory with no fixed version may be accepted in the tools only, by an entry in `web/audit-exceptions.json`: the advisory, its package, the reason and a review date, past which the audit fails again. What ships never has exceptions.
- **Secrets**: a false positive is either annotated inline (`gitleaks:allow` with the reason) or, for a past commit, allowed in `.gitleaks.toml` by file and value (never by commit id, which a rewrite of the history changes).

## Configuring the repository

### Secrets

| Secret | Use |
| --- | --- |
| `DOCKERHUB_USERNAME`, `DOCKERHUB_TOKEN` | Recommended. A Docker Hub account (a free one is enough) with a read-only access token: anonymous pulls from shared CI runners quickly hit Docker Hub's rate limit, and the pipeline pulls about fifteen images. Without them, the login steps are skipped. |

Publishing to GitHub Container Registry uses the workflow's own `GITHUB_TOKEN`; nothing to configure. The CI also keeps there, besides the released images, the development image of the Rust toolchain (`ghcr.io/argoleon/mlbpp-dev-backend`) and the build cache of the Rust images (`ghcr.io/argoleon/mlbpp-build-cache`), see below.

### Branch protection

Settings › Rules › Rulesets (or Settings › Branches), for `main` and `develop`:

- Require a pull request before merging, with at least one approval; dismiss stale approvals when new commits are pushed.
- Require these status checks to pass, and the branch to be up to date: `Secrets (gitleaks)`, `Backend (fmt, clippy, tests on PostgreSQL, cargo-deny)`, `Front end (lint, tests, licenses, audit, e2e and axe-core)`, `Deployment (images, SBOM, compose stack, e2e)`.
- Block force pushes and deletions.
- Allow merge commits (Gitflow keeps the history of each feature); `main` only receives `release/*` and `hotfix/*` branches.

Branch protection on a private repository needs a paid GitHub plan (Pro, Team or Enterprise); on a public repository it is free.

## Duration and caches

The four jobs run in parallel; the deployment job is the longest. What keeps them short:

- **Build caches of the development containers.** They live in Docker volumes; in CI, `CARGO_HOME_MOUNT`, `CARGO_TARGET_MOUNT` and `NPM_CACHE_MOUNT` turn them into directories of the runner, saved by `actions/cache` between runs and keyed on the lock files.
- **Development image of the Rust toolchain** (sqlx-cli, cargo-deny… compiled from source: about five minutes). `just ci-dev-image` pulls `ghcr.io/argoleon/mlbpp-dev-backend:<hash of deploy/dev/backend.Dockerfile>`, or builds it when none is published for that Dockerfile. Only the backend job needs it.
- **Compiled dependencies of the Rust images.** `deploy/docker/backend.Dockerfile` compiles them in a layer of their own (cargo-chef), which only changes with `Cargo.lock`; `deploy/compose.ci-cache.yaml` reads the layers of earlier builds from a registry cache, so only our crates are compiled.
- **Disk space.** A runner with less than 40 GB free lacks room for the test binaries and the stack: `just ci-disk-free` then deletes unused preinstalled toolchains in the background while images and caches are fetched, and `just ci-disk-wait` waits for it before the heavy steps. Runners with a larger disk skip it.
- **End-to-end tests on the stack.** Every Playwright test, in both themes and both languages, runs in the front-end job on the production build (`ng serve --configuration production`). The deployment job runs on the stack only what it adds: the tests that need it (`*-stack.spec.ts`) and each screen's axe-core pass in one theme and language (light, French), which loads every screen behind nginx and its Content-Security-Policy. `just compose-e2e` alone still runs them all. Among the stack tests, `a11y-routes-stack.spec.ts` sweeps every route of the application and the portal with axe-core, in both themes and languages and with real data, plus reflow at 320 px and text spacing; `keyboard-stack.spec.ts` completes the key tasks with the keyboard alone (see the [accessibility audit](../accessibility-audit.md)).

Who writes the shared layers: every run reads the development image and the build cache; only pushes to `develop`, `main`, `release/**` and `hotfix/**` publish them (`DEV_IMAGE_PUSH`, `MLBPP_BUILD_CACHE_WRITE`), so a pull request never changes what the long-lived branches build with. A pull request that changes the development Dockerfile builds its image itself. The release workflow uses neither: released images are always built from scratch.

Run a job alone with its recipe, e.g. `just ci-deploy`.
