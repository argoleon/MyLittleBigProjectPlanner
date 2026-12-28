#!/usr/bin/env bash
# Known vulnerabilities of the production images (grype).
#
#   images-scan.sh own     our images: a critical vulnerability with a fix
#                          available fails (accepted ones: grype.yaml)
#   images-scan.sh stack   the third-party images of compose.yaml: a report,
#                          to choose the versions to update
#
# Needs our images: `just images-build`.
source "$(dirname "$0")/lib.sh"

GRYPE_IMAGE=anchore/grype:v0.124.0
MODE="${1:-own}"

# The vulnerability database, downloaded once for every image of the run.
DATABASE="mlbpp-grype-$$"
cleanup() { docker volume rm -f "$DATABASE" > /dev/null 2>&1 || true; }
trap cleanup EXIT
docker volume create "$DATABASE" > /dev/null

# An old image, known to be vulnerable: a scan that finds nothing in it
# proves nothing about the others.
CONTROL_IMAGE=nginx:1.27.0-alpine

# scan IMAGE [ARG…]: 0, or 2 with --fail-on when something was found; any
# other status is a scan that did not run.
scan() {
    local image="$1"
    shift
    docker run --rm -v /var/run/docker.sock:/var/run/docker.sock:ro -v "$DATABASE:/db" \
        -v "$PWD/deploy/tests/grype.yaml:/grype.yaml:ro" -e GRYPE_DB_CACHE_DIR=/db \
        "$GRYPE_IMAGE" "docker:$image" --config /grype.yaml --quiet "$@"
}

section "the scanner finds what it should"
docker image inspect "$CONTROL_IMAGE" > /dev/null 2>&1 || docker pull --quiet "$CONTROL_IMAGE" > /dev/null
status=0
scan "$CONTROL_IMAGE" --only-fixed --fail-on critical > /dev/null || status=$?
[ "$status" = 2 ] || fail "$CONTROL_IMAGE: critical vulnerabilities expected, got status $status"
pass "$CONTROL_IMAGE is reported"

case "$MODE" in
    own)
        section "no critical vulnerability with a fix in our images"
        for name in api worker mcp web postgres; do
            status=0
            scan "$MLBPP_REGISTRY/mlbpp-$name:$MLBPP_VERSION" --only-fixed --fail-on critical || status=$?
            case "$status" in
                0) pass "$name" ;;
                2) fail "$name: update what is listed above, or accept it in deploy/tests/grype.yaml" ;;
                *) fail "$name: the scan did not run (status $status; its database takes 4 GB)" ;;
            esac
        done
        ;;
    stack)
        section "vulnerabilities of the third-party images"
        sed -nE 's/^ +image: ([^$ ]+)$/\1/p' deploy/compose.yaml | sort -u | while read -r image; do
            docker image inspect "$image" > /dev/null 2>&1 || docker pull --quiet "$image" > /dev/null
            report="$(scan "$image" --output table < /dev/null)" || fail "$image: the scan did not run"
            critical="$(grep -cw Critical <<< "$report" || true)"
            fixable="$(scan "$image" --output table --only-fixed < /dev/null | grep -cw Critical || true)"
            echo "  $image: $critical critical, $fixable with a fix"
        done
        ;;
    *) fail "usage: $0 own|stack" ;;
esac
