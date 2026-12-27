# Restore drill

Specification §19 sets two targets for an incident: at most 15 minutes of data lost (RPO), and the service back in under 4 hours (RTO). The restore drill checks both on a running stack. How the backups and the restore work is in [Backups and restore](../operations/backup-and-restore.md).

## What it does

`just restore-drill` (`deploy/tests/restore.sh`) starts the local production stack, then:

1. **Preparation**: creates an admin, signs in through the API, attaches a file to a ticket, waits until the file is scanned clean and has reached the files' backup.
2. **Point-in-time restore**: writes a marker, notes the time (the target), writes a second marker, deletes the attachment (row and stored file) and writes a stray object to the storage. It then restores to the target with `deploy/scripts/restore.sh --target`, and checks that the first marker is back, the second is not, the attachment is back and downloadable through the API, and the stray object is gone.
3. **Restore after a crash**: writes a marker every second for 60 seconds (`RESTORE_DRILL_WRITE_SECONDS`), kills PostgreSQL and deletes its volume, then restores to the latest transaction archived. The data lost is the time between the last marker committed and the last one restored. If no marker was restored, it is measured from the first one written. The restore's own time is the RTO.
4. **Afterwards**: checks the attachment against the storage, takes a full backup of the restored database, and waits until new files reach their backup again.

It fails if the data lost reaches 15 minutes or the restore takes 4 hours. Its report goes to `deploy/build/restore/drill-<time>.txt`. The CI deployment job runs it last, on the small dataset of the compose tests.

The drill **replaces the local stack's data**. Do not point it at a stack whose data you want to keep.

## Measured on the full dataset

Run on 2026-12-21, on the local stack of a development machine (12 threads, 30 GB of memory, NVMe disk, Docker Desktop). The dataset is the full load test dataset (`just load-test` seeds it): 308,065 tickets, 334,000 comments, 1,000 members, 2,000 projects, a 1.07 GB database. A full backup was taken after the seed, as the night's backup would be.

| Restore | Time (RTO) | Data lost (RPO) |
| --- | --- | --- |
| To a point in time | 59 s | (none: the target is reached) |
| To the latest transaction, after PostgreSQL was killed and its volume deleted | 57 s | 60 s, every marker written since the last archived WAL segment |

Steps of the restore after the crash:

| Step | Time |
| --- | --- |
| Check the backups, stop the stack | 8 s |
| Restore the database (`pgbackrest restore`, 1.1 GB) | 10 s |
| Replay the archived WAL | < 1 s |
| Recreate the storage, copy the files back | 27 s |
| Check the files against the database | < 1 s |
| Start the stack, until every service is healthy | 12 s |

Both targets are met by a wide margin. The data lost after a crash is the WAL segment that was not yet archived. It is bounded by `POSTGRES_ARCHIVE_TIMEOUT` (300 s by default) plus the time the segment takes to archive, so about 5 minutes at worst, under the 15 minutes of the target. In the drill, the markers were written for 60 s and none of them reached an archived segment, so all 60 s were lost.

## What makes it longer in production

- **The database's size**: `pgbackrest restore` reads and decompresses the whole backup. Restoring a remote S3 repository adds the transfer.
- **The WAL to replay**: everything written since the newest backup. With the default schedule (an incremental backup every 6 hours), that is at most 6 hours of WAL.
- **The files**: they are copied back one by one from the `files-backup` volume (`weed filer.copy`, 16 at a time), so this step grows with the number and size of the attachments.
- **A new machine**: installing Docker and the stack, putting the backup volumes or the S3 repository back, and pulling the images all come before the restore itself.

Run the drill again after a large change to the data volumes, the schedule or the infrastructure. Record the new numbers here.
