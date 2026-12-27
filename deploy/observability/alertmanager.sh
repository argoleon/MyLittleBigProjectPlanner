#!/bin/sh
# Starts Alertmanager (profile "observability", L17-US05) with a
# configuration written from the stack's settings:
#
#   ALERT_EMAIL_TO      who receives the alerts (comma-separated); none: the
#                       alerts are only listed in Alertmanager and Grafana
#   ALERT_EMAIL_FROM    their sender
#   ALERT_SMTP_URL      the SMTP server, in the form of the worker's
#                       SMTP_URL: smtp://host:587?tls=required (STARTTLS) or
#                       smtps://host:465, with the account in the URL if
#                       needed; by default read from ALERT_SMTP_URL_FILE
#                       (the smtp_url secret)
#
# The account's password goes to a file of its own, never to the
# configuration.
#
#   alertmanager.sh             write the configuration, then run Alertmanager
#   alertmanager.sh config DIR  write it to DIR only (tests)
set -eu

out="/tmp/alertmanager"
[ "${1:-}" = config ] && out="$2"
mkdir -p "$out"

url="${ALERT_SMTP_URL:-}"
if [ -z "$url" ] && [ -n "${ALERT_SMTP_URL_FILE:-}" ] && [ -r "$ALERT_SMTP_URL_FILE" ]; then
    url=$(cat "$ALERT_SMTP_URL_FILE")
fi

# Percent-decoding of the account in the URL.
decode() { printf '%b' "$(printf '%s' "$1" | sed -e 's/+/ /g' -e 's/%\([0-9A-Fa-f][0-9A-Fa-f]\)/\\x\1/g')"; }
# A YAML string in double quotes.
quote() { printf '"%s"' "$(printf '%s' "$1" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g')"; }

receiver_lines=""
global_lines=""
if [ -n "${ALERT_EMAIL_TO:-}" ] && [ -n "$url" ]; then
    scheme="${url%%://*}"
    rest="${url#*://}"
    query=""
    case "$rest" in *\?*)
        query="${rest#*\?}"
        rest="${rest%%\?*}"
        ;;
    esac
    rest="${rest%%/*}"
    account=""
    secret=""
    case "$rest" in
        *@*)
            credentials="${rest%@*}"
            rest="${rest##*@}"
            account=$(decode "${credentials%%:*}")
            case "$credentials" in *:*) secret=$(decode "${credentials#*:}") ;; esac
            ;;
    esac
    case "$scheme" in
        smtps) port=465 ;;
        smtp) port=25 ;;
        *)
            echo "alertmanager.sh: the SMTP URL must start with smtp:// or smtps://" >&2
            exit 1
            ;;
    esac
    # smtps: TLS from the start (port 465); smtp: STARTTLS required only
    # with tls=required.
    require_tls=false
    case "$query" in *tls=required*) require_tls=true ;; esac
    case "$rest" in
        *:*)
            port="${rest##*:}"
            host="${rest%:*}"
            ;;
        *) host="$rest" ;;
    esac
    global_lines="  smtp_smarthost: $(quote "$host:$port")
  smtp_from: $(quote "${ALERT_EMAIL_FROM:-alerts@localhost}")
  smtp_require_tls: $require_tls"
    if [ -n "$account" ]; then
        printf '%s' "$secret" > "$out/smtp_password"
        chmod 600 "$out/smtp_password"
        global_lines="$global_lines
  smtp_auth_username: $(quote "$account")
  smtp_auth_password_file: $(quote "$out/smtp_password")"
    fi
    receiver_lines="    email_configs:"
    old_ifs="$IFS"
    IFS=,
    for to in $ALERT_EMAIL_TO; do
        receiver_lines="$receiver_lines
      - to: $(quote "$to")
        send_resolved: true"
    done
    IFS="$old_ifs"
else
    echo "alertmanager.sh: ALERT_EMAIL_TO or the SMTP server is not set: alerts are not emailed" >&2
fi

{
    echo "# Written by alertmanager.sh at start: do not edit."
    echo "global:"
    if [ -n "$global_lines" ]; then echo "$global_lines"; else echo "  resolve_timeout: 5m"; fi
    echo "route:"
    echo "  receiver: operators"
    echo "  group_by: [alertname]"
    echo "  group_wait: ${ALERT_GROUP_WAIT:-30s}"
    echo "  group_interval: 5m"
    echo "  repeat_interval: 4h"
    echo "receivers:"
    echo "  - name: operators"
    if [ -n "$receiver_lines" ]; then echo "$receiver_lines"; fi
} > "$out/alertmanager.yml"

[ "${1:-}" = config ] && exit 0
exec alertmanager --config.file="$out/alertmanager.yml" --storage.path=/alertmanager \
    --web.external-url="${ALERT_EXTERNAL_URL:-http://localhost:9093}"
