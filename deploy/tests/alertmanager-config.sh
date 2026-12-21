#!/usr/bin/env bash
# Unit tests of the Alertmanager configuration written from the stack's
# settings (deploy/observability/alertmanager.sh), in Alertmanager's own
# image, checked by amtool. No stack needed: `just alerts-test` runs it.
set -euo pipefail
cd "$(dirname "$0")/../.."

IMAGE=prom/alertmanager:v0.34.0
failures=0
pass() { echo "  ok    $*"; }
fail() {
    echo "  FAIL  $*" >&2
    failures=$((failures + 1))
}

# config ENV…: the configuration written with these variables, checked by amtool.
config() {
    docker run --rm --entrypoint /bin/sh -v "$PWD/deploy/observability/alertmanager.sh:/alertmanager.sh:ro" "${@/#/--env=}" "$IMAGE" -c '
            /bin/sh /alertmanager.sh config /tmp/am 2> /dev/null
            amtool check-config /tmp/am/alertmanager.yml > /dev/null || { echo "INVALID"; exit 0; }
            cat /tmp/am/alertmanager.yml
            [ -f /tmp/am/smtp_password ] && echo "password file: $(cat /tmp/am/smtp_password)"
            true'
}
expect_line() {
    local description="$1" line="$2" text="$3"
    if grep -qxF -- "$line" <<< "$text"; then pass "$description"; else fail "$description: no line '$line' in:
$text"; fi
}

echo "[alertmanager-config] no recipient"
text="$(config ALERT_SMTP_URL=smtp://mail.example.test:587)"
if grep -q INVALID <<< "$text"; then fail "an invalid configuration"; else pass "a valid configuration"; fi
if grep -q email_configs <<< "$text"; then fail "an email receiver without recipient"; else pass "alerts only listed, not emailed"; fi

echo "[alertmanager-config] STARTTLS server with an account"
url='smtp://alerts%40example.test:p%40ss%3Aw%22rd@mail.example.test:587?tls=required' # gitleaks:allow (test value)
text="$(config "ALERT_SMTP_URL=$url" ALERT_EMAIL_TO=ops@example.test,dba@example.test ALERT_EMAIL_FROM='Planner <alerts@example.test>')"
if grep -q INVALID <<< "$text"; then fail "an invalid configuration"; else pass "a valid configuration"; fi
expect_line "the server and port" '  smtp_smarthost: "mail.example.test:587"' "$text"
expect_line "STARTTLS required" '  smtp_require_tls: true' "$text"
expect_line "the sender" '  smtp_from: "Planner <alerts@example.test>"' "$text"
expect_line "the account, decoded" '  smtp_auth_username: "alerts@example.test"' "$text"
expect_line "the password in a file of its own, decoded" 'password file: p@ss:w"rd' "$text"
if grep -q 'p%40ss\|p@ss' <<< "$(grep -v '^password file' <<< "$text")"; then fail "the password is in the configuration"; else pass "the password is not in the configuration"; fi
expect_line "each recipient" '      - to: "ops@example.test"' "$text"
expect_line "each recipient" '      - to: "dba@example.test"' "$text"
expect_line "told when it is resolved" '        send_resolved: true' "$text"

echo "[alertmanager-config] implicit TLS, then the local catcher"
text="$(config ALERT_SMTP_URL=smtps://mail.example.test ALERT_EMAIL_TO=ops@example.test)"
expect_line "smtps: port 465" '  smtp_smarthost: "mail.example.test:465"' "$text"
expect_line "no STARTTLS asked on top" '  smtp_require_tls: false' "$text"
if grep -q smtp_auth_username <<< "$text"; then fail "an account without one in the URL"; else pass "no account without one in the URL"; fi
text="$(config ALERT_SMTP_URL=smtp://mailpit:1025 ALERT_EMAIL_TO=ops@example.test)"
expect_line "a plain server" '  smtp_smarthost: "mailpit:1025"' "$text"

if [ "$failures" -gt 0 ]; then
    echo "[alertmanager-config] $failures failed" >&2
    exit 1
fi
echo "[alertmanager-config] all passed"
