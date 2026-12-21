#!/usr/bin/env bash
# Unit tests of the backup scheduler's functions (deploy/postgres/backup-lib.sh):
# which backup comes next, the settings refused, the metrics written from
# pgBackRest's answer. No stack needed: `just deploy-unit` runs it in a
# Debian container, as the postgres image is.
set -euo pipefail
cd "$(dirname "$0")/../.."

# shellcheck source=deploy/postgres/backup-lib.sh
source deploy/postgres/backup-lib.sh

failures=0
pass() { echo "  ok    $*"; }
fail() {
    echo "  FAIL  $*" >&2
    failures=$((failures + 1))
}
expect() {
    local description="$1" expected="$2" actual="$3"
    if [ "$expected" = "$actual" ]; then pass "$description"; else fail "$description: expected '$expected', got '$actual'"; fi
}
at() { date -u -d "$1" +%s; }
# next AT: the next backup after AT, as "YYYY-MM-DD HH:MM type".
next() {
    local epoch type
    read -r epoch type <<< "$(next_backup "$(at "$1")")"
    echo "$(date -u -d "@$epoch" '+%F %H:%M') $type"
}

echo "[backup-schedule] next backup"
BACKUP_TIME=02:00 BACKUP_FULL_DAY=7 BACKUP_INCR_HOURS=6
# 2026-12-20 is a Sunday, 2026-12-21 a Monday.
expect "before the daily time on the full day: the full backup" "2026-12-20 02:00 full" "$(next '2026-12-20 01:00')"
expect "the daily time on another day: a differential backup" "2026-12-21 02:00 diff" "$(next '2026-12-21 01:59:59')"
expect "right at a backup's time: the following one" "2026-12-21 08:00 incr" "$(next '2026-12-21 02:00')"
expect "between incremental ones: the next incremental" "2026-12-21 14:00 incr" "$(next '2026-12-21 09:30')"
expect "after the last incremental of the day: the next day's" "2026-12-22 02:00 diff" "$(next '2026-12-21 20:00')"
expect "past midnight: the previous day's last incremental" "2026-12-22 02:00 diff" "$(next '2026-12-22 00:30')"
BACKUP_TIME=23:30
expect "a late daily time: its incremental ones run the next day" "2026-12-22 05:30 incr" "$(next '2026-12-22 01:00')"
BACKUP_TIME=02:00 BACKUP_INCR_HOURS=0
expect "no incremental backups: daily ones only" "2026-12-21 02:00 diff" "$(next '2026-12-20 02:00')"
BACKUP_FULL_DAY=1 BACKUP_INCR_HOURS=12
expect "the full backup on the day chosen" "2026-12-21 02:00 full" "$(next '2026-12-20 14:30')"

echo "[backup-schedule] settings"
BACKUP_TIME=02:00 BACKUP_FULL_DAY=7 BACKUP_INCR_HOURS=6
if validate_schedule; then pass "the defaults are valid"; else fail "the defaults are refused"; fi
for setting in BACKUP_TIME=2:00 BACKUP_TIME=24:00 BACKUP_FULL_DAY=0 BACKUP_FULL_DAY=8 BACKUP_INCR_HOURS=5 BACKUP_INCR_HOURS=24; do
    if (declare "$setting" && validate_schedule 2> /dev/null); then
        fail "$setting is accepted"
    else
        pass "$setting is refused"
    fi
done

echo "[backup-schedule] metrics"
# pgBackRest 2.60's answer: a full backup, then an incremental one.
info='[{"archive":[{"database":{"id":1,"repo-key":1},"id":"18-1","max":"000000010000000000000021","min":"000000010000000000000001"}],"backup":[{"archive":{"start":"000000010000000000000003","stop":"000000010000000000000003"},"backrest":{"format":5,"version":"2.60.1"},"database":{"id":1,"repo-key":1},"error":false,"info":{"delta":35327024,"repository":{"delta":4021008,"size":4021008},"size":35327024},"label":"20261220-152545F","lsn":{"start":"0/3000D50","stop":"0/39B3368"},"prior":null,"reference":null,"timestamp":{"start":1797780345,"stop":1797780346},"type":"full"},{"archive":{"start":"000000010000000000000008","stop":"000000010000000000000008"},"backrest":{"format":5,"version":"2.60.1"},"database":{"id":1,"repo-key":1},"error":false,"info":{"delta":16335106,"repository":{"delta":1502576,"size":4625904},"size":43658288},"label":"20261220-152545F_20261221-063311I","lsn":{"start":"0/8000028","stop":"0/8000120"},"prior":"20261220-152545F","reference":["20261220-152545F"],"timestamp":{"start":1797834791,"stop":1797834794},"type":"incr"}],"cipher":"aes-256-cbc","db":[{"id":1,"repo-key":1,"system-id":7721407765458264107,"version":"18"}],"name":"main","repo":[{"cipher":"aes-256-cbc","key":1,"status":{"code":0,"message":"ok"}}],"status":{"code":0,"lock":{"backup":{"held":false},"restore":{"held":false}},"message":"ok"}}]'
if repository_ok "$info"; then pass "an answer with every status ok: the repository is up"; else fail "an ok answer is not up"; fi
missing_repo='[{"archive":[],"backup":[],"cipher":"aes-256-cbc","db":[],"name":"main","repo":[{"cipher":"aes-256-cbc","key":1,"status":{"code":99,"message":"[PathOpenError] unable to list file info for path"}}],"status":{"code":99,"lock":{"backup":{"held":false}},"message":"other"}}]'
if repository_ok "$missing_repo"; then fail "an answer with an error is up"; else pass "an answer with an error code: the repository is down"; fi
if repository_ok ""; then fail "no answer is up"; else pass "no answer: the repository is down"; fi
metrics="$(backup_metrics "$info" 1 1797000000 "1797851250|1797851000|3")"
value() { grep -E "^$1 " <<< "$metrics" | cut -d' ' -f2; }
expect "the repository is up" 1 "$(value mlbpp_backup_repository_up)"
expect "the last full backup's end" 1797780346 "$(value 'mlbpp_backup_last_success_timestamp_seconds\{type="full"\}')"
expect "the last incremental backup's end" 1797834794 "$(value 'mlbpp_backup_last_success_timestamp_seconds\{type="incr"\}')"
expect "no differential backup yet" 0 "$(value 'mlbpp_backup_last_success_timestamp_seconds\{type="diff"\}')"
expect "the backups counted" 2 "$(value mlbpp_backup_count)"
expect "the last failure kept" 1797000000 "$(value mlbpp_backup_last_failure_timestamp_seconds)"
expect "the last WAL segment archived" 1797851250 "$(value mlbpp_wal_archive_last_archived_timestamp_seconds)"
expect "the last WAL archiving failure" 1797851000 "$(value mlbpp_wal_archive_last_failed_timestamp_seconds)"
expect "the WAL archiving failures" 3 "$(value mlbpp_wal_archive_failed_total)"
checked="$(value mlbpp_backup_checked_timestamp_seconds)"
if [ $(($(date -u +%s) - checked)) -le 5 ]; then pass "the check's time is now"; else fail "the check's time is $checked"; fi
# As the scheduler calls it, under set -euo pipefail: a type of backup
# missing must not stop it.
backup_metrics "$info" 1 0 "" > /dev/null
pass "the metrics are written with no differential backup, under set -e"
metrics="$(backup_metrics "" 0 0 "")"
expect "a repository that does not answer is down" 0 "$(value mlbpp_backup_repository_up)"
expect "its backups are unknown" 0 "$(value 'mlbpp_backup_last_success_timestamp_seconds\{type="full"\}')"
if grep -q mlbpp_wal_archive <<< "$metrics"; then fail "WAL metrics without PostgreSQL's answer"; else pass "no WAL metrics without PostgreSQL's answer"; fi
if grep -vE '^(# (HELP|TYPE) mlbpp_[a-z_]+ .+|mlbpp_[a-z_]+(\{type="(full|diff|incr)"\})? [0-9]+)$' <<< "$metrics"; then fail "lines of another form"; else pass "every line is a Prometheus help, type or sample"; fi

if [ "$failures" -gt 0 ]; then
    echo "[backup-schedule] $failures failed" >&2
    exit 1
fi
echo "[backup-schedule] all passed"
