# Backups and restore

[Operations guide](README.md) › Backups and restore

Targets of the specification (§19): less than 15 minutes of data lost (RPO), service back in less than 4 hours (RTO). The restore drill checks both (below).

## What is backed up

| What | How | Kept |
| --- | --- | --- |
| Database | pgBackRest: WAL archived continuously, scheduled full, differential and incremental backups (`backup` service) | `BACKUP_RETENTION_FULL` full backups (4, about a month), with what depends on them |
| Files (attachments, logos, exports) | Copied as they are written to the `files-backup` volume (`files-backup` service) | Present files: always; deleted files: `FILES_BACKUP_RETENTION_DAYS` (35 days) |
| Secrets, `deploy/.env` | By you: copy them off the server once, and after each change | |

Without `pgbackrest_cipher_pass`, the database backups cannot be read; without `data_encryption_key`, members with two-step verification cannot sign in after a restore. Keep both off the server.

## Database

- **WAL archiving.** PostgreSQL archives each WAL segment to the pgBackRest repository, at least every `POSTGRES_ARCHIVE_TIMEOUT` seconds (300). A crash loses at most the segment not yet archived, about 5 minutes, and the database can be restored to any point in time covered by the backups.
- **Schedule.** At `BACKUP_TIME` (UTC, 02:00): a full backup on `BACKUP_FULL_DAY` (Sunday), a differential one (changes since the full backup) the other days, and an incremental one (changes since the last backup) every `BACKUP_INCR_HOURS` hours in between (6). A first full backup is taken at the first start. Older backups and their WAL are expired after each backup.
- **Repository.** Encrypted (AES-256, key `pgbackrest_cipher_pass`) and compressed, on the `pgbackrest-repo` volume, on the same machine. **Keep a copy elsewhere**: put the volume on another disk and copy it off the machine, or use an S3 repository. For S3, set `PGBACKREST_REPO1_TYPE=s3`, `PGBACKREST_REPO1_S3_BUCKET`, `PGBACKREST_REPO1_S3_ENDPOINT`, `PGBACKREST_REPO1_S3_REGION` and `PGBACKREST_REPO1_PATH` on both `postgres` and `backup` in an override file, and give the keys as secret files through `PGBACKREST_REPO1_S3_KEY_FILE` and `PGBACKREST_REPO1_S3_KEY_SECRET_FILE`.
- **Checking.**

  ```sh
  docker compose -f deploy/compose.yaml exec backup with-backup-secrets.sh pgbackrest --stanza=main info   # the backups
  docker compose -f deploy/compose.yaml exec backup backup-scheduler.sh check                              # the repository, now
  ```

## Files

The `files-backup` service follows the storage's changes and copies every file to the `files-backup` volume as soon as it is written. A deleted file is not deleted from the backup at once: once a day, after `BACKUP_TIME`, the files gone from the storage are moved to `deleted/<day>/` in the volume and kept `FILES_BACKUP_RETENTION_DAYS` days. A database restored to any point of its backups therefore finds its files. The archives of whole organizations ([Exporting an organization](organization-export.md)) are the exception: once deleted, they leave the backup.

Every `FILES_BACKUP_CHECK_SECONDS` (300), the service writes a canary file to the storage and checks that it reaches the backup. It turns unhealthy when the canary has not arrived for 30 minutes.

The volume is on the same machine as the storage: keep it on another disk, or copy it off the machine regularly, for example:

```sh
docker run --rm -v mlbpp_files-backup:/data:ro -v /mnt/offsite:/out alpine \
  tar -czf /out/files-backup-$(date +%F).tar.gz -C /data .
```

## When an alert fires

With the `observability` profile, the alerts of [Observability](observability.md#alerts) are emailed.

| Alert | First checks |
| --- | --- |
| `BackupRepositoryUnavailable` | `backup-scheduler.sh check` (above) prints pgBackRest's error. Disk full or gone, S3 bucket or keys changed, `pgbackrest_cipher_pass` changed |
| `BackupFailed`, `BackupTooOld` | `docker compose -f deploy/compose.yaml logs backup`. Once the cause is fixed, take a backup by hand: `… exec backup with-backup-secrets.sh pgbackrest --stanza=main --type=full backup` |
| `WalArchivingFailing` | `docker compose -f deploy/compose.yaml logs postgres`: the archive command's error. While it lasts, the WAL piles up on the database's disk |
| `FilesBackupBehind`, `FilesBackupStopped` | `docker compose -f deploy/compose.yaml logs files-backup`; space left on the `files-backup` volume; `docker compose -f deploy/compose.yaml restart files-backup` |
| `…MetricsMissing`, `FilesBackupPruneLate` | The `backup` or `files-backup` service is stopped or stuck: its logs, then restart it |

## Restore

`deploy/scripts/restore.sh` **replaces** the stack's database and files with those of the backups.

On the same machine, after a crash or a mistake, run it from the installation folder. On a new machine: install the stack ([Installation](installation.md)) with the old `deploy/.env` and the old secrets, `pgbackrest_cipher_pass` above all, put back the `pgbackrest-repo` and `files-backup` volumes (or point to the S3 repository), then run it.

```sh
COMPOSE_FILE=deploy/compose.yaml deploy/scripts/restore.sh --yes                                    # the latest transaction archived
COMPOSE_FILE=deploy/compose.yaml deploy/scripts/restore.sh --target '2026-12-21 14:30:00+00' --yes  # a point in time (UTC)
```

With optional profiles, set `COMPOSE_PROFILES` too (e.g. `COMPOSE_PROFILES=sso,observability`), so that their services start again at the end. The script:

1. checks that the backups are readable, then stops the services;
2. restores the database (to the target, if given) and waits until PostgreSQL has replayed the archived WAL;
3. recreates the storage and copies the files back from their backup, deleted ones included;
4. checks that every file the restored database names is in the storage, with its size, and removes the files it does not name (written after the target). It stops with an error, listing them, if a file is missing;
5. starts the stack, prints the time taken, and takes a full backup of the restored database (`--no-backup` to skip it).

The file check also runs alone, read-only, at any time: `docker compose -f deploy/compose.yaml run --rm storage-check`.

## Restore drill

Restoring is only certain once tried. Run the drill on a test installation, never on the production one: it **replaces the data**.

The project's drill (`just restore-drill`, in a development checkout) restores a stack twice, as on a new machine: to a point in time, then to the latest transaction after PostgreSQL was killed and its volume deleted. It checks the data lost and the time taken against the targets. Measured on the load test's dataset (300,000 tickets, a 1.1 GB database): about one minute for each restore, 60 seconds of data lost. Details in [Restore drill](../developer-guide/restore-drill.md).

On your own installation, restore the backups of production on a test machine once a quarter, time it, and check a few tickets and attachments.
