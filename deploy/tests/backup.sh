#!/usr/bin/env bash
# Backup test (L01-US06, L17-US05): WAL archiving works, the scheduler took
# its first full backup, differential and incremental backups run on demand
# and are listed, the metrics of the alerts are written; the files of the
# storage reach their backup, deleted ones are set aside. The restore drill
# is deploy/tests/restore.sh.
#
# Needs the local stack running: `just compose-up`.
source "$(dirname "$0")/lib.sh"

# pgBackRest in the backup service, with its secrets read from their files.
pgbackrest() { compose exec -T backup with-backup-secrets.sh pgbackrest --stanza=main "$@"; }

section "configuration"
expect_healthy backup
pgbackrest check > /dev/null || fail "pgbackrest check failed (WAL archiving)"
pass "WAL archiving and the repository are working"
env_dump="$(docker inspect --format '{{range .Config.Env}}{{println .}}{{end}}' "$(compose ps -q backup)")"
grep -q '^PGBACKREST_REPO1_CIPHER_PASS_FILE=/run/secrets/' <<< "$env_dump" || fail "the cipher key is not read from a secret file"
! grep -q '^PGBACKREST_REPO1_CIPHER_PASS=' <<< "$env_dump" || fail "the cipher key is in the container configuration"
pass "the repository key comes from a secret file only"

section "backups"
info="$(pgbackrest info --output=json)"
grep -q '"type":"full"' <<< "$info" || fail "no full backup: $info"
pass "the scheduler took a full backup"
pgbackrest --type=incr backup > /dev/null || fail "incremental backup failed"
info="$(pgbackrest info --output=json)"
grep -q '"type":"incr"' <<< "$info" || fail "no incremental backup listed: $info"
pass "an incremental backup runs and is listed"
pgbackrest --type=diff backup > /dev/null || fail "differential backup failed"
info="$(pgbackrest info --output=json)"
grep -q '"type":"diff"' <<< "$info" || fail "no differential backup listed: $info"
pass "a differential backup runs and is listed"
grep -q '"cipher":"aes-256-cbc"' <<< "$info" || fail "the repository is not encrypted: $info"
pass "the repository is encrypted"
pgbackrest info | sed 's/^/        /'

section "metrics of the alerts"
compose exec -T backup backup-scheduler.sh check || fail "the scheduler's check failed"
metrics="$(compose exec -T backup cat /var/lib/mlbpp-metrics/postgres-backup.prom)"
metric() { grep -E "^$1 " <<< "$metrics" | cut -d' ' -f2; }
[ "$(metric mlbpp_backup_repository_up)" = 1 ] || fail "the repository is not up in the metrics: $metrics"
for type in full diff incr; do
    [ "$(metric "mlbpp_backup_last_success_timestamp_seconds\\{type=\"$type\"\\}")" -gt 0 ] \
        || fail "no $type backup in the metrics: $metrics"
done
[ "$(metric mlbpp_wal_archive_last_archived_timestamp_seconds)" -gt 0 ] || fail "no WAL archived in the metrics: $metrics"
pass "the repository, each type of backup and WAL archiving are in the metrics"

section "files"
expect_healthy files-backup
files_metrics() { compose exec -T files-backup cat /metrics/files-backup.prom; }
verified="$(files_metrics | sed -n 's/^mlbpp_files_backup_verified_timestamp_seconds //p')"
[ $(($(date -u +%s) - verified)) -lt 900 ] || fail "the canary has not reached the backup lately: $(files_metrics)"
pass "the canary written to the storage reached the backup"
bucket="${S3_BUCKET:-mlbpp-attachments}"
key="backup-test/$(date +%s%N)"
curl_storage -o /dev/null -F "file=@/etc/hostname" "http://seaweedfs-private:8888/buckets/$bucket/$key"
copied() { compose exec -T files-backup test -f "/data/mirror/$bucket/$key"; }
wait_until "an object written to the storage reaches the backup" 60 copied
curl_storage -o /dev/null -X DELETE "http://seaweedfs-private:8888/buckets/$bucket/$key"
sleep 3
compose exec -T files-backup test -f "/data/mirror/$bucket/$key" || fail "the deletion reached the backup at once"
compose exec -T files-backup /etc/mlbpp/files-backup.sh prune > /dev/null || fail "the prune failed"
compose exec -T files-backup test -f "/data/deleted/$(date -u +%F)/$bucket/$key" \
    || fail "the deleted object was not set aside in /data/deleted/$(date -u +%F)"
! compose exec -T files-backup test -f "/data/mirror/$bucket/$key" || fail "the deleted object is still in the mirror"
pass "a deleted object stays in the backup, set aside until its retention ends"

# An archive of a whole organization (L18-US01) leaves the backup with the storage.
key="backup-test/tenant-exports/$(date +%s%N).zip"
curl_storage -o /dev/null -F "file=@/etc/hostname" "http://seaweedfs-private:8888/buckets/$bucket/$key"
wait_until "an organization's archive reaches the backup" 60 copied
curl_storage -o /dev/null -X DELETE "http://seaweedfs-private:8888/buckets/$bucket/$key"
sleep 3
compose exec -T files-backup /etc/mlbpp/files-backup.sh prune > /dev/null || fail "the prune failed"
! compose exec -T files-backup test -f "/data/mirror/$bucket/$key" || fail "the deleted archive is still in the mirror"
! compose exec -T files-backup test -f "/data/deleted/$(date -u +%F)/$bucket/$key" || fail "the deleted archive was set aside"
pass "a deleted archive of an organization leaves the backup"

echo "[$TEST_NAME] all passed"
