# Going live

[Operations guide](README.md) › Going live

How a release goes from its release branch to production: the acceptance campaign on release candidates, the go/no-go checklist, the production release, and going back if it goes wrong. The first production release of the MVP, v0.17.0, follows it, and so do the later ones.

## The path of a release

1. **Release branch.** `release/X.Y.Z` is created from `develop` once the work package is complete: versions, changelog, upgrade notes. Only fixes go there afterwards.
2. **Release candidate.** Tag the branch `vX.Y.Z-rc.1`. The release workflow publishes its images and SBOMs (see [Environments](environments.md#releases-and-release-candidates)).
3. **Acceptance environment.** `just deploy acceptance vX.Y.Z-rc.1`, which checks the environment once deployed.
4. **Acceptance round.** `just acceptance-round vX.Y.Z-rc.1` opens the checklist issue of the round. Key users run the scenarios of the [acceptance catalog](../acceptance/README.md) and report defects.
5. **Fixes.** Each blocking defect is fixed by a pull request to the release branch, with a test that reproduces it. Then the next candidate (`rc.2`) is tagged and deployed, and a new round is opened. Its scenarios passed in the previous round stay ticked, except those touched by the fixes: `just acceptance-round vX.Y.Z-rc.2 <previous issue> L05 L08-US03`.
6. **Rollback rehearsal**, on acceptance, with a candidate deployed over the previous one ([Environments](environments.md#rehearsal)). Its duration goes into the checklist.
7. **Go/no-go meeting**, on the checklist below.
8. **Release.** On go:
   - Merge the release branch into `main` through a pull request.
   - Once `main`'s CI is green, tag `vX.Y.Z` on the merge commit. The release workflow publishes the images, and `latest`.
   - Publish the GitHub release, with the version's changelog and the SBOMs.
   - Merge `main` back into `develop`.
9. **Production.**
   - `just deploy production vX.Y.Z`, then the smoke test: a key user signs in, opens a project and creates a ticket.
   - Announce the release to the users, with the [user guide](../user-guide/README.md) and where to report a problem.

## Go/no-go checklist

Copy it into an issue named "Go/no-go: vX.Y.Z" before the meeting. Fill each line with its evidence (a link), and each participant signs off in a comment. The go needs every line ticked, or an exception written in the issue and accepted by the product owner.

```markdown
**Candidate:** vX.Y.Z-rc.N (commit …) · **Meeting:** YYYY-MM-DD

Acceptance
- [ ] Every essential scenario passed or has an accepted workaround: round issue #…
- [ ] Important scenarios: failures listed, each with its decision
- [ ] No open defect labelled `acceptance` that blocks an essential scenario
- [ ] Every candidate fix has its test, and the CI of the release branch is green at vX.Y.Z-rc.N

Targets (specification §19)
- [ ] Load test on the candidate: reads < 200 ms and writes < 500 ms at the 95th percentile, 1,000 users (`just load-test`, report in docs/en/developer-guide/load-tests.md)
- [ ] Initial load < 2 s, heatmap 200 resources × 3 months < 1 s, Gantt 5,000 rows (CI: `just web-bench`, initial-load stack test)
- [ ] Restore drill: data lost < 15 min, service back < 4 h (docs/en/developer-guide/restore-drill.md)

Security and quality
- [ ] Security audit: no open high or critical finding (docs/en/developer-guide/security-audit.md); DAST of the candidate's CI run without a new alert
- [ ] Tenant isolation suite green (CI)
- [ ] Dependencies: `cargo-deny` and `just web-audit` green, no exception past its date
- [ ] Accessibility: audit and statement up to date (docs/en/accessibility-audit.md), screen reader pass done

Operations
- [ ] Production machine: installed from the operations guide, DNS and certificate valid, `just env-check production` green on its current version (or on the stack before the first release)
- [ ] Emails reach a real inbox from production (an invitation sent and received)
- [ ] Backups of production: first full backup done; `pgbackrest_cipher_pass` and `data_encryption_key` kept off the machine
- [ ] Alerts: `observability` profile on production, a test alert received by email
- [ ] Rollback rehearsed on acceptance: … minutes (`just rollback acceptance`)
- [ ] First production release only: the fallback is agreed (below)

Documentation and support
- [ ] Release notes (CHANGELOG.md) with the upgrade notes
- [ ] User guide screenshots taken again on the release branch (`just docs-screenshots`)
- [ ] Users informed: date, interruption, where to report a problem

Sign-off: product owner, release manager, operator, key users' representative.
```

## Going back in production

Decide to go back when a blocking defect has no fix or workaround within the day, or data is wrong after the release. The decision is the product owner's, with the release manager.

- **After an upgrade** (the previous version ran in production): `just rollback production`. It deploys the previous version again, and restores the database and the files to the restore point noted before the upgrade ([Environments](environments.md#roll-back)). What users wrote since then is lost: tell them what to enter again. Then fix the defect on a hotfix branch (`hotfix/X.Y.Z`), and release it through the same path.
- **First production release** (no previous version): nothing to restore. Going back means returning to the previous tools.
  1. Agree before the go-live what that means: which tool, and who re-enters what.
  2. Export what users entered: lists in CSV or Excel ([Search and filters](../user-guide/search.md#export-a-list)), and the personal data exports for whoever asks.
  3. Stop the stack: `docker compose -f deploy/compose.yaml down`. The volumes and backups stay, for a later attempt.
