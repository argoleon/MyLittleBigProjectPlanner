#!/usr/bin/env bash
# Restore drill (L17-US05): the stack is restored from its backups twice,
# as on a new machine (its database and storage volumes deleted, the backup
# volumes and deploy/secrets/ kept), with deploy/scripts/restore.sh:
#
# 1. To a point in time: a file attached before it and removed after it is
#    back, consistent with its row; what was written after it is gone.
# 2. To the latest transaction archived, after PostgreSQL was killed while
#    writing: the data lost (RPO) must stay under 15 minutes, the restore
#    (RTO) under 4 hours.
#
# Both measures go to deploy/build/restore/drill-<time>.txt. It REPLACES the
# stack's data: needs the local stack running (`just compose-up`).
source "$(dirname "$0")/lib.sh"

export COMPOSE_FILE=deploy/compose.yaml:deploy/compose.local.yaml
RPO_LIMIT=$((15 * 60))
# How long markers are written before the crash: past archive_timeout
# (300 s), WAL segments are archived meanwhile, as in production.
WRITE_SECONDS="${RESTORE_DRILL_WRITE_SECONDS:-60}"
bucket="${S3_BUCKET:-mlbpp-attachments}"
RTO_LIMIT=$((4 * 3600))
REPORT_DIR=deploy/build/restore
mkdir -p "$REPORT_DIR"
REPORT="$REPORT_DIR/drill-$(date -u +%Y%m%dT%H%M%SZ).txt"
record() { echo "$*" | tee -a "$REPORT"; }

sql() { psql_admin -c "$1"; }
# Waits until PostgreSQL has archived the WAL written so far.
archive_now() {
    local lsn
    lsn="$(sql "SELECT pg_walfile_name(pg_current_wal_lsn())")"
    sql "SELECT pg_switch_wal()" > /dev/null
    archived() { [ "$(sql "SELECT coalesce(last_archived_wal, '') >= '$lsn' FROM pg_stat_archiver")" = t ]; }
    wait_until "the WAL written so far is archived" 120 archived
}
api_ready() { [ "$(status_of https://localhost/api/v1/ping)" = 200 ]; }
# Seconds the restore took, from restore.sh's last line.
restore() {
    local log="$REPORT_DIR/restore.log"
    deploy/scripts/restore.sh --no-backup --yes "$@" 2>&1 | tee "$log" | sed 's/^/        /' >&2
    [ "${PIPESTATUS[0]}" = 0 ] || fail "restore.sh failed (see $log)"
    wait_until "the API answers through Traefik" 120 api_ready >&2
    sed -n 's/^RESTORE_SECONDS=//p' "$log"
}

section "a tenant administrator and a ticket with a file"
expect_healthy postgres backup seaweedfs files-backup
wait_until "the API answers through Traefik" 120 api_ready
drill_email="restore-drill-$(date +%s)@example.test"
drill_secret="$(head -c 24 /dev/urandom | base64 | tr -d '/+=')Aa1!"
printf '%s\n' "$drill_secret" | compose exec -T api /usr/local/bin/api add-member default "$drill_email" "Restore Drill" --role tenant_admin > /dev/null \
    || fail "api add-member failed"
signed_in="$(curl_edge --include -X POST https://localhost/api/v1/auth/sign-in \
    -H 'content-type: application/json' -d "{\"email\": \"$drill_email\", \"password\": \"$drill_secret\"}" | tr -d '\r')"
grep -q '^HTTP/[0-9.]* 200' <<< "$signed_in" || fail "sign-in failed: $signed_in"
session="$(grep -i '^set-cookie: mlbpp_session=' <<< "$signed_in" | sed -E 's/^[^=]*=([^;]*);.*/\1/')"
csrf="$(grep -i '^set-cookie: mlbpp_csrf=' <<< "$signed_in" | sed -E 's/^[^=]*=([^;]*);.*/\1/')"
api() { curl_edge -H "cookie: mlbpp_session=$session; mlbpp_csrf=$csrf" -H "x-csrf-token: $csrf" "$@"; }
issue="$(sql "SELECT key FROM issue WHERE tenant_id = (SELECT id FROM tenant WHERE slug = 'default') ORDER BY created_at LIMIT 1")"
[ -n "$issue" ] || fail "no ticket in the default tenant"
content="Restore drill $(date -u +%FT%TZ)"
slot="$(api -X POST "https://localhost/api/v1/issues/$issue/attachments" -H 'content-type: application/json' \
    -d "{\"name\": \"restore-drill.txt\", \"size\": ${#content}, \"mediaType\": \"text/plain\"}")"
attachment="$(grep -o '"id":"[^"]*"' <<< "$slot" | head -n 1 | cut -d'"' -f4)"
upload_url="$(grep -o '"uploadUrl":"[^"]*"' <<< "$slot" | cut -d'"' -f4 | sed 's/\\u0026/\&/g')"
[ -n "$attachment" ] && [ -n "$upload_url" ] || fail "no upload slot: $slot"
[ "$(curl_edge --output /dev/null --write-out '%{http_code}' -X PUT --data-binary "$content" "https://localhost$upload_url")" = 200 ] \
    || fail "the upload was refused"
api --fail --output /dev/null -X POST "https://localhost/api/v1/issues/$issue/attachments/$attachment/uploaded" || fail "uploaded refused"
clean() { [ "$(sql "SELECT status FROM attachment WHERE id = '$attachment'")" = clean ]; }
wait_until "the file attached to $issue is scanned clean" 120 clean
object="$(sql "SELECT object_key FROM attachment WHERE id = '$attachment'")"
in_backup() { compose exec -T files-backup test -f "/data/mirror/$bucket/$object"; }
wait_until "the file reached the backup" 120 in_backup

section "1. restore to a point in time"
sql "CREATE SCHEMA IF NOT EXISTS restore_drill;
     CREATE TABLE IF NOT EXISTS restore_drill.marker (label text PRIMARY KEY, at timestamptz NOT NULL DEFAULT clock_timestamp())" > /dev/null
sql "INSERT INTO restore_drill.marker (label) VALUES ('before-$attachment')" > /dev/null
sleep 2
target="$(sql "SELECT clock_timestamp()")"
sleep 2
sql "INSERT INTO restore_drill.marker (label) VALUES ('after-$attachment')" > /dev/null
# After the target: the file removed, row and object, as an erasure would;
# an object nothing names written.
sql "DELETE FROM attachment WHERE id = '$attachment'" > /dev/null
curl_storage -o /dev/null -X DELETE "http://seaweedfs-private:8888/buckets/$bucket/$object"
late="$(sql "SELECT id FROM tenant WHERE slug = 'default'")/files/restore-drill-late"
curl_storage -o /dev/null -F "file=@/etc/hostname" "http://seaweedfs-private:8888/buckets/$bucket/$late"
archive_now

seconds="$(restore --target "$target")"
[ "$(sql "SELECT count(*) FROM restore_drill.marker WHERE label = 'before-$attachment'")" = 1 ] || fail "what was written before the target is gone"
[ "$(sql "SELECT count(*) FROM restore_drill.marker WHERE label = 'after-$attachment'")" = 0 ] || fail "what was written after the target is there"
pass "the database is as it was at $target"
[ "$(sql "SELECT status FROM attachment WHERE id = '$attachment'")" = clean ] || fail "the file's row is not back"
body="$(api "https://localhost/api/v1/issues/$issue/attachments/$attachment/content" --location)"
[ "$body" = "$content" ] || fail "the file's content is not back: $body"
pass "the file removed after the target is back, with its row"
[ "$(curl_storage -o /dev/null -w '%{http_code}' "http://seaweedfs-private:8888/buckets/$bucket/$late")" = 404 ] \
    || fail "the object written after the target is still there"
pass "the object written after the target is removed"
record "point-in-time restore to $target: ${seconds}s"

section "2. restore to the latest transaction, after a crash"
# Writes a marker every second until PostgreSQL is killed, noting when each
# one was committed.
written="$REPORT_DIR/written.txt"
: > "$written"
writer() {
    local n=0 at
    while at="$(psql_admin -q -c "INSERT INTO restore_drill.marker (label) VALUES ('crash-$attachment-$n') RETURNING extract(epoch FROM at)::bigint" 2> /dev/null)"; do
        echo "$at" >> "$written"
        n=$((n + 1))
        sleep 1
    done
}
writer &
writer_pid=$!
sleep "$WRITE_SECONDS"
compose kill postgres > /dev/null
wait "$writer_pid" || true
last_written="$(tail -n 1 "$written")"
[ -n "$last_written" ] || fail "no marker written before the crash"
# A new machine: no database, no storage; the backup volumes only.
# (backup reads the database's volume too.)
compose rm --stop --force postgres backup > /dev/null
docker volume rm mlbpp_postgres-data > /dev/null

seconds="$(restore)"
# The data lost: from the last marker restored (or, if none is, from the
# first written) to the last one committed before the crash.
first_written="$(head -n 1 "$written")"
last_restored="$(sql "SELECT coalesce(extract(epoch FROM max(at))::bigint, 0) FROM restore_drill.marker WHERE label LIKE 'crash-$attachment-%'")"
if [ "$last_restored" -gt 0 ]; then
    rpo=$((last_written - last_restored))
    restored_text="last one restored $(date -u -d "@$last_restored" +%T)"
else
    rpo=$((last_written - first_written + 1))
    restored_text="none restored, the first written $(date -u -d "@$first_written" +%T)"
fi
record "restore to the latest transaction after a crash: ${seconds}s; data lost: ${rpo}s (markers written for ${WRITE_SECONDS}s, the last at $(date -u -d "@$last_written" +%T); $restored_text)"
[ "$rpo" -lt "$RPO_LIMIT" ] || fail "data lost: ${rpo}s, over the 15 minutes of the target"
pass "data lost: ${rpo}s (target: under 15 minutes)"
[ "$seconds" -lt "$RTO_LIMIT" ] || fail "restored in ${seconds}s, over the 4 hours of the target"
pass "restored in ${seconds}s (target: under 4 hours)"
[ "$(sql "SELECT status FROM attachment WHERE id = '$attachment'")" = clean ] || fail "the file's row is gone"
body="$(api "https://localhost/api/v1/issues/$issue/attachments/$attachment/content" --location)"
[ "$body" = "$content" ] || fail "the file's content is gone: $body"
pass "files and database consistent: the file is there"

section "backups after the restore"
compose exec -T backup with-backup-secrets.sh pgbackrest --stanza=main --type=full backup > /dev/null \
    || fail "no full backup of the restored database"
pass "a full backup of the restored database"
restored_at="$(date -u +%s)"
files_caught_up() {
    [ "$(compose exec -T files-backup cat /data/state/verified)" -gt "$restored_at" ]
}
wait_until "files written after the restore reach their backup again" 600 files_caught_up
sql "DROP SCHEMA restore_drill CASCADE" > /dev/null
record "dataset: $(sql "SELECT count(*) FROM issue") tickets, $(sql "SELECT count(*) FROM attachment") attachments, database $(sql "SELECT pg_size_pretty(pg_database_size('mlbpp'))")"
echo "[$TEST_NAME] all passed: $REPORT"
