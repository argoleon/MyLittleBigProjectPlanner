#!/usr/bin/env bash
# Load test (L17-US01) against the local production stack, run by
# `just load-test`:
#
# 1. the volume dataset, written once into the stack's database by `seed`
#    (backend/crates/loadtest), from the backend network, with the stack's
#    own database credentials; its manifest (tokens, keys, ids) is kept;
# 2. the Goose scenarios (`load`), from the edge network through Traefik
#    and nginx, as the members' browsers and scripts would.
#
# load.sh SCALE USERS RATE RUN_TIME
#   SCALE     ci (a few hundred tickets, CI) or full (§19: 1,000 members,
#             300,000 tickets, 500 resources)
#   USERS     members simulated at once
#   RATE      members started per second
#   RUN_TIME  how long they work once all started, such as 90s or 10m
#
# LOADTEST_THINK_TIME=MIN-MAX (seconds, 5-15 by default): how long a
# member waits between two requests.
#
# The report, in deploy/build/loadtest/: report-SCALE.md (the verdict
# against §19), report-SCALE.html (Goose's). Exit status 1 when a target is
# missed.
source "$(dirname "$0")/lib.sh"

scale="${1:?scale: ci or full}"
users="${2:?users}"
rate="${3:?rate}"
run_time="${4:?run time}"
out=deploy/build/loadtest
manifest="manifest-$scale.json"
image=mlbpp-local/loadtest:local
user="${DEV_UID:-$(id -u)}:${DEV_GID:-$(id -g)}"
mkdir -p "$out"

section "dataset ($scale)"
if [ -f "$out/$manifest" ]; then
    pass "kept from an earlier run: $out/$manifest (delete it after resetting the stack)"
else
    docker run --rm --network mlbpp_backend --user "$user" \
        -v "$PWD/deploy/secrets:/secrets:ro" -v "$PWD/$out:/work" \
        -e LOADTEST_OWNER_URL_FILE=/secrets/database_migration_url \
        -e LOADTEST_APP_URL_FILE=/secrets/database_url \
        "$image" seed --scale "$scale" --tenant default --out "/work/$manifest" \
        || fail "the dataset could not be written"
    pass "written: $out/$manifest"
fi

section "scenarios: $users members, $rate started a second, then $run_time"
status=0
docker run --rm --network mlbpp_edge --user "$user" -v "$PWD/$out:/work" \
    -e "LOADTEST_MANIFEST=/work/$manifest" \
    -e LOADTEST_BASE_URL=https://localhost \
    -e LOADTEST_CONNECT_TO=traefik:443 \
    -e LOADTEST_INSECURE=1 \
    -e "LOADTEST_SUMMARY=/work/report-$scale.md" \
    -e "LOADTEST_THINK_TIME=${LOADTEST_THINK_TIME:-}" \
    "$image" load --users "$users" --increase-rate "$rate" --run-time "$run_time" \
    --report-file "/work/report-$scale.html" --quiet \
    || status=$?
if [ -f "$out/report-$scale.md" ] && [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    cat "$out/report-$scale.md" >> "$GITHUB_STEP_SUMMARY"
fi
[ "$status" -eq 0 ] || fail "load test: see $out/report-$scale.md"
pass "every target of §19 met: $out/report-$scale.md"
