#!/usr/bin/env bash
# Restores the stack from its backups (L17-US05): the database from the
# pgBackRest repository, to the latest transaction archived or to a point in
# time, and the files from the files-backup volume; then checks that every
# file the database names is there, removes the files it does not know, and
# starts the stack again. Prints the time it took.
#
#   deploy/scripts/restore.sh [--target 'YYYY-MM-DD HH:MM:SS+00'] [--no-backup] --yes
#
# Run from the repository root, on the machine of the stack or a new one
# with the same deploy/secrets/ (pgbackrest_cipher_pass above all) and
# deploy/.env, and the pgbackrest-repo and files-backup volumes (copied, or
# reached on their storage). It REPLACES the data of the postgres-data and
# seaweedfs-data volumes. docker compose reads COMPOSE_FILE (default
# deploy/compose.yaml). Procedure: docs/en/operations/backup-and-restore.md.
#
#   --target     restore to this time (PostgreSQL timestamp, UTC); default:
#                the latest transaction in the archived WAL
#   --no-backup  skip the full backup taken once restored (a drill)
set -euo pipefail

export COMPOSE_FILE="${COMPOSE_FILE:-deploy/compose.yaml}"
target=""
backup_after=true
confirmed=false
while [ $# -gt 0 ]; do
    case "$1" in
        --target)
            target="${2:?--target needs a time}"
            shift 2
            ;;
        --no-backup)
            backup_after=false
            shift
            ;;
        --yes)
            confirmed=true
            shift
            ;;
        *)
            sed -n '2,20p' "$0" >&2
            exit 2
            ;;
    esac
done

started=$(date -u +%s)
step() { echo "[restore $(($(date -u +%s) - started))s] $*"; }
compose() { docker compose "$@"; }
# pgBackRest in a one-off container of the postgres image, its secrets read.
pgbackrest_run() {
    compose run --rm --no-deps -T --user postgres --entrypoint with-backup-secrets.sh postgres pgbackrest --stanza=main "$@"
}

step "backups available"
pgbackrest_run info
if ! compose run --rm --no-deps -T --entrypoint sh files-backup -c 'test -d /data/mirror'; then
    echo "restore: the files-backup volume holds no copy of the files (/data/mirror)" >&2
    exit 1
fi
if [ "$confirmed" != true ]; then
    echo "restore: this replaces the database and the files of the stack${target:+ with their state at $target}; run again with --yes" >&2
    exit 2
fi

step "stopping the stack"
compose stop api worker mcp web files-backup backup storage-check 2> /dev/null || true
compose stop postgres seaweedfs

step "restoring the database${target:+ to $target}"
restore_options=(--delta)
if [ -n "$target" ]; then
    restore_options+=(--type=time "--target=$target" --target-action=promote)
fi
compose rm -f postgres > /dev/null
compose run --rm --no-deps -T --user root --entrypoint sh postgres -c \
    'install -d -o postgres -g postgres -m 0700 /var/lib/postgresql/18/docker'
pgbackrest_run "${restore_options[@]}" restore
compose up -d --wait --no-deps postgres
step "replaying the archived WAL"
until [ "$(compose exec -T postgres psql -U postgres -d postgres -Atc 'SELECT pg_is_in_recovery()')" = f ]; do
    sleep 2
done
step "database restored to $(compose exec -T postgres psql -U postgres -d mlbpp -Atc \
    "SELECT coalesce(max(created_at)::text, 'no ticket') FROM issue") (newest ticket)"

step "restoring the files"
compose rm -f seaweedfs > /dev/null
# The project's name is the first of the configuration.
project=$(compose config --format json | grep -m 1 -o '"name": *"[^"]*"' | sed 's/.*"\([^"]*\)"$/\1/')
docker volume rm "${project}_seaweedfs-data" > /dev/null
compose up -d --wait --no-deps seaweedfs
# Every object the backup holds, deleted ones kept included: those the
# database does not know are removed below.
# shellcheck disable=SC2016 # expanded in the container
compose run --rm --no-deps -T --entrypoint sh files-backup -c '
    set -e
    copy() { weed filer.copy -c 16 "$1" http://seaweedfs-private:8888/buckets/ > /dev/null; }
    for bucket in /data/mirror/*; do
        [ "$(basename "$bucket")" = mlbpp-backup-canary ] || copy "$bucket"
    done
    for day in /data/deleted/*; do
        for bucket in "$day"/*; do
            [ -d "$bucket" ] && copy "$bucket"
        done
    done
    echo "$(find /data/mirror /data/deleted -type f | grep -vc /mlbpp-backup-canary/) objects copied back"'

step "checking the files the database names, removing the others"
compose run --rm --no-deps -T storage-check storage-check --delete-orphans

step "starting the stack"
compose up -d --wait
elapsed=$(($(date -u +%s) - started))
step "restored in ${elapsed}s"

if [ "$backup_after" = true ]; then
    step "full backup of the restored database (not counted)"
    compose exec -T backup with-backup-secrets.sh pgbackrest --stanza=main --type=full backup
fi
echo "RESTORE_SECONDS=$elapsed"
