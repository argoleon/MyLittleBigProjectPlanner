#!/usr/bin/env bash
# Optional profiles (L01-US06, L01-US08): "sso" adds Keycloak;
# "observability" adds Prometheus, Loki, Tempo, Alloy and Grafana, and the
# services then export their traces and metrics.
#
# Needs the local stack running: `just compose-up`. Stops the profile
# services and turns the export off again at the end.
source "$(dirname "$0")/lib.sh"

PROFILES=(--profile sso --profile observability)
restore() {
    unset OTEL_EXPORTER_OTLP_ENDPOINT BACKUP_TIME
    compose exec -T backup chmod 0750 /var/lib/pgbackrest > /dev/null 2>&1 || true
    compose "${PROFILES[@]}" rm --stop --force keycloak keycloak-db-init prometheus alertmanager loki tempo alloy grafana > /dev/null 2>&1 || true
    compose up -d --wait > /dev/null 2>&1 || true
}
trap restore EXIT

section "start the sso and observability profiles, services exporting telemetry"
export OTEL_EXPORTER_OTLP_ENDPOINT=http://alloy:4318
# No scheduled backup for five hours: one that starts while the repository is
# made unreadable below fails, and the service then stays unhealthy.
BACKUP_TIME="$(date -u -d '1 hour ago' +%H:%M)"
export BACKUP_TIME
compose "${PROFILES[@]}" up -d --wait --wait-timeout 600
expect_healthy keycloak prometheus api worker mcp
# Loki, Tempo and Grafana images have no tool for a Docker health check: ask them.
wait_until "Loki is ready" 120 curl_edge --fail http://loki:3100/ready
wait_until "Tempo is ready" 120 curl_edge --fail http://tempo:3200/ready
wait_until "Grafana is ready" 120 curl_edge --fail http://grafana:3000/api/health

section "sso"
realm="$(curl_edge https://localhost/auth/realms/master)"
grep -q '"realm":"master"' <<< "$realm" || fail "Keycloak is not reachable at /auth: $realm"
pass "Keycloak answers at /auth through Traefik"

section "metrics"
expect_status 200 "Grafana answers at /grafana through Traefik" https://localhost/grafana/api/health
query() { curl_edge -G http://prometheus:9090/api/v1/query --data-urlencode "query=$1"; }
prometheus_scrapes_traefik() { query 'up{job="traefik"}' | grep -q '"value":\[[0-9.]*,"1"\]'; }
wait_until "Prometheus scrapes Traefik" 60 prometheus_scrapes_traefik
for _ in $(seq 1 10); do curl_edge --output /dev/null https://localhost/api/v1/ping; done
api_request_metric() {
    query 'http_server_request_duration_seconds_count{job="api",http_route="/api/v1/ping"}' | grep -q '"http_response_status_code":"200"'
}
wait_until "the api's request duration metric reaches Prometheus" 120 api_request_metric
pool_metric() { query 'db_client_connection_count{job="api"}' | grep -q '"db_client_connection_state"'; }
wait_until "the api's database pool metric reaches Prometheus" 120 pool_metric

section "traces"
trace_id="$(head -c 16 /dev/urandom | od -An -tx1 | tr -d ' \n')"
curl_edge --output /dev/null -H "traceparent: 00-$trace_id-00f067aa0ba902b7-01" https://localhost/api/v1/ping
trace_in_tempo() { curl_edge --fail "http://tempo:3200/api/traces/$trace_id" | grep -q 'GET /api/v1/ping'; }
wait_until "the api's span of a request reaches Tempo, in the caller's trace" 120 trace_in_tempo

section "logs"
loki_has_api_logs() {
    curl_edge http://loki:3100/loki/api/v1/label/service/values | grep -q '"api"'
}
wait_until "Loki receives the logs of the api service" 90 loki_has_api_logs
loki_config="$(curl_edge http://loki:3100/config)"
retention="$(grep -E '^\s*retention_period:' <<< "$loki_config" | head -n 1 | tr -d ' ')"
[ "$retention" = "retention_period:6mo" ] || [ "$retention" = "retention_period:180d" ] || [ "$retention" = "retention_period:4320h" ] \
    || fail "Loki's log retention is not the configured 6 months: $retention"
pass "Loki keeps logs (client IPs included) for the configured retention ($retention)"
grep -qE '^\s*retention_enabled:\s*true' <<< "$loki_config" || fail "Loki's compactor does not delete expired logs"
pass "Loki's compactor deletes the logs past their retention (GDPR, L02-US09)"

section "backup alerts"
expect_healthy alertmanager
rules="$(curl_edge http://prometheus:9090/api/v1/rules)"
grep -q '"name":"BackupRepositoryUnavailable"' <<< "$rules" || fail "the backup alerts are not loaded: $rules"
pass "Prometheus evaluates the backup alerts"
backup_metrics() { query 'mlbpp_backup_repository_up' | grep -q '"value":\[[0-9.]*,"1"\]'; }
wait_until "the backup metrics reach Prometheus" 120 backup_metrics
files_metrics() { query 'mlbpp_files_backup_up' | grep -q '"value":\[[0-9.]*,"1"\]'; }
wait_until "the file backup metrics reach Prometheus" 120 files_metrics
# The repository made unreadable, as a disk or a share gone.
compose exec -T backup chmod 0000 /var/lib/pgbackrest
compose exec -T backup backup-scheduler.sh check > /dev/null 2>&1 || true
alert_firing() {
    curl_edge -G http://alertmanager:9093/api/v2/alerts --data-urlencode 'filter=alertname="BackupRepositoryUnavailable"' \
        | grep -q '"state":"active"'
}
wait_until "an unavailable repository raises BackupRepositoryUnavailable in Alertmanager" 240 alert_firing
alert_emailed() {
    curl_edge -G http://mailpit:8025/api/v1/search --data-urlencode 'query=subject:BackupRepositoryUnavailable' \
        | grep -q '"operators@example.test"'
}
wait_until "the alert is emailed to the operators" 120 alert_emailed
compose exec -T backup chmod 0750 /var/lib/pgbackrest
compose exec -T backup backup-scheduler.sh check > /dev/null
alert_resolved() { ! alert_firing; }
wait_until "the alert ends once the repository answers again" 240 alert_resolved

section "dashboard"
grafana_password="$(cat deploy/secrets/grafana_admin_password)"
dashboard="$(curl_edge -u "admin:$grafana_password" http://grafana:3000/api/dashboards/uid/mlbpp-services)"
grep -q '"title":"Services"' <<< "$dashboard" || fail "the Services dashboard is not provisioned"
pass "the Services dashboard is provisioned in Grafana"

echo "[$TEST_NAME] all passed"
