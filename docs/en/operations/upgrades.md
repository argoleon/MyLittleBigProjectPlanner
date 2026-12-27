# Upgrades

[Operations guide](README.md) › Upgrades

Every release is tagged `vX.Y.Z` and publishes its images with the same version. Its notes, on the project's GitHub releases page, list the changes, the new variables and anything to do by hand.

## What happens during an upgrade

- The `migrate` service applies the database migrations of the new version before `api` and `worker` start. Migrations only go forward: there is no command to undo one. To go back, restore the backup taken just before (below).
- The services restart: expect an interruption of a minute or so. Plan the upgrade outside working hours.
- The data volumes, the secrets and `deploy/.env` stay as they are.

## Procedure

`deploy/scripts/upgrade.sh VERSION` runs steps 2, 3 and 5 to 7, and sets `MLBPP_VERSION`; the new variables of step 4 stay yours, before it runs. It notes the restore point, and `just deploy` runs it from a workstation: see [Environments](environments.md). By hand:

1. **Read the release notes** of every version between yours and the new one.
2. **Take a full backup and note the time** (UTC). It is the point to come back to:

   ```sh
   date -u '+%Y-%m-%d %H:%M:%S+00'
   docker compose -f deploy/compose.yaml exec backup \
     with-backup-secrets.sh pgbackrest --stanza=main --type=full backup
   ```

3. **Get the deployment files of the new release**, in the folder of the installation:

   ```sh
   git fetch --tags
   git checkout v0.18.0
   ```

4. **Compare the variables**: `git diff v0.17.0 v0.18.0 -- deploy/.env.example` shows the new ones. Add those you need to `deploy/.env`, and set `MLBPP_VERSION=v0.18.0`.
5. **Create the new secrets**, if the release adds some: `deploy/scripts/generate-secrets.sh` creates only the missing files.
6. **Pull and start**, with the same profiles as before:

   ```sh
   docker compose -f deploy/compose.yaml pull
   docker compose -f deploy/compose.yaml up -d --wait
   ```

7. **Check**: `https://<MLBPP_DOMAIN>/api/v1/ping` gives the new version, every service is `healthy` (`docker compose -f deploy/compose.yaml ps`), and `docker compose -f deploy/compose.yaml logs migrate` ends without an error.

If `migrate` fails, `api` and `worker` do not start and the previous data is untouched: its log names the migration and the error. Fix the cause (disk space, for example) and run `up -d --wait` again, or go back.

## Going back to the previous version

The new version's migrations may have changed the database, which the previous version does not know. Going back therefore means restoring the backup taken at step 2. `deploy/scripts/rollback.sh --yes` does it for the last deployment of `upgrade.sh` ([Environments](environments.md#roll-back)). By hand:

```sh
git checkout v0.17.0                # and MLBPP_VERSION=v0.17.0 in deploy/.env
docker compose -f deploy/compose.yaml pull
COMPOSE_FILE=deploy/compose.yaml deploy/scripts/restore.sh --target '<time noted at step 2>' --yes
```

What was written between the upgrade and the restore is lost. See [Backups and restore](backup-and-restore.md#restore).

## Several versions at once

Upgrade from one version to the next, or straight to the latest: the migrations of every version in between run in order, from one `migrate`. The release notes say when a version must not be skipped.
