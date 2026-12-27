# Acceptance scenarios

The scenarios the key users run on the acceptance environment before a release goes to production: one per user story of the MVP, grouped by work package (specification §20). En français : [Scénarios de recette](../../fr/acceptance/README.md).

How a release goes from its release branch to production, and the go/no-go checklist that reads the results: [Going live](../operations/go-live.md).

## Packages

| Package | Level | Scenarios | Manual | Automated | Evidence |
| --- | --- | --- | --- | --- | --- |
| [L01 Technical foundation](l01.md) | essential | 8 | 0 | 2 | 6 |
| [L02 Identities, roles, permissions](l02.md) | essential | 9 | 1 | 7 | 1 |
| [L03 Hierarchy](l03.md) | essential | 6 | 1 | 5 | 0 |
| [L04 Project configuration](l04.md) | essential | 8 | 0 | 8 | 0 |
| [L05 Tickets and collaboration](l05.md) | essential | 9 | 1 | 8 | 0 |
| [L06 Search and Kanban](l06.md) | essential, important | 8 | 0 | 8 | 0 |
| [L07 Resources and capacity](l07.md) | essential | 6 | 0 | 6 | 0 |
| [L08 Assignments, workload](l08.md) | essential, important | 10 | 2 | 8 | 0 |
| [L09 Scrum and versions](l09.md) | important | 7 | 3 | 4 | 0 |
| [L10 Time tracking](l10.md) | important | 3 | 0 | 3 | 0 |
| [L11 Recurrences, time slots](l11.md) | essential | 6 | 2 | 4 | 0 |
| [L12 Gantt](l12.md) | essential | 6 | 0 | 5 | 1 |
| [L13 Portal](l13.md) | essential | 7 | 2 | 5 | 0 |
| [L14 Dashboards](l14.md) | important | 4 | 0 | 4 | 0 |
| [L15 Public API and OAuth](l15.md) | essential | 7 | 2 | 5 | 0 |
| [L16 MCP](l16.md) | important | 5 | 3 | 2 | 0 |
| [L17 Industrialization, acceptance](l17.md) | essential | 7 | 0 | 0 | 7 |

Every essential package must be accepted for the go: each of its scenarios passed, or failed with a workaround the product owner accepted. Important packages (L09, L10, L14, L16, and some stories of L06 and L08) do not block the go on their own: their failures are listed at the go/no-go meeting, each with its decision.

## Kinds of scenario

- **Manual**: a key user runs the steps on the acceptance environment and checks the expected results.
- **Automated**: a Playwright test of the CI runs the main flow on the production stack (`Automated by` names it). The release manager ticks it once the CI run of the release branch at the candidate is green. A key user may replay its steps too.
- **Evidence**: a technical story nobody can accept from the screens. The release manager checks the evidence named (a CI job, a report, a document) against the expected results.

*Who* names the key user's role for the scenario: member, project lead, resource manager, organization admin, requester, portal agent, operator or release manager.

## Running a round

A round is one release candidate on the acceptance environment, followed in one GitHub issue.

1. The release manager deploys the candidate and checks the environment: `just deploy acceptance v0.17.0-rc.1` (see [Environments](../operations/environments.md)).
2. They open the round's issue: `just acceptance-round v0.17.0-rc.1`. It lists every scenario of the catalog at that version, unticked, with its kind and *Who*.
3. Key users run their manual scenarios, in any order, on data of their own: create the projects, members and tickets the prerequisites name. When a scenario passes, they tick it.
4. When it fails, they leave it unticked and open a **defect**: a GitHub issue labelled `acceptance`, titled with the scenario id (`L05-US03: the comment is not saved`), with the steps, what they saw, what they expected, and screenshots. They link it in a comment of the round's issue. If a workaround exists and the product owner accepts it, the scenario is ticked with a comment naming the workaround.
5. The release manager ticks the automated scenarios from the candidate's CI run, and the evidence scenarios from their evidence.
6. Blocking defects are fixed on the release branch, and a new candidate starts a new round. `just acceptance-round v0.17.0-rc.2 <previous issue> L05 L08-US03` keeps the scenarios ticked in the previous round, except those of the packages and scenarios named, which the fixes touched: they are run again.

The round's issue is the record of the campaign: the go/no-go meeting reads the last one.

## Writing scenarios

`just docs-check` checks the catalog: each page in both languages with the same scenarios, kinds and tests; every scenario complete; every test named exists in `web/e2e/`. A new user story gets its scenario on its package's page, in the same format:

```markdown
## L05-US01 · Create a ticket with the fields of its type

- Story: [#123](https://github.com/argoleon/MyLittleBigProjectPlanner/issues/123), essential
- Kind: automated
- Automated by: `tickets-stack.spec.ts` › <test title, exactly>
- Who: member

Prerequisites: <optional>

1. <Step>

Expected:

- <Observable result>
```

An evidence scenario has `- Evidence: …` lines instead of steps. The French page uses `Récit`, `Nature` (`manuel`, `automatisé`, `preuve`), `Automatisé par`, `Preuve`, `Qui`, `Prérequis` and `Attendu`.
