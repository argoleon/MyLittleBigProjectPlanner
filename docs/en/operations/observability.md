# Observability

[Operations guide](README.md) › Observability

## Health

Every service answers two endpoints, never exposed through Traefik:

| Endpoint | Answers 200 when | Used by |
| --- | --- | --- |
| `/health/live` | the process runs | the image's own health check |
| `/health/ready` | its dependencies answer (api and worker: PostgreSQL, Valkey, S3; mcp: the API); 503 otherwise, with the state of each one | the compose health checks, Traefik's choice of instances |

`docker compose -f deploy/compose.yaml ps` therefore shows `api` unhealthy while PostgreSQL is down, and Traefik sends no request to an instance that cannot serve it. The `backup` and `files-backup` services turn unhealthy when a backup fails or falls behind.

## Logs

The services write one JSON object per line on standard output (`LOG_FORMAT`), filtered by `RUST_LOG`. Each request gives one INFO line with its status and duration, and every line of a request carries `request_id` (the `x-request-id` header, also returned in the response, to find a user's request), `method`, `route`, `tenant` and `client_ip`. Administrative changes (members, roles, erasures) use the `audit` target.

```sh
docker compose -f deploy/compose.yaml logs -f api worker
```

Without the `observability` profile, Docker keeps each container's logs on the host, rotated by size (`LOG_MAX_SIZE`, `LOG_MAX_FILES`). These logs hold client IP addresses: see [Data protection](data-protection.md).

## The observability profile

Set `OTEL_EXPORTER_OTLP_ENDPOINT=http://alloy:4318` (and `ALERT_EMAIL_TO` for the alerts) in `deploy/.env`, then start the stack with `--profile observability`. Alloy collects every container's logs, receives the services' traces and metrics, and reads the state of the backups.

- **Logs** go to Loki, kept `LOG_RETENTION` (6 months by default), then deleted. Traefik's access log too; it leaves out the parameters of addresses.
- **Traces** go to Tempo, kept `TRACE_RETENTION` (14 days): one span per request, named after its route (`GET /api/v1/reference-items/{id}`). A W3C `traceparent` header from the caller continues its trace.
- **Metrics** go to Prometheus, kept `PROMETHEUS_RETENTION` (15 days): request durations by route and status (`http_server_request_duration_seconds`), database pool (`db_client_connection_count`), Traefik's own metrics, and the backups' state.
- **Grafana** (`https://<MLBPP_DOMAIN>/grafana`, user `admin`, password in `deploy/secrets/grafana_admin_password`) has the data sources and the dashboard Dashboards › My Little Big Project Planner › Services, with the response time targets of the specification. Explore searches the logs and traces.

To send telemetry to another backend, point Alloy at it (`deploy/observability/config.alloy`): the services only talk to the collector, inside the stack's network.

## Alerts

Prometheus evaluates the rules of `deploy/observability/alerts/`, and Alertmanager emails the alerts through the stack's SMTP server (secret `smtp_url`) to `ALERT_EMAIL_TO`, from `ALERT_EMAIL_FROM`, and again once resolved. Without `ALERT_EMAIL_TO`, they are only shown by Prometheus and Alertmanager.

| Alert | Level | When |
| --- | --- | --- |
| `BackupRepositoryUnavailable` | critical | the backup repository does not answer (disk, share or bucket gone, key wrong) |
| `BackupFailed` | critical | the last scheduled database backup failed |
| `BackupTooOld` | critical | no database backup has ended for 26 hours |
| `WalArchivingFailing` | critical | PostgreSQL fails to archive its WAL: the data lost in a crash is no longer bounded |
| `FilesBackupBehind` | critical | a file written to the storage has not reached its backup for 30 minutes |
| `FilesBackupStopped` | critical | the copy of the files is not running |
| `BackupMetricsMissing`, `FilesBackupMetricsMissing` | warning | the backups' checks stopped reporting |
| `FilesBackupPruneLate` | warning | the daily pass setting deleted files aside has not run for 2 days |

What to do for each one is in [Backups and restore](backup-and-restore.md#when-an-alert-fires).
