#!/usr/bin/env bash
# Tests of deploy/scripts/upgrade.sh, rollback.sh and environment.sh's
# arguments (L17-US07), without a stack: an installation cloned from a small
# repository tagged v1.0.0 and v1.1.0-rc.1, and a fake docker that records
# its calls. The deployment of a real environment is rehearsed on the
# acceptance environment (docs/en/operations/environments.md).
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

failures=0
pass() { echo "  ok    $*"; }
fail() {
    echo "  FAIL  $*" >&2
    failures=$((failures + 1))
}
section() { echo "[upgrade-rollback] $*"; }
git_as() { git -c user.name=test -c user.email=test@example.test "$@"; }

# The fake docker: `compose ps --quiet --status running api` answers when
# $work/running exists; the backup and `up` exit with the code in
# $work/backup-status and $work/up-status.
mkdir -p "$work/bin"
cat > "$work/bin/docker" << 'EOF'
#!/usr/bin/env bash
echo "docker $*" >> "$WORK/calls"
case "$*" in
    "compose ps --quiet --status running api") [ ! -f "$WORK/running" ] || echo 0123456789ab ;;
    "compose exec -T backup "*) exit "$(cat "$WORK/backup-status" 2> /dev/null || echo 0)" ;;
    "compose up -d --wait") exit "$(cat "$WORK/up-status" 2> /dev/null || echo 0)" ;;
esac
exit 0
EOF
chmod +x "$work/bin/docker"
export PATH="$work/bin:$PATH" WORK="$work"

# The repository: the real scripts, a restore.sh and generate-secrets.sh
# that record their arguments.
origin="$work/origin.git"
git init --quiet --bare "$origin"
git init --quiet "$work/source"
mkdir -p "$work/source/deploy/scripts"
cp "$root/deploy/scripts/upgrade.sh" "$root/deploy/scripts/rollback.sh" "$work/source/deploy/scripts/"
# shellcheck disable=SC2016 # expanded when the fake scripts run
printf '#!/usr/bin/env bash\necho "restore.sh $*" >> "$WORK/calls"\n' > "$work/source/deploy/scripts/restore.sh"
# shellcheck disable=SC2016 # expanded when the fake scripts run
printf '#!/usr/bin/env bash\necho "generate-secrets.sh" >> "$WORK/calls"\n' > "$work/source/deploy/scripts/generate-secrets.sh"
chmod +x "$work/source/deploy/scripts/"*.sh
printf 'services: {}\n' > "$work/source/deploy/compose.yaml"
printf '/deploy/.env\n/deploy/deployments.log\n' > "$work/source/.gitignore"
(
    cd "$work/source"
    git add -A && git_as commit --quiet -m "v1.0.0" && git tag v1.0.0
    echo "# 1.1" >> deploy/compose.yaml
    git add -A && git_as commit --quiet -m "v1.1.0" && git tag v1.1.0-rc.1
    git push --quiet --tags "$origin" HEAD:refs/heads/main
)

# install [VERSION]: a fresh installation running VERSION (default v1.0.0).
install() {
    cd "$work"
    rm -rf "$work/install" "$work/calls" "$work/running" "$work/backup-status" "$work/up-status"
    git clone --quiet --no-checkout "$origin" "$work/install"
    cd "$work/install"
    git -c advice.detachedHead=false checkout --quiet "refs/tags/${1:-v1.0.0}"
    printf 'MLBPP_DOMAIN=planner.example.org\nMLBPP_VERSION=%s\n' "${1:-v1.0.0}" > deploy/.env
    touch "$work/running" "$work/calls"
}
version_of() { sed -n 's/^MLBPP_VERSION=//p' deploy/.env; }
head_tag() { git describe --tags --exact-match HEAD; }
calls() { cat "$work/calls"; }
# Each line of the log: time, from, to, restore point.
last_log() { tail -n 1 deploy/deployments.log | cut -f 2-; }
point_re='^[0-9]{4}-[0-9]{2}-[0-9]{2} [0-9]{2}:[0-9]{2}:[0-9]{2}\+00$'

section "upgrade"
install
if deploy/scripts/upgrade.sh 1.1.0 > /dev/null 2>&1; then fail "a version without v was accepted"; else pass "a version must be vX.Y.Z or vX.Y.Z-rc.N"; fi
[ ! -s "$work/calls" ] || fail "an invalid version called docker: $(calls)"

install
deploy/scripts/upgrade.sh v1.1.0-rc.1 > "$work/out" 2>&1 || { cat "$work/out"; fail "upgrade to v1.1.0-rc.1 failed"; }
if [ "$(head_tag)" = "v1.1.0-rc.1" ]; then pass "the files of the tag are checked out"; else fail "HEAD is $(head_tag)"; fi
if [ "$(version_of)" = "v1.1.0-rc.1" ]; then pass "MLBPP_VERSION is the new version"; else fail "MLBPP_VERSION=$(version_of)"; fi
if grep -q '^MLBPP_DOMAIN=planner.example.org$' deploy/.env; then pass "the other settings are kept"; else fail "deploy/.env lost a setting"; fi
expected="docker compose ps --quiet --status running api
docker compose exec -T backup with-backup-secrets.sh pgbackrest --stanza=main --type=full backup
generate-secrets.sh
docker compose pull --quiet
docker compose up -d --wait"
if [ "$(calls)" = "$expected" ]; then pass "backup, then the new secrets, pull and start, in that order"; else fail "calls:
$(calls)"; fi
IFS=$'\t' read -r from to point <<< "$(last_log)"
if [ "$from $to" = "v1.0.0 v1.1.0-rc.1" ] && [[ "$point" =~ $point_re ]]; then pass "the deployment is logged with its restore point ($point)"; else fail "log: $(last_log)"; fi

section "upgrade refusals"
install
if deploy/scripts/upgrade.sh v9.9.9 > "$work/out" 2>&1; then fail "an unknown tag was deployed"; else
    if grep -q "no tag v9.9.9" "$work/out"; then pass "an unknown tag is refused"; else fail "unknown tag: $(cat "$work/out")"; fi
fi
if ! { [ "$(version_of)" = "v1.0.0" ] && ! grep -q "exec\|pull" "$work/calls"; }; then fail "an unknown tag changed something"; fi

install
if deploy/scripts/upgrade.sh v1.0.0 > /dev/null 2>&1; then fail "the running version was deployed again"; else pass "the running version is refused"; fi

install
echo "# changed here" >> deploy/compose.yaml
if deploy/scripts/upgrade.sh v1.1.0-rc.1 > "$work/out" 2>&1; then fail "a changed installation was upgraded"; else
    if grep -q "were changed here" "$work/out"; then pass "a changed tracked file stops the upgrade"; else fail "$(cat "$work/out")"; fi
fi

install
echo 1 > "$work/backup-status"
if deploy/scripts/upgrade.sh v1.1.0-rc.1 > /dev/null 2>&1; then fail "the upgrade went on without a backup"; else
    if [ "$(head_tag)" = "v1.0.0" ] && [ "$(version_of)" = "v1.0.0" ] && ! grep -q pull "$work/calls"; then pass "a failed backup stops before any change"; else fail "after a failed backup: $(head_tag), $(version_of)"; fi
fi

install
echo 1 > "$work/up-status"
if deploy/scripts/upgrade.sh v1.1.0-rc.1 > "$work/out" 2>&1; then fail "a version that did not start passed"; else
    if grep -q "deploy/scripts/rollback.sh --yes" "$work/out"; then pass "a version that does not start says how to go back"; else fail "$(cat "$work/out")"; fi
fi

section "first installation"
install
rm "$work/running"
deploy/scripts/upgrade.sh v1.1.0-rc.1 > /dev/null 2>&1 || fail "first installation failed"
if ! grep -q "exec -T backup" "$work/calls" && [ "$(last_log)" = "v1.0.0	v1.1.0-rc.1	-" ]; then pass "no backup when the stack does not run, no restore point"; else fail "log: $(last_log)"; fi
if deploy/scripts/rollback.sh --yes > "$work/out" 2>&1; then fail "a rollback without a restore point ran"; else
    if grep -q "nothing to go back to" "$work/out"; then pass "no rollback without a restore point"; else fail "$(cat "$work/out")"; fi
fi

section "rollback"
install
deploy/scripts/upgrade.sh v1.1.0-rc.1 > /dev/null 2>&1
IFS=$'\t' read -r _ _ point <<< "$(last_log)"
if deploy/scripts/rollback.sh > /dev/null 2>&1; then fail "a rollback ran without --yes"; else pass "a rollback needs --yes"; fi
: > "$work/calls"
deploy/scripts/rollback.sh --yes > "$work/out" 2>&1 || { cat "$work/out"; fail "rollback failed"; }
if [ "$(head_tag)" = "v1.0.0" ] && [ "$(version_of)" = "v1.0.0" ]; then pass "the previous version's files and images"; else fail "after the rollback: $(head_tag), $(version_of)"; fi
expected="docker compose pull --quiet
restore.sh --target $point --yes"
if [ "$(calls)" = "$expected" ]; then pass "its images pulled, then the data restored to the restore point"; else fail "calls:
$(calls)"; fi
if [ "$(last_log)" = "v1.1.0-rc.1	v1.0.0	-" ]; then pass "the rollback is logged"; else fail "log: $(last_log)"; fi
if deploy/scripts/rollback.sh --yes > /dev/null 2>&1; then fail "a second rollback ran"; else pass "a rollback cannot be rolled back"; fi

install
deploy/scripts/upgrade.sh v1.1.0-rc.1 > /dev/null 2>&1
sed -i 's/^MLBPP_VERSION=.*/MLBPP_VERSION=v1.0.0/' deploy/.env
if deploy/scripts/rollback.sh --yes > "$work/out" 2>&1; then fail "a rollback ran over another version"; else
    if grep -q "but v1.0.0 runs" "$work/out"; then pass "the last deployment must be the version running"; else fail "$(cat "$work/out")"; fi
fi

section "environment.sh"
cd "$root"
if deploy/scripts/environment.sh nowhere check > "$work/out" 2>&1; then fail "an unknown environment ran"; else
    if grep -q "no deploy/environments/nowhere.conf" "$work/out"; then pass "an environment needs its configuration"; else fail "$(cat "$work/out")"; fi
fi
if deploy/scripts/environment.sh local deploy 0.17.0 > /dev/null 2>&1; then fail "deploy took a version without v"; else pass "deploy needs vX.Y.Z or vX.Y.Z-rc.N"; fi
if deploy/scripts/environment.sh local rollback > /dev/null 2>&1; then fail "rollback ran without --yes"; else pass "rollback needs --yes"; fi

if [ "$failures" -gt 0 ]; then
    echo "[upgrade-rollback] $failures failure(s)" >&2
    exit 1
fi
echo "[upgrade-rollback] all passed"
