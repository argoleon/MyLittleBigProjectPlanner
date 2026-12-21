#!/usr/bin/env bash
# Functions of the backup scheduler (backup-scheduler.sh), sourced by it and
# by its tests (deploy/tests/backup-scheduler.sh): the schedule and the
# metrics file, without side effects of their own.
#
# Schedule, every day, in UTC:
#   BACKUP_TIME             full backup on BACKUP_FULL_DAY (1 = Monday …
#                           7 = Sunday), differential the other days
#   + BACKUP_INCR_HOURS     then an incremental one every this many hours
#                           until the next day's (0: none)
# Point-in-time recovery between them relies on WAL archiving.

BACKUP_TIME="${BACKUP_TIME:-02:00}"
BACKUP_FULL_DAY="${BACKUP_FULL_DAY:-7}"
BACKUP_INCR_HOURS="${BACKUP_INCR_HOURS:-6}"

# Exits with a message when a setting is not valid.
validate_schedule() {
    if ! [[ "$BACKUP_TIME" =~ ^([01][0-9]|2[0-3]):[0-5][0-9]$ ]]; then
        echo "BACKUP_TIME must be HH:MM (UTC), got '$BACKUP_TIME'" >&2
        return 1
    fi
    if ! [[ "$BACKUP_FULL_DAY" =~ ^[1-7]$ ]]; then
        echo "BACKUP_FULL_DAY must be 1 (Monday) to 7 (Sunday), got '$BACKUP_FULL_DAY'" >&2
        return 1
    fi
    if ! [[ "$BACKUP_INCR_HOURS" =~ ^(0|1|2|3|4|6|8|12)$ ]]; then
        echo "BACKUP_INCR_HOURS must divide a day: 0 (none), 1, 2, 3, 4, 6, 8 or 12, got '$BACKUP_INCR_HOURS'" >&2
        return 1
    fi
}

# next_backup NOW: "EPOCH TYPE" of the first backup due after NOW (epoch
# seconds, UTC).
next_backup() {
    local now="$1" day start at type step slots k
    if [ "$BACKUP_INCR_HOURS" -gt 0 ]; then
        step=$((BACKUP_INCR_HOURS * 3600))
        slots=$((24 / BACKUP_INCR_HOURS))
    else
        step=86400
        slots=1
    fi
    # The previous day's incremental backups run past midnight.
    for day in -1 0 1; do
        start=$(date -u -d "@$((now + day * 86400))" +%F)
        start=$(date -u -d "$start $BACKUP_TIME" +%s)
        for ((k = 0; k < slots; k++)); do
            at=$((start + k * step))
            if [ "$at" -gt "$now" ]; then
                if [ "$k" -gt 0 ]; then
                    type="incr"
                elif [ "$(date -u -d "@$at" +%u)" = "$BACKUP_FULL_DAY" ]; then
                    type="full"
                else
                    type="diff"
                fi
                echo "$at $type"
                return 0
            fi
        done
    done
    return 1
}

# backup_metrics INFO_JSON REPOSITORY_UP LAST_FAILURE ARCHIVER: the
# Prometheus text of the backups, from:
#   INFO_JSON      `pgbackrest info --output=json` (empty if it failed)
#   REPOSITORY_UP  1 when the repository answered, 0 otherwise
#   LAST_FAILURE   epoch of the last failed backup, 0 if none
#   ARCHIVER       "last_archived|last_failed|failed_count" from
#                  pg_stat_archiver (epochs, 0 when none), empty if unknown
backup_metrics() {
    local info="$1" up="$2" failure="$3" archiver="$4" now type stop
    now=$(date -u +%s)
    echo "# HELP mlbpp_backup_repository_up 1 when the pgBackRest repository answers and its stanza is valid."
    echo "# TYPE mlbpp_backup_repository_up gauge"
    echo "mlbpp_backup_repository_up $up"
    echo "# HELP mlbpp_backup_checked_timestamp_seconds When the scheduler last checked the repository."
    echo "# TYPE mlbpp_backup_checked_timestamp_seconds gauge"
    echo "mlbpp_backup_checked_timestamp_seconds $now"
    echo "# HELP mlbpp_backup_last_failure_timestamp_seconds When a scheduled backup last failed (0: never)."
    echo "# TYPE mlbpp_backup_last_failure_timestamp_seconds gauge"
    echo "mlbpp_backup_last_failure_timestamp_seconds $failure"
    echo "# HELP mlbpp_backup_last_success_timestamp_seconds When the newest backup of each type in the repository ended."
    echo "# TYPE mlbpp_backup_last_success_timestamp_seconds gauge"
    for type in full diff incr; do
        stop=$(last_stop "$info" "$type")
        echo "mlbpp_backup_last_success_timestamp_seconds{type=\"$type\"} ${stop:-0}"
    done
    echo "# HELP mlbpp_backup_count Backups in the repository."
    echo "# TYPE mlbpp_backup_count gauge"
    echo "mlbpp_backup_count $(grep -o '"label":' <<< "$info" | wc -l || true)"
    if [ -n "$archiver" ]; then
        local archived failed count
        IFS='|' read -r archived failed count <<< "$archiver"
        echo "# HELP mlbpp_wal_archive_last_archived_timestamp_seconds When PostgreSQL last archived a WAL segment (0: never)."
        echo "# TYPE mlbpp_wal_archive_last_archived_timestamp_seconds gauge"
        echo "mlbpp_wal_archive_last_archived_timestamp_seconds ${archived:-0}"
        echo "# HELP mlbpp_wal_archive_last_failed_timestamp_seconds When archiving a WAL segment last failed (0: never)."
        echo "# TYPE mlbpp_wal_archive_last_failed_timestamp_seconds gauge"
        echo "mlbpp_wal_archive_last_failed_timestamp_seconds ${failed:-0}"
        echo "# HELP mlbpp_wal_archive_failed_total WAL segments PostgreSQL failed to archive since its statistics were reset."
        echo "# TYPE mlbpp_wal_archive_failed_total counter"
        echo "mlbpp_wal_archive_failed_total ${count:-0}"
    fi
}

# last_stop INFO_JSON TYPE: when the newest backup of TYPE ended (epoch), if any.
# pgBackRest's JSON lists each backup on one object with "timestamp":
# {"start":…,"stop":…} and "type"; backups come oldest first.
last_stop() {
    local info="$1" type="$2"
    grep -o '"timestamp":{"start":[0-9]*,"stop":[0-9]*},"type":"'"$type"'"' <<< "$info" \
        | tail -n 1 | sed -E 's/.*"stop":([0-9]+).*/\1/' || true
}

# repository_ok INFO_JSON: the stanza and its repository answered "ok"
# (every status code 0).
repository_ok() {
    local codes
    codes=$(grep -o '"status":{"code":[0-9]*' <<< "$1" | sed 's/.*://')
    [ -n "$codes" ] && ! grep -qv '^0$' <<< "$codes"
}
