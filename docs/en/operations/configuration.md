# Configuration reference

[Operations guide](README.md) › Configuration reference

There are two kinds of variables:

- **Stack variables** are read by `deploy/compose.yaml` from `deploy/.env`. They name the domain and the images, and tune the services of the stack.
- **Service variables** are read by the `api`, `worker` and `mcp` programs (the `migrate` and `storage-check` services run the `api` image). `compose.yaml` sets them for its containers. Most can be changed from `deploy/.env`, and they are listed here to run the programs elsewhere too. Those marked † are not passed by `compose.yaml`: to change one, add it to the service's `environment` in an override file (`docker compose -f deploy/compose.yaml -f deploy/compose.override.yaml …`).

`deploy/.env.example` holds every variable with its default, ready to copy. The CI fails when a variable read by the code or by `compose.yaml` is missing from this page, from its French version or from `.env.example` (`just docs-check`).

**Secrets.** A service variable can be read from a file instead: set `NAME_FILE` to its path rather than `NAME` (for example `DATABASE_URL_FILE=/run/secrets/database_url`). Setting both is an error. `compose.yaml` passes every secret this way, from the files of `deploy/secrets/` (see [Installation](installation.md#3-secrets)). Secrets have no default.

## Stack variables

| Variable | Default | Use |
| --- | --- | --- |
| `MLBPP_DOMAIN` | (required) | Public domain name |
| `ACME_EMAIL` | (none) | Contact of the Let's Encrypt account, for expiry notices |
| `MLBPP_REGISTRY` | `ghcr.io/argoleon` | Registry of the images |
| `MLBPP_VERSION` | `latest` | Version of the images. Pin a release in production, e.g. `v0.17.0` |
| `HTTP_PORT`, `HTTPS_PORT` | `80`, `443` | Ports published by Traefik |
| `MLBPP_HOST_RULE` | `MLBPP_DOMAIN` and its subdomains | Traefik rule replacing the host rule of every public route |
| `MLBPP_PUBLIC_PORT` | (empty) | Port appended to the public URLs built by Keycloak, Grafana and the API when it is not 443, e.g. `:8443` |
| `BACKUP_TIME` | `02:00` | Time (UTC) of the daily database backup, and of the daily pass of the file backup |
| `BACKUP_FULL_DAY` | `7` | Day of the full backup, 1 (Monday) to 7 (Sunday); the other days take a differential backup |
| `BACKUP_INCR_HOURS` | `6` | Hours between two incremental backups, a divisor of 24; `0` for none |
| `BACKUP_RETENTION_FULL` | `4` | Full backups kept, with the backups and WAL that depend on them |
| `BACKUP_CHECK_SECONDS` | `300` | Seconds between two checks of the backup repository, for the alerts |
| `POSTGRES_ARCHIVE_TIMEOUT` | `300` | Maximum seconds between two archived WAL segments: bounds the data lost in a crash |
| `FILES_BACKUP_RETENTION_DAYS` | `35` | Days a deleted file is kept in the file backup. Keep it over the database's retention |
| `FILES_BACKUP_CHECK_SECONDS` | `300` | Seconds between two checks of the file backup (a canary file written to the storage) |
| `ALERT_EMAIL_TO` | (none) | Profile `observability`: who receives the alerts, comma-separated. Unset: no email |
| `ALERT_EMAIL_FROM` | `alerts@MLBPP_DOMAIN` | Sender of the alerts |
| `PROMETHEUS_RETENTION` | `15d` | Profile `observability`: retention of the metrics |
| `LOG_RETENTION` | `4320h` (6 months) | Profile `observability`: retention of the logs in Loki. They hold client IP addresses: keep it limited |
| `TRACE_RETENTION` | `336h` (14 days) | Profile `observability`: retention of the traces in Tempo |
| `LOG_MAX_SIZE`, `LOG_MAX_FILES` | `20m`, `5` | Container logs kept on the host, rotated by size: size of a file, files per container |

`compose.yaml` also passes these service variables from `deploy/.env`: `PUBLIC_URL`, `MAIL_FROM`, `TENANCY_MODE`, `TENANT_DEFAULT_SLUG`, `TENANT_BASE_DOMAIN`, the `BOOTSTRAP_…` variables, `HELP_URL`, `S3_BUCKET`, `ATTACHMENT_MAX_BYTES`, the rate limits, `DATABASE_MAX_CONNECTIONS`, `WORKER_POLL_INTERVAL_MS`, `AUTOMATION_RUNS_PER_HOUR`, `RUST_LOG`, `LOG_FORMAT`, `SHUTDOWN_GRACE_SECS` and `OTEL_EXPORTER_OTLP_ENDPOINT`.

## Service variables

### All services

| Variable | Services | Default | Use |
| --- | --- | --- | --- |
| `RUST_LOG` | all | `info` | Log filter, in the syntax of `tracing`'s EnvFilter, e.g. `info,api=debug` |
| `LOG_FORMAT` | all | `json` | `json`: one object per line, with the request's `request_id`; `text`: for development |
| `SHUTDOWN_GRACE_SECS` | all | `30` | Seconds given to the requests or jobs in progress after SIGTERM |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | all | (none) | OpenTelemetry collector receiving traces and metrics (OTLP over HTTP), e.g. `http://alloy:4318`. Unset: nothing is exported |

### Database

| Variable | Services | Default | Use |
| --- | --- | --- | --- |
| `DATABASE_URL` | api, worker | (required, secret) | Connection URL of the runtime role `mlbpp_app` (not owner, no `BYPASSRLS`) |
| `DATABASE_MIGRATION_URL` | api, migrate, storage-check | (none, secret) | Connection URL of the owner role `mlbpp_owner`. Set on `api`, it applies the pending migrations at startup; `compose.yaml` runs them in the `migrate` service instead |
| `DATABASE_MAX_CONNECTIONS` | api, worker | `10` | Pooled connections per instance (`compose.yaml` passes it to the api only) |
| `DATABASE_ACQUIRE_TIMEOUT_SECS` † | api, worker | `5` | Seconds to wait for a free pooled connection before failing |
| `DATABASE_STATEMENT_TIMEOUT_SECS` † | api | `30` | Seconds PostgreSQL runs one statement of the api before it cancels it |

### Valkey, storage and antivirus

| Variable | Services | Default | Use |
| --- | --- | --- | --- |
| `VALKEY_URL` | api (required), worker | (secret) | Valkey: sessions, rate limits, personal data exports. Checked by `/health/ready` |
| `S3_ENDPOINT` | api, worker, storage-check | (none) | S3 storage of the attachments, e.g. `http://seaweedfs:8333`. Unset: attachments answer 503 |
| `S3_BUCKET` | api, worker, storage-check | `mlbpp-attachments` | Bucket. Browsers reach it on the application's own address, under `/<S3_BUCKET>/` |
| `S3_REGION` † | api, worker, storage-check | `us-east-1` | Region of the storage |
| `S3_ACCESS_KEY`, `S3_SECRET_KEY` | api, worker, storage-check | (secret) | Keys of the storage, required once `S3_ENDPOINT` is set |
| `CLAMAV_ADDR` | worker | (none) | ClamAV daemon, `host:port`. Unset: files wait in "Scanning" |
| `ATTACHMENT_MAX_BYTES` | api | `52428800` (50 MB) | Largest attachment, at most 100 MB |

### Organizations (tenancy)

| Variable | Services | Default | Use |
| --- | --- | --- | --- |
| `TENANCY_MODE` | api, migrate | `single` | `single`: one organization whatever the host name; `multi`: one subdomain per organization |
| `TENANT_DEFAULT_SLUG` | api, migrate | `default` | Single mode: the organization served |
| `TENANT_BASE_DOMAIN` | api, migrate | (required in multi mode) | Multi mode: base domain; `acme.example.org` serves the organization `acme` |
| `BOOTSTRAP_ADMIN_EMAIL` | migrate | (none) | First administrator and platform super admin, created on the first start only. Unset: nothing is created |
| `BOOTSTRAP_ADMIN_NAME` | migrate | `Administrator` | Their name |
| `BOOTSTRAP_ADMIN_PASSWORD` | migrate | (secret) | Their password, 12 characters or more |
| `BOOTSTRAP_TENANT_SLUG` | migrate | `TENANT_DEFAULT_SLUG` | Slug of the first organization: required in multi mode; in single mode, leave it unset (only `TENANT_DEFAULT_SLUG` is accepted) |
| `BOOTSTRAP_TENANT_NAME` | migrate | `Default` | Its name |

### API

| Variable | Default | Use |
| --- | --- | --- |
| `API_BIND_ADDR` † | (required; `0.0.0.0:8080` in the image) | Address and port the API listens on |
| `PUBLIC_URL` | `https://MLBPP_DOMAIN` | Public address of the application, for the links of emails (the worker reads it too). Never taken from the request. Multi mode: `https://{tenant}.planner.example.org` |
| `HELP_URL` | the user guide on GitHub, at the installed version | Address of the user guide opened by the help menu. `{lang}` is replaced by the user's language (`en`, `fr`) and `{version}` by the installed version, e.g. `https://intranet.example.org/planner-guide/{lang}/` |
| `API_REQUEST_TIMEOUT_SECS` † | `30` | Longest request, in seconds; 408 beyond |
| `API_BODY_LIMIT_BYTES` † | `2097152` (2 MiB) | Largest request body; 413 beyond. Attachments do not go through the API |
| `SESSION_COOKIE_SECURE` † | `true` | Session cookies over HTTPS only. Turn off only for development over plain HTTP |
| `SESSION_IDLE_MINUTES` † | `480` (8 h) | A session ends after this many minutes without a request |
| `SESSION_MAX_AGE_HOURS` † | `72` (3 days) | A session ends this many hours after sign-in at the latest |
| `DATA_ENCRYPTION_KEY` | (required, secret) | AES-256 key, 32 random bytes in base64, encrypting the two-step verification secrets and the identity providers' client secrets. It also encrypts the tokens of the sources of imports and the authorizations of the external sources of fields: the `worker` reads it too, and both wait without it |
| `OIDC_ALLOW_HTTP` † | `false` | Accept identity providers over plain HTTP: development and tests only |
| `OIDC_ALLOW_PRIVATE_ADDRESSES` † | `true` in `single` mode, `false` in `multi` | Accept identity providers on the addresses of a private network. In `multi` mode, turn it on only if you trust the administrators of every organization |
| `IMPORT_ALLOW_HTTP` † | `false` | `api` and `worker`: accept sources of imports and external sources of fields over plain HTTP: development and tests only |
| `IMPORT_ALLOW_PRIVATE_ADDRESSES` | `false` | `api` and `worker`: accept sources of imports and external sources of fields on the addresses of a private network, such as an OpenProject or an ERP of your own. Jira Cloud does not need it. In `multi` mode, turn it on only if you trust the administrators of every organization |
| `PORTAL_ANONYMOUS_HOURLY_LIMIT` | `5` | Requests without an account on a portal, per hour, per address and per email (1 to 1,000) |
| `PORTAL_RATE_LIMIT_PER_MINUTE` | `300` | Requests to a portal's API per minute, unless the portal sets its own limit |
| `PORTAL_TENANT_RATE_LIMIT_PER_MINUTE` | `1000` | Requests to all the portals of an organization per minute |
| `PORTAL_ADDRESS_RATE_LIMIT_PER_MINUTE` | `120` | Requests to portals per minute from one address. Raise it if many requesters share one address, such as a customer's office |
| `API_TOKEN_RATE_LIMIT_PER_MINUTE` | `600` | Requests per minute per API token or OAuth application |
| `API_USER_RATE_LIMIT_PER_MINUTE` | `1200` | Requests per minute per person, in the web application |
| `API_ADDRESS_RATE_LIMIT_PER_MINUTE` | `300` | Requests per minute per address, without a valid credential |
| `API_TENANT_RATE_LIMIT_PER_MINUTE` | `6000` | Requests per minute of all the tokens of an organization, unless the super admin set its own quota |

Over a rate limit, the API answers 429 with `Retry-After`; every counted answer carries `RateLimit-*` headers.

### Worker

| Variable | Default | Use |
| --- | --- | --- |
| `SMTP_URL` | (required, secret) | SMTP server: `smtp://host:587?tls=required` (STARTTLS), `smtps://host:465` (TLS) or `smtp://host:25` (plain, local relay only), with the account in the URL if needed |
| `MAIL_FROM` | `My Little Big Project Planner <noreply@MLBPP_DOMAIN>` | Sender of the emails |
| `WORKER_POLL_INTERVAL_MS` | `1000` | Pause between two polls of an empty job queue |
| `AUTOMATION_RUNS_PER_HOUR` | `2000` | Runs of the automations of an organization in an hour; beyond, they do not run and their log says so |
| `WORKER_HEALTH_ADDR` † | `0.0.0.0:8081` | Address of the worker's health endpoints, its only HTTP endpoints |

### MCP server

| Variable | Default | Use |
| --- | --- | --- |
| `MCP_BIND_ADDR` † | (required; `0.0.0.0:8090` in the image) | Address and port the MCP server listens on |
| `MCP_API_BASE_URL` | (required) | Address of the API it calls, `http://api:8080` in the stack |
