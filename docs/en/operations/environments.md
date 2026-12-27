# Environments

[Operations guide](README.md) › Environments

The project runs two environments, each on its own machine installed as in [Installation](installation.md):

- **Acceptance** runs the release candidates of the next release, for the key users' acceptance campaign.
- **Production** runs the releases only.

Both are deployed, checked and rolled back from a workstation, with three `just` recipes. They run the scripts of `deploy/scripts/` on the machine over SSH, and check the environment from outside, as a browser does.

## Releases and release candidates

A release branch (`release/X.Y.Z`) gets a tag `vX.Y.Z-rc.N` for each build to accept: `rc.1` first, then a new candidate for each set of fixes. The release workflow tests and publishes its images, `ghcr.io/argoleon/mlbpp-*:vX.Y.Z-rc.N`, with their SBOMs, and never tags them `latest`. Once the go/no-go meeting decides go, the release is merged into `main` and tagged `vX.Y.Z`: that version is the one production runs.

A candidate's API answers the version `X.Y.Z` (`/api/v1/ping`): the images and `deploy/.env` say which candidate runs.

## Setting up an environment

**On the machine**, once:

1. Install the stack as in [Installation](installation.md): the clone of the repository, `deploy/.env`, `deploy/secrets/`. `MLBPP_VERSION` is then written by each deployment.
2. Give the SSH user of the deployments the right to run `docker` and to write in the installation folder.
3. On acceptance, point the help menu to the release branch, whose tag does not exist yet: `HELP_URL=https://github.com/argoleon/MyLittleBigProjectPlanner/blob/release/{version}/docs/{lang}/user-guide/README.md`.
4. Production should run the `observability` profile, for the alerts (see [Observability](observability.md)).

**On the workstation**, copy `deploy/environments/example.conf` as `deploy/environments/acceptance.conf` and `production.conf` (not committed), and fill them in:

| Variable | Value |
| --- | --- |
| `MLBPP_SSH` | The SSH destination: `user@host`, or a `Host` of `~/.ssh/config` |
| `MLBPP_DIR` | The installation folder on the machine, e.g. `/srv/mlbpp` |
| `MLBPP_URL` | The address of the installation, e.g. `https://planner.example.org` |
| `COMPOSE_PROFILES` | The optional profiles it runs, e.g. `observability` |

No secret goes there: SSH uses your keys, and each machine keeps its own `deploy/.env` and `deploy/secrets/`.

## Deploy

```sh
just deploy acceptance v0.17.0-rc.1
```

On the machine, `deploy/scripts/upgrade.sh` of that version follows the [upgrade procedure](upgrades.md#procedure):

1. When the stack runs, a full backup, then the **restore point**: the time after it.
2. The deployment files of the version (checkout of its tag), `MLBPP_VERSION` in `deploy/.env`, the secrets the version adds.
3. Pull and start. The command fails unless every service is healthy and the migrations ran.

Each deployment is a line of `deploy/deployments.log` on the machine: time, previous version, new version, restore point. The check below follows.

## Check

```sh
just env-check acceptance           # the version deployed
just env-check production v0.17.0   # a given version
```

From the workstation, it checks:
- every service running and healthy (`migrate` exited 0), on the images of the version;
- the API answering that version;
- the application and the portal served with their security headers and a valid certificate;
- the API asking for a session;
- the health endpoints not public;
- HTTP redirected to HTTPS.

`just compose-test` runs the same check on the local stack (`deploy/environments/local.conf`).

## Roll back

```sh
just rollback acceptance
```

It asks for confirmation. On the machine, `deploy/scripts/rollback.sh` goes back to the version before the last deployment:
- its deployment files and images;
- the database and the files restored to the restore point noted then, with [`restore.sh`](backup-and-restore.md#restore).

**What was written since the restore point is lost.** The script prints the time it took. A rollback cannot be rolled back, and a first installation has nothing to go back to: deploy a version instead.

### Rehearsal

Before the go-live, the rollback is rehearsed on acceptance, with its duration recorded in the go-live checklist:
1. Deploy candidate `rc.N` over `rc.N-1`, with the acceptance data in place.
2. Run `just rollback acceptance`, and note the time printed.
3. Check that `rc.N-1` runs with its data.
4. Deploy `rc.N` again.

## Without a workstation

On the machine itself, from the installation folder:

```sh
git fetch --tags && git checkout v0.17.0 && deploy/scripts/upgrade.sh v0.17.0
deploy/scripts/rollback.sh --yes
```

With the profiles in `COMPOSE_PROFILES`, as for every `docker compose` command.
