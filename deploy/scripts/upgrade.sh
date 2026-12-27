#!/usr/bin/env bash
# Deploys a version on this machine (L17-US07): the procedure of
# docs/en/operations/upgrades.md, step by step.
#
#   deploy/scripts/upgrade.sh VERSION
#
# VERSION is a release (vX.Y.Z) or a release candidate (vX.Y.Z-rc.N, for the
# acceptance environment). Run it from the installation folder, a clone of
# the repository with its deploy/.env and deploy/secrets/. docker compose
# reads COMPOSE_FILE (default deploy/compose.yaml) and COMPOSE_PROFILES.
#
# 1. When the stack runs, a full backup, and the time after it: the restore
#    point that deploy/scripts/rollback.sh goes back to. Each deployment is
#    a line of deploy/deployments.log (time, from, to, restore point).
# 2. The deployment files of VERSION (git checkout of its tag), its images
#    (MLBPP_VERSION in deploy/.env), the secrets it adds.
# 3. Pull and start; `up --wait` fails unless every service is healthy and
#    the migrations ran.
#
# The script is read whole before it runs (main): the checkout replaces it.
set -euo pipefail

main() {
    if [ $# -ne 1 ] || ! [[ "$1" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-rc\.[0-9]+)?$ ]]; then
        sed -n '2,19p' "$0" >&2
        exit 2
    fi
    local version="$1"
    export COMPOSE_FILE="${COMPOSE_FILE:-deploy/compose.yaml}"
    local env_file=deploy/.env log=deploy/deployments.log
    local started
    started=$(date -u +%s)
    step() { echo "[upgrade $(($(date -u +%s) - started))s] $*"; }

    [ -f "$env_file" ] || fail "no $env_file: run this from the installation folder (docs/en/operations/installation.md)"
    git diff --quiet HEAD -- || fail "files of the repository were changed here (git status): settings belong in $env_file and deploy/secrets/ only"

    step "fetching the tags"
    git fetch --quiet --tags origin
    git rev-parse --quiet --verify "refs/tags/$version^{commit}" > /dev/null || fail "no tag $version"

    local current
    current=$(sed -n 's/^MLBPP_VERSION=//p' "$env_file" | tail -n 1)
    [ "$current" != "$version" ] || fail "$version is already deployed here"

    local restore_point=""
    if [ -n "$(docker compose ps --quiet --status running api)" ]; then
        step "full backup of ${current:-the running version}"
        docker compose exec -T backup with-backup-secrets.sh pgbackrest --stanza=main --type=full backup
        restore_point=$(date -u '+%Y-%m-%d %H:%M:%S+00')
        step "restore point: $restore_point"
    else
        step "the stack is not running: first installation, no backup to take"
    fi
    printf '%s\t%s\t%s\t%s\n' "$(date -u '+%Y-%m-%dT%H:%M:%SZ')" "${current:--}" "$version" "${restore_point:--}" >> "$log"

    step "deployment files of $version"
    git -c advice.detachedHead=false checkout --quiet "refs/tags/$version"
    if grep -q '^MLBPP_VERSION=' "$env_file"; then
        sed -i "s/^MLBPP_VERSION=.*/MLBPP_VERSION=$version/" "$env_file"
    else
        printf 'MLBPP_VERSION=%s\n' "$version" >> "$env_file"
    fi
    deploy/scripts/generate-secrets.sh

    step "pulling the images of $version"
    docker compose pull --quiet
    step "starting $version"
    if ! docker compose up -d --wait; then
        docker compose ps --all >&2
        echo "upgrade: $version did not start (docker compose logs migrate api)." >&2
        if [ -n "$restore_point" ]; then
            echo "Back to $current: deploy/scripts/rollback.sh --yes (restores $restore_point)" >&2
        fi
        exit 1
    fi
    step "$version deployed"
}

fail() {
    echo "upgrade: $*" >&2
    exit 1
}

main "$@"
