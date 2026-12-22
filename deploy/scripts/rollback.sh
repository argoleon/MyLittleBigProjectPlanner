#!/usr/bin/env bash
# Goes back to the version deployed before the last deploy/scripts/upgrade.sh
# on this machine (L17-US07), as "Going back to the previous version" in
# docs/en/operations/upgrades.md: its deployment files and images, and the
# database and files restored to the restore point that upgrade.sh noted
# after its backup. What was written since that point is LOST.
#
#   deploy/scripts/rollback.sh --yes
#
# Run it from the installation folder. docker compose reads COMPOSE_FILE
# (default deploy/compose.yaml) and COMPOSE_PROFILES. Prints the time it
# took: the rollback rehearsed on the acceptance environment is timed so.
#
# The script is read whole before it runs (main): the checkout replaces it.
set -euo pipefail

main() {
    if [ "${1:-}" != "--yes" ] || [ $# -ne 1 ]; then
        sed -n '2,14p' "$0" >&2
        exit 2
    fi
    export COMPOSE_FILE="${COMPOSE_FILE:-deploy/compose.yaml}"
    local env_file=deploy/.env log=deploy/deployments.log
    local started
    started=$(date -u +%s)
    step() { echo "[rollback $(($(date -u +%s) - started))s] $*"; }

    [ -f "$env_file" ] || fail "no $env_file: run this from the installation folder"
    [ -f "$log" ] || fail "no $log: no version was deployed here by deploy/scripts/upgrade.sh"
    git diff --quiet HEAD -- || fail "files of the repository were changed here (git status)"
    local current
    current=$(sed -n 's/^MLBPP_VERSION=//p' "$env_file" | tail -n 1)

    # The last deployment, which must be the one running.
    local deployed previous restore_point
    IFS=$'\t' read -r _ previous deployed restore_point < <(tail -n 1 "$log")
    [ "$deployed" = "$current" ] || fail "the last deployment of $log is $deployed, but $current runs"
    [ "$previous" != "-" ] && [ "$restore_point" != "-" ] \
        || fail "$current was not deployed over a running version with a backup (first installation or rollback): nothing to go back to"

    step "back from $current to $previous, data restored to $restore_point"
    git -c advice.detachedHead=false checkout --quiet "refs/tags/$previous"
    sed -i "s/^MLBPP_VERSION=.*/MLBPP_VERSION=$previous/" "$env_file"
    step "pulling the images of $previous"
    docker compose pull --quiet
    # The restore of $previous: it stops the stack, restores, starts it again
    # with the images of $previous, then takes a full backup.
    deploy/scripts/restore.sh --target "$restore_point" --yes
    printf '%s\t%s\t%s\t%s\n' "$(date -u '+%Y-%m-%dT%H:%M:%SZ')" "$current" "$previous" "-" >> "$log"
    step "$previous runs again, data as of $restore_point"
}

fail() {
    echo "rollback: $*" >&2
    exit 1
}

main "$@"
