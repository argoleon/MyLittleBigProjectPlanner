#!/bin/sh
# Continuous backup of the files (L17-US05), run by the `files-backup`
# service in SeaweedFS's own image (BusyBox).
#
# - `weed filer.backup` copies every object of the storage's buckets into
#   the `files-backup` volume (/data/mirror) as soon as it is written,
#   resuming where it stopped after a restart. Deletions are not copied.
# - Once a day, at BACKUP_TIME (UTC), an object no longer in the storage is
#   moved to /data/deleted/<date>/, and the days older than
#   FILES_BACKUP_RETENTION_DAYS are deleted: a restore to any point of the
#   database's backups finds its files, and an erased file leaves the
#   backups with them (specification §14).
#   The archives of whole organizations (L18-US01) and the parts of
#   unfinished uploads are not set aside: once deleted from the storage, they
#   leave the backup.
# - Every FILES_BACKUP_CHECK_SECONDS, a canary object is written to the
#   storage and must reach the mirror: the metrics (FILES_BACKUP_METRICS_DIR,
#   Prometheus text) say when it last did, for the alerts.
#
#   files-backup.sh          run (the service's command)
#   files-backup.sh prune    move the deleted objects and expire them now
set -eu

FILER="${FILES_BACKUP_FILER:-seaweedfs-private:8888}"
FILER_GRPC="${FILES_BACKUP_FILER_GRPC:-seaweedfs-private:18888}"
RETENTION_DAYS="${FILES_BACKUP_RETENTION_DAYS:-35}"
CHECK_SECONDS="${FILES_BACKUP_CHECK_SECONDS:-300}"
# Entries per request when listing the storage.
LIST_PAGE="${FILES_BACKUP_LIST_PAGE:-1000}"
BACKUP_TIME="${BACKUP_TIME:-02:00}"
METRICS_DIR="${FILES_BACKUP_METRICS_DIR:-/metrics}"
MIRROR=/data/mirror
DELETED=/data/deleted
STATE=/data/state
# The mirror holds the filer's /buckets: /data/mirror/<bucket>/<key>.
SOURCE=/buckets
CANARY=mlbpp-backup-canary/canary

log() { echo "files-backup: $*"; }

# Root at start only: give the volumes to the seaweed user, then drop to it.
if [ "$(id -u)" = 0 ]; then
    mkdir -p "$METRICS_DIR"
    chown -R seaweed:seaweed /data
    # Shared with the `backup` service (another user): both write there.
    chmod 1777 "$METRICS_DIR"
    exec su-exec seaweed "$0" "$@"
fi
mkdir -p "$MIRROR" "$DELETED" "$STATE"

# --- Daily: deleted objects kept RETENTION_DAYS, then removed ---------------

# Names of the files directly under the filer's directory $1, sorted, in
# $STATE/source.list; the status: 0 listed, 1 the directory is gone, 2 the
# filer did not answer. (BusyBox sh has no local variables: names of its own.)
list_source() {
    listed_dir="$1"
    last=""
    : > "$STATE/source.list"
    while true; do
        if ! page=$(wget -q -O- --header "Accept: application/json" \
            "http://$FILER$listed_dir/?limit=$LIST_PAGE&lastFileName=$last" 2> "$STATE/wget.err"); then
            grep -q "404" "$STATE/wget.err" && return 1
            return 2
        fi
        names=$(printf '%s' "$page" | grep -o '"FullPath":"[^"]*"' | sed -e 's/^"FullPath":"//' -e 's/"$//' -e 's|.*/||')
        [ -z "$names" ] && break
        printf '%s\n' "$names" >> "$STATE/source.list"
        last=$(printf '%s\n' "$names" | tail -n 1)
        printf '%s' "$page" | grep -q '"ShouldDisplayLoadMore":true' || break
    done
    sort -o "$STATE/source.list" "$STATE/source.list"
}

prune() {
    today=$(date -u +%F)
    moved=0
    rm -f "$STATE/moved"
    find "$MIRROR" -type d | while read -r local_dir; do
        dir="${local_dir#"$MIRROR"}"
        [ -z "$dir" ] && continue
        source_dir="$SOURCE$dir"
        find "$local_dir" -maxdepth 1 -type f -exec basename {} \; | sort > "$STATE/mirror.list"
        [ -s "$STATE/mirror.list" ] || continue
        status=0
        list_source "$source_dir" || status=$?
        case "$status" in
            0) comm -23 "$STATE/mirror.list" "$STATE/source.list" > "$STATE/gone.list" ;;
            1) cp "$STATE/mirror.list" "$STATE/gone.list" ;;
            *)
                log "the filer did not list $source_dir: prune stopped" >&2
                return 1
                ;;
        esac
        case "$dir/" in
            */tenant-exports/* | */.uploads/*)
                while read -r name; do
                    rm -f "${local_dir:?}/${name:?}"
                done < "$STATE/gone.list"
                continue
                ;;
        esac
        while read -r name; do
            mkdir -p "$DELETED/$today$dir"
            mv "$local_dir/$name" "$DELETED/$today$dir/$name"
            moved=$((moved + 1))
            echo "$moved" > "$STATE/moved"
        done < "$STATE/gone.list"
    done || return 1
    find "$MIRROR" -mindepth 1 -type d -empty -delete
    # Days of deletions past the retention.
    limit=$(date -u -d "@$(($(date -u +%s) - RETENTION_DAYS * 86400))" +%F)
    for day in "$DELETED"/*; do
        [ -d "$day" ] || continue
        if [ "$(basename "$day" | tr -d -)" -lt "$(echo "$limit" | tr -d -)" ]; then
            rm -rf "$day"
            log "deleted objects of $(basename "$day") expired"
        fi
    done
    log "prune done: $(cat "$STATE/moved" 2> /dev/null || echo 0) objects deleted from the storage set aside"
    rm -f "$STATE/moved"
    date -u +%s > "$STATE/pruned"
}

# --- Canary and metrics -------------------------------------------------------

canary() {
    value=$(date -u +%s)
    printf -- '--mlbppcanary\r\nContent-Disposition: form-data; name="file"; filename="canary"\r\nContent-Type: text/plain\r\n\r\n%s\r\n--mlbppcanary--\r\n' "$value" > "$STATE/canary.body"
    if ! wget -q -O /dev/null --header "Content-Type: multipart/form-data; boundary=mlbppcanary" \
        --post-file="$STATE/canary.body" "http://$FILER$SOURCE/$CANARY" 2> /dev/null; then
        log "the storage refused the canary" >&2
        return 1
    fi
    for _ in $(seq 1 60); do
        if [ "$(cat "$MIRROR/$CANARY" 2> /dev/null)" = "$value" ]; then
            echo "$value" > "$STATE/verified"
            # Changes are copied in order: everything before it is there.
            touch "$STATE/caught-up"
            return 0
        fi
        sleep 2
    done
    log "the canary written at $value did not reach the backup in 120 s" >&2
    return 1
}

write_metrics() {
    up="$1"
    {
        echo "# HELP mlbpp_files_backup_up 1 while the copy of the storage to the backup runs."
        echo "# TYPE mlbpp_files_backup_up gauge"
        echo "mlbpp_files_backup_up $up"
        echo "# HELP mlbpp_files_backup_checked_timestamp_seconds When the file backup was last checked."
        echo "# TYPE mlbpp_files_backup_checked_timestamp_seconds gauge"
        echo "mlbpp_files_backup_checked_timestamp_seconds $(date -u +%s)"
        echo "# HELP mlbpp_files_backup_verified_timestamp_seconds When an object written to the storage last reached the backup (0: never)."
        echo "# TYPE mlbpp_files_backup_verified_timestamp_seconds gauge"
        echo "mlbpp_files_backup_verified_timestamp_seconds $(cat "$STATE/verified" 2> /dev/null || echo 0)"
        echo "# HELP mlbpp_files_backup_pruned_timestamp_seconds When the deleted objects were last set aside and expired (0: never)."
        echo "# TYPE mlbpp_files_backup_pruned_timestamp_seconds gauge"
        echo "mlbpp_files_backup_pruned_timestamp_seconds $(cat "$STATE/pruned" 2> /dev/null || echo 0)"
        echo "# HELP mlbpp_files_backup_files Objects in the backup, deleted ones kept included."
        echo "# TYPE mlbpp_files_backup_files gauge"
        echo "mlbpp_files_backup_files $(find /data/mirror /data/deleted -type f | wc -l)"
    } > "$METRICS_DIR/.files-backup.prom"
    mv "$METRICS_DIR/.files-backup.prom" "$METRICS_DIR/files-backup.prom"
}

if [ "${1:-}" = prune ]; then
    prune
    exit 0
fi

# filer.backup reads replication.toml from its working directory.
mkdir -p /tmp/files-backup
cat > /tmp/files-backup/replication.toml << EOF
[source.filer]
enabled = true
grpcAddress = "$FILER_GRPC"
directory = "$SOURCE"

[sink.local]
enabled = true
directory = "$MIRROR"
is_incremental = false
EOF
cd /tmp/files-backup

# Objects written through the S3 API have mode 0: the copy creates them so,
# then cannot write them again (a replay after a restore), and waits on
# that change forever. Its user gets read and write back on them.
let_copy_rewrite() {
    find "$MIRROR" -type f ! -perm -u=rw -exec chmod u+rw {} + 2> /dev/null || true
}

pid=""
start_copy() {
    # A new backup volume replays the storage's history from its start; then
    # the copy resumes from the checkpoint the filer keeps for it.
    since=""
    [ -f "$STATE/caught-up" ] || since="-timeAgo=876000h"
    # shellcheck disable=SC2086 # empty or one argument
    weed filer.backup -filer="$FILER" -filerPath="$SOURCE" $since &
    pid=$!
    log "copying the storage's buckets to the backup (pid $pid)"
}

let_copy_rewrite
start_copy
last_prune_day=$(date -u -d "@$(cat "$STATE/pruned" 2> /dev/null || echo 0)" +%F)
while true; do
    if ! kill -0 "$pid" 2> /dev/null; then
        log "the copy stopped: restarting it" >&2
        write_metrics 0
        sleep 10
        start_copy
    fi
    let_copy_rewrite
    canary || true
    # HHMM numbers, after a 1 so that 0200 is not read as octal.
    if [ "1$(date -u +%H%M)" -gt "1$(echo "$BACKUP_TIME" | tr -d :)" ] && [ "$last_prune_day" != "$(date -u +%F)" ]; then
        prune || log "prune FAILED" >&2
        last_prune_day=$(date -u +%F)
    fi
    if kill -0 "$pid" 2> /dev/null; then write_metrics 1; else write_metrics 0; fi
    sleep "$CHECK_SECONDS"
done
