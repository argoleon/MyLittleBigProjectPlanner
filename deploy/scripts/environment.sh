#!/usr/bin/env bash
# Deploys a version on an environment, goes back, or checks it (L17-US07),
# from a workstation: the scripts of deploy/scripts/ run on the environment's
# machine over SSH, the checks reach it from outside, as a browser does.
#
#   deploy/scripts/environment.sh ENV deploy VERSION   upgrade.sh, then check
#   deploy/scripts/environment.sh ENV rollback --yes    rollback.sh, then check
#   deploy/scripts/environment.sh ENV check [VERSION]   the smoke test alone
#
# ENV names deploy/environments/ENV.conf (not committed; example.conf says
# what it holds). VERSION is vX.Y.Z or a release candidate vX.Y.Z-rc.N; check
# defaults to the version the environment says it runs. `just deploy`,
# `just rollback` and `just env-check` call this script.
set -euo pipefail

usage() {
    sed -n '2,13p' "$0" >&2
    exit 2
}

[ $# -ge 2 ] || usage
environment="$1" command="$2"
shift 2
config="deploy/environments/$environment.conf"
[ -f "$config" ] || {
    echo "environment: no $config (copy deploy/environments/example.conf)" >&2
    exit 2
}
MLBPP_SSH="" MLBPP_DIR="" MLBPP_URL="" COMPOSE_PROFILES="" MLBPP_CHECK_INSECURE=""
# shellcheck source=/dev/null
source "$config"
[ -n "$MLBPP_DIR" ] && [ -n "$MLBPP_URL" ] || {
    echo "environment: $config must set MLBPP_DIR and MLBPP_URL" >&2
    exit 2
}
MLBPP_URL="${MLBPP_URL%/}"

failures=0
pass() { echo "  ok    $*"; }
fail() {
    echo "  FAIL  $*" >&2
    failures=$((failures + 1))
}

# on_host COMMAND: runs a shell command in the installation folder of the
# environment's machine (here when MLBPP_SSH is empty), with its profiles.
on_host() {
    local script
    script="cd $(printf %q "$MLBPP_DIR") && export COMPOSE_FILE=\"\${COMPOSE_FILE:-deploy/compose.yaml}\" COMPOSE_PROFILES=$(printf %q "$COMPOSE_PROFILES") && $1"
    if [ -z "$MLBPP_SSH" ]; then
        bash -c "$script"
    else
        ssh -o BatchMode=yes "$MLBPP_SSH" "$script"
    fi
}

# web ARGS…: curl from this workstation to the environment.
web() {
    local insecure=()
    [ -z "$MLBPP_CHECK_INSECURE" ] || insecure=(--insecure)
    curl --silent --show-error --max-time 20 "${insecure[@]}" "$@"
}

check() {
    local version="${1:-}"
    if [ -z "$version" ]; then
        version="$(on_host "sed -n 's/^MLBPP_VERSION=//p' deploy/.env | tail -n 1")"
    fi
    echo "[$environment] check of $version at $MLBPP_URL"

    # Services: every one running and healthy (or without a health check),
    # the one-off ones (migrate) exited 0, the images those of $version.
    local states service state health code image
    states="$(on_host "docker compose ps --all --format '{{.Service}}|{{.State}}|{{.Health}}|{{.ExitCode}}|{{.Image}}'")"
    [ -n "$states" ] || fail "no container"
    local before=$failures
    while IFS='|' read -r service state health code image; do
        [ -n "$service" ] || continue
        if [ "$state" = "exited" ]; then
            [ "$code" = "0" ] || fail "$service exited with code $code"
        elif [ "$state" != "running" ] || { [ -n "$health" ] && [ "$health" != "healthy" ]; }; then
            fail "$service: $state $health"
        fi
        case "$service" in
            api | worker | mcp | web | migrate)
                [[ "$image" == *":$version" ]] || fail "$service runs $image, not $version"
                ;;
        esac
    done <<< "$states"
    [ "$failures" -gt "$before" ] || pass "$(grep -c . <<< "$states") services healthy or done, on the images of $version"

    # The API runs the version: vX.Y.Z-rc.N is built as X.Y.Z (a local
    # stack's version, `local`, says nothing of it).
    local ping
    if ping="$(web --fail "$MLBPP_URL/api/v1/ping")"; then
        if [[ "$version" =~ ^v([0-9]+\.[0-9]+\.[0-9]+) ]]; then
            if grep -q "\"version\":\"${BASH_REMATCH[1]}\"" <<< "$ping"; then pass "the API answers, version ${BASH_REMATCH[1]}"; else fail "the API does not run ${BASH_REMATCH[1]}: $ping"; fi
        else
            pass "the API answers: $ping"
        fi
    else
        fail "the API does not answer at $MLBPP_URL/api/v1/ping (certificate, DNS, Traefik?)"
    fi

    # The application, with its security headers.
    local page
    before=$failures
    page="$(web --include "$MLBPP_URL/workload" || true)"
    grep -q '<app-root>' <<< "$page" || fail "$MLBPP_URL/workload does not serve the application"
    grep -qi '^strict-transport-security: max-age=' <<< "$page" || fail "no Strict-Transport-Security"
    grep -qi "^content-security-policy: default-src 'self'" <<< "$page" || fail "no Content-Security-Policy"
    grep -qi '^x-content-type-options: nosniff' <<< "$page" || fail "no X-Content-Type-Options"
    [ "$failures" -gt "$before" ] || pass "the application is served with its security headers"
    if web --fail --output /dev/null "$MLBPP_URL/portal/"; then pass "the portal is served"; else fail "no portal at /portal/"; fi
    if web --fail --output /dev/null "$MLBPP_URL/api/v1/about"; then pass "the help menu's endpoint answers"; else fail "no /api/v1/about"; fi
    if web --fail --output /dev/null "$MLBPP_URL/api/v1/docs/"; then pass "the API documentation is published"; else fail "no /api/v1/docs/"; fi
    local code_of
    code_of="$(web --output /dev/null --write-out '%{http_code}' "$MLBPP_URL/api/v1/reference-items" || true)"
    if [ "$code_of" = "401" ]; then pass "the API asks for a session (401)"; else fail "/api/v1/reference-items without a session: $code_of"; fi
    # The application answers every unknown path with its page: the health
    # endpoints' own answer must not come through.
    local health
    if health="$(web --fail "$MLBPP_URL/health/live")" && ! grep -q '"status":"ok"' <<< "$health"; then
        pass "the health endpoints are not public"
    else
        fail "/health/live is public, or the site does not answer"
    fi

    # HTTP goes to HTTPS (on the standard ports only: a test stack may use others).
    local host="${MLBPP_URL#https://}"
    if [[ "$host" != *:* ]]; then
        local redirect
        redirect="$(curl --silent --max-time 20 --output /dev/null --write-out '%{http_code} %{redirect_url}' "http://$host/workload" || true)"
        if [[ "$redirect" =~ ^30[178]\ https:// ]]; then pass "http redirects to https"; else fail "http is not redirected to https: $redirect"; fi
    fi

    if [ "$failures" -gt 0 ]; then
        echo "[$environment] $failures check(s) failed" >&2
        exit 1
    fi
    echo "[$environment] $version OK"
}

case "$command" in
    deploy)
        [ $# -eq 1 ] || usage
        version="$1"
        [[ "$version" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-rc\.[0-9]+)?$ ]] || usage
        # The upgrade script of the version deployed, not the running one's.
        on_host "git fetch --quiet --tags origin && script=\$(mktemp) && git show $(printf %q "refs/tags/$version:deploy/scripts/upgrade.sh") > \"\$script\" && { bash \"\$script\" $(printf %q "$version"); status=\$?; rm -f \"\$script\"; exit \$status; }"
        check "$version"
        ;;
    rollback)
        [ "${1:-}" = "--yes" ] || usage
        on_host "deploy/scripts/rollback.sh --yes"
        check
        ;;
    check)
        [ $# -le 1 ] || usage
        check "${1:-}"
        ;;
    *) usage ;;
esac
