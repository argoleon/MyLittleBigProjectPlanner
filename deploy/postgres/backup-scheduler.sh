#!/usr/bin/env bash
# Scheduled pgBackRest backups, run by the `backup` service.
#
# Every day at BACKUP_TIME (HH:MM, UTC): a full backup on BACKUP_FULL_DAY
# (1 = Monday … 7 = Sunday), a differential one the other days; then an
# incremental one every BACKUP_INCR_HOURS hours (see backup-lib.sh).
# Point-in-time recovery between backups relies on WAL archiving, done by
# PostgreSQL itself (archive_command); archive_timeout bounds the data loss.
#
# Every BACKUP_CHECK_SECONDS (default 300), and after each backup, it checks
# the repository and writes the metrics of the backups and of WAL archiving
# to BACKUP_METRICS_DIR (Prometheus text, read by Alloy in the
# "observability" profile): alerts come from them.
#
# The stanza is created on start if needed; a first full backup is taken
# right away when the repository holds none.
#
#   backup-scheduler.sh         run the schedule (the service's command)
#   backup-scheduler.sh check   check the repository and write the metrics once
set -euo pipefail

# Started by `docker compose exec` (a check by hand): through the wrapper
# that reads the secrets, as the service's own process was.
if [ -z "${PGBACKREST_REPO1_CIPHER_PASS:-}" ] && [ -n "${PGBACKREST_REPO1_CIPHER_PASS_FILE:-}" ]; then
    exec with-backup-secrets.sh "$0" "$@"
fi

# shellcheck source=deploy/postgres/backup-lib.sh
source "$(dirname "$0")/backup-lib.sh"

STANZA="${PGBACKREST_STANZA:-main}"
BACKUP_CHECK_SECONDS="${BACKUP_CHECK_SECONDS:-300}"
BACKUP_METRICS_DIR="${BACKUP_METRICS_DIR:-/var/lib/mlbpp-metrics}"
READY_FILE=/tmp/backup-ready
# Survives restarts: when a scheduled backup last failed.
FAILURE_FILE="$BACKUP_METRICS_DIR/postgres-backup.last-failure"

log() { echo "backup-scheduler: $*"; }

archiver_stats() {
    psql -h /var/run/postgresql -U postgres -d postgres -Atc "
        SELECT coalesce(extract(epoch FROM last_archived_time)::bigint, 0) || '|'
            || coalesce(extract(epoch FROM last_failed_time)::bigint, 0) || '|' || failed_count
        FROM pg_stat_archiver" 2> /dev/null || true
}

# Checks the repository, writes the metrics; healthy while the repository
# answers and the last scheduled backup did not fail.
check() {
    local info up=0 failure=0
    if info=$(pgbackrest --stanza="$STANZA" info --output=json 2> /dev/null) && repository_ok "$info"; then
        up=1
    else
        log "the repository does not answer: $(pgbackrest --stanza="$STANZA" info 2>&1 | tail -n 1)" >&2
        info=""
    fi
    [ -f "$FAILURE_FILE" ] && failure=$(< "$FAILURE_FILE")
    mkdir -p "$BACKUP_METRICS_DIR"
    backup_metrics "$info" "$up" "$failure" "$(archiver_stats)" > "$BACKUP_METRICS_DIR/.postgres-backup.prom"
    mv "$BACKUP_METRICS_DIR/.postgres-backup.prom" "$BACKUP_METRICS_DIR/postgres-backup.prom"
    if [ "$up" = 1 ] && ! [ -f "$BACKUP_METRICS_DIR/postgres-backup.failed" ]; then
        touch "$READY_FILE"
    else
        rm -f "$READY_FILE"
    fi
}

backup() {
    local type="$1"
    log "starting $type backup"
    if pgbackrest --stanza="$STANZA" --type="$type" backup; then
        pgbackrest --stanza="$STANZA" expire || log "expire failed"
        rm -f "$BACKUP_METRICS_DIR/postgres-backup.failed"
        log "$type backup done"
    else
        date -u +%s > "$FAILURE_FILE"
        touch "$BACKUP_METRICS_DIR/postgres-backup.failed"
        log "$type backup FAILED" >&2
    fi
    check
}

validate_schedule
if [ "${1:-}" = check ]; then
    check
    exit 0
fi

until pg_isready -q -h /var/run/postgresql; do
    log "waiting for PostgreSQL"
    sleep 2
done

mkdir -p "$BACKUP_METRICS_DIR"
pgbackrest --stanza="$STANZA" stanza-create
pgbackrest --stanza="$STANZA" check
if ! pgbackrest --stanza="$STANZA" info --output=json | grep -q '"label"'; then
    log "no backup yet: taking a first full backup"
    backup full
else
    check
fi
log "ready; every day at $BACKUP_TIME UTC (full on day $BACKUP_FULL_DAY, differential otherwise), incremental every ${BACKUP_INCR_HOURS} h (0: none)"

read -r next_at next_type <<< "$(next_backup "$(date -u +%s)")"
log "next: $next_type backup at $(date -u -d "@$next_at" '+%F %H:%M') UTC"
while true; do
    now=$(date -u +%s)
    if [ "$now" -ge "$next_at" ]; then
        backup "$next_type"
        read -r next_at next_type <<< "$(next_backup "$(date -u +%s)")"
        log "next: $next_type backup at $(date -u -d "@$next_at" '+%F %H:%M') UTC"
        continue
    fi
    wait_for=$((next_at - now))
    [ "$wait_for" -gt "$BACKUP_CHECK_SECONDS" ] && wait_for="$BACKUP_CHECK_SECONDS"
    sleep "$wait_for"
    [ "$(date -u +%s)" -lt "$next_at" ] && check
done
