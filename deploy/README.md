# Deployment

The whole stack runs with Docker Compose on a single machine (specification §17). `api` and `worker` scale horizontally behind Traefik.

| File | Use |
| --- | --- |
| `compose.yaml` | Production stack, with the optional profiles `sso` and `observability` |
| `compose.local.yaml` | Override running the same stack on a development machine (images built from the sources, self-signed certificate) |
| `compose.dev.yaml` | Development environment: toolchain containers, live reload (`just dev`); see `CLAUDE.md` |
| `docker/*.Dockerfile` | Production images |
| `.env.example` | Every variable, of the stack and of the services |

## Services

| Service | Image | Role | Instances |
| --- | --- | --- | --- |
| `traefik` | `traefik:v3.7` | Reverse proxy, TLS (Let's Encrypt), load balancing, access log | 1 |
| `web` | `mlbpp-web` | Both Angular applications, served by nginx: `/` (internal application), `/portal/` | 1 or more |
| `api` | `mlbpp-api` | REST API, under `/api` | `--scale api=N` |
| `worker` | `mlbpp-worker` | Background jobs (no public route) | `--scale worker=N` |
| `mcp` | `mlbpp-mcp` | MCP server, under `/mcp`: stateless, every request is checked with the API (`MCP_API_BASE_URL`) | 1 or more |
| `migrate` | `mlbpp-api` | Applies the database migrations, then exits; `api` and `worker` wait for it | one-shot |
| `postgres` | `mlbpp-postgres` | PostgreSQL 18 with pgBackRest; archives every WAL segment | 1 |
| `backup` | `mlbpp-postgres` | Scheduled pgBackRest backups; checks the repository for the alerts | 1 |
| `files-backup` | `chrislusf/seaweedfs:4.05` | Continuous copy of the stored files to the `files-backup` volume | 1 |
| `valkey` | `valkey/valkey:9.2-alpine` | Cache, sessions, pub/sub (used from L02) | 1 |
| `seaweedfs` | `chrislusf/seaweedfs:4.05` | S3 storage for attachments (used from L05) | 1 |
| `clamav` | `clamav/clamav:1.5` | Antivirus of attachments (used from L05); downloads its signatures on first start | 1 |

Profile `sso`: `keycloak` (under `/auth`) and `keycloak-db-init`, which creates its database in the shared PostgreSQL.
Profile `observability`: `alloy` (ships every container's logs to Loki; receives the services' traces and metrics), `loki` (logs), `tempo` (traces), `prometheus` (metrics of the services, of Traefik and of the backups; alert rules), `alertmanager` (emails the alerts), `grafana` (under `/grafana`, data sources and the "Services" dashboard provisioned). See "Observability" below.

Our images (`api`, `worker`, `mcp`: distroless; `web`: nginx-unprivileged) run as non-root, hold no secret, and check their own health with a Docker `HEALTHCHECK`. Each one gets an SBOM (`just images-test` writes them to `deploy/build/sbom/`; the Rust ones list every crate thanks to `cargo auditable`).

## Install on a server

Requirements: Docker Engine with Compose v2.24 or later, ports 80 and 443 open, a DNS record for the domain.

1. **Variables.** `cp deploy/.env.example deploy/.env`, then set at least `MLBPP_DOMAIN`, `ACME_EMAIL`, `MAIL_FROM` (sender of the emails) and `BOOTSTRAP_ADMIN_EMAIL` (the first platform super admin, see step 4). In multi-tenant mode, also set `PUBLIC_URL=https://{tenant}.<domain>`: email links point to it. Pin `MLBPP_VERSION` to a release (`v0.1.0`) rather than `latest`.
2. **Secrets.** `deploy/scripts/generate-secrets.sh` creates every file of `deploy/secrets/` with random values (it never overwrites an existing one). To use your own values, write the files yourself first:

   | File | Content |
   | --- | --- |
   | `postgres_password` | PostgreSQL superuser password |
   | `mlbpp_owner_password`, `mlbpp_app_password` | Passwords of the owner role (migrations) and of the runtime role |
   | `database_url`, `database_migration_url` | `postgres://mlbpp_app:<password>@postgres:5432/mlbpp`, and the same with `mlbpp_owner` |
   | `pgbackrest_cipher_pass` | Encryption key of the backups. **Keep a copy off the server**: without it, no restore is possible |
   | `valkey_password`, `valkey_url` | Valkey password, and `redis://:<password>@valkey:6379` for the services |
   | `s3_access_key`, `s3_secret_key` | Keys of the API and the worker on the S3 storage (attachments) |
   | `seaweedfs_s3_config` | SeaweedFS S3 identities (JSON), made of the two keys above. An installation made before attachments (L05) has it already: the script then takes `s3_access_key` and `s3_secret_key` from it |
   | `keycloak_db_password`, `keycloak_admin_password` | Profile `sso` |
   | `grafana_admin_password` | Profile `observability` (user `admin`) |
   | `data_encryption_key` | AES-256 key encrypting the secrets stored in the database (two-step verification, OIDC client secrets): 32 random bytes in base64 (`head -c 32 /dev/urandom \| base64`). **Keep a copy with the backups**: without it, members with two-step verification cannot sign in, and OIDC providers must be entered again |
   | `bootstrap_admin_password` | Password of the first platform super admin (`BOOTSTRAP_ADMIN_EMAIL`), 12 characters or more. Change it once signed in |
   | `smtp_url` | SMTP server of the emails (password resets): `smtp://host:587?tls=required` (STARTTLS) or `smtps://host:465`, with the account in the URL if needed. **The script writes a placeholder: replace it.** Until then, emails stay in the job queue and the worker logs the failures |

   Secrets are mounted as files (`/run/secrets/…`) and read through the `*_FILE` variables; none appears in the compose file, in the images, or in `docker inspect`.
3. **Start.** `docker compose -f deploy/compose.yaml up -d --wait`. The first start takes a few minutes (ClamAV signatures).
4. **First tenant and super admin.** On the first start, the `migrate` service creates the tenant (`TENANT_DEFAULT_SLUG` in single-tenant mode, `BOOTSTRAP_TENANT_SLUG` in multi-tenant mode) and its administrator `BOOTSTRAP_ADMIN_EMAIL`, who is also the **platform super admin**: sign in at `https://MLBPP_DOMAIN` with the password of `deploy/secrets/bootstrap_admin_password`. Nothing is bootstrapped once a super admin exists, so later starts change nothing.

   The super admin manages tenants through the API (`/api/v1/platform/tenants`, documented at `/api/v1/docs/`): create a tenant with its language, time zone, default capacity, overload tolerance and quotas, change them, or delete a tenant. A deletion is confirmed by typing the tenant's slug; the tenant stops resolving at once, then the worker removes all its data, and the accounts that belonged to it only, in the background.

   Tenant admins then invite their members in Administration › Members (see "Members, invitations and groups" below). `api add-member` adds an internal member from the command line, for the first admin of a new tenant or scripts. It reads the password (12 characters or more) from standard input, so it never appears in the shell history or the process list:

   ```sh
   docker compose -f deploy/compose.yaml exec -T api /usr/local/bin/api \
     add-member default alice@example.org "Alice Martin" --role tenant_admin
   ```

   Type the password, then Enter. An email that already has an account in another tenant is linked to it and keeps its password.

Optional profiles: add `--profile sso` and/or `--profile observability` to every command.

## Attachments

Files attached to tickets live in SeaweedFS (S3-compatible, volume `seaweedfs-data`); the database keeps what describes them.

- **Direct upload and download.** Browsers send and fetch files with presigned URLs, never through the API. The URLs are paths on the address the browser uses, `/mlbpp-attachments/…`, signed for that host: Traefik routes that prefix (`S3_BUCKET`) to SeaweedFS, keeping the Host header, and SeaweedFS checks every signature and refuses anonymous requests. A proxy in front of Traefik must keep the Host header too. Files are served with `X-Content-Type-Options: nosniff`, `Content-Security-Policy: default-src 'none'; sandbox`, and always as downloads (`Content-Disposition: attachment`), so nothing uploaded runs on the application's origin.
- **Antivirus.** The worker streams each upload to ClamAV (`clamav` service); a file is downloadable only once clean, an infected file's content is deleted. On its first start, ClamAV downloads its signatures (a few minutes): uploads stay "Scanning" meanwhile, then are scanned.
- **Limits.** `ATTACHMENT_MAX_BYTES` (50 MB by default, at most 100 MB) and each tenant's storage quota (`storage_quota_bytes`, set by the super admin) are checked before an upload starts. The same file uploaded twice in a tenant is stored once.
- **Backups.** The `files-backup` service copies the files as they are written; see "Backups" below.

## Sign-in and sessions

Members sign in with their email and password (Argon2id hashes). Sessions live in Valkey: any api instance serves them, and they survive a restart. A session ends after `SESSION_IDLE_MINUTES` without use (8 hours by default) and `SESSION_MAX_AGE_HOURS` after sign-in at the latest (7 days); signing out or resetting the password ends it at once. Its cookie is `HttpOnly`, `Secure` and `SameSite=Lax`, scoped to the tenant's host name.

Members can turn on two-step verification with an authenticator app (TOTP), with 8 single-use backup codes. A tenant admin can require it for every member signing in with a password (`PUT /api/v1/tenant/auth-policy`); members without it then enroll at their next sign-in. The TOTP secrets are encrypted with `data_encryption_key`. After 5 wrong codes, the account's verification is blocked for 15 minutes.

In My account, members set their language and time zone (the organization's time zone applies until they choose one), change their password (which ends their other sessions, in every organization) and see their open sessions with the device and the latest activity, ending any of them. Members who sign in through their organization's identity provider have no password to change.

Members also export their personal data there as JSON (right of access): the worker collects it, and it can be downloaded for 15 minutes. They can erase their account (right to erasure), with their password, or for an account without one, after signing in through their organization less than 10 minutes before, and their email typed: their name, email, password and preferences are removed, they leave every organization, and they appear as "Deleted user #N" from then on, their content kept unless they ask to delete their comments. A tenant admin erases a member from their organization only; a platform super admin erases a global account (`POST /api/v1/platform/accounts/{id}/erasure`). Every erasure is logged with the `audit` target. Technical logs, which hold client IP addresses, are rotated (`LOG_MAX_SIZE`, `LOG_MAX_FILES`) and, with the observability profile, deleted by Loki after `LOG_RETENTION` (6 months by default).

Tenant admins can add OIDC identity providers (Entra ID, Google, Okta, Keycloak…) in Administration › Authentication: issuer URL, client id and secret (stored encrypted with `data_encryption_key`). Register the redirect URI shown there at the provider: `https://<tenant host>/api/v1/auth/oidc/callback`. Members are matched by their email, which the provider must vouch for (`email_verified`), or by a directory claim chosen by the admin (`upn`…); nobody is created on the fly. The policy can then require SSO for internal members; members marked as local accounts (contractors outside the directory, and the bootstrapped administrator, so that a broken SSO locks nobody out) keep their password. Issuers must be HTTPS (`OIDC_ALLOW_HTTP=true` is for development only).

An account can belong to several tenants; a session holds one. In multi-tenant mode, the organization selector of the navigation drawer lists the member's tenants with their role in each. Picking one opens a session in that tenant through a one-time link valid for 60 seconds, under that tenant's own policy. If the tenant requires SSO, the member goes through its provider. A member with two-step verification is asked for a code unless the session they came from checked one. External members (request portal) are not offered the internal application of a tenant. In single-tenant mode, the selector shows the only tenant.

**Members, invitations and groups.** Tenant admins manage members in Administration › Members; configuration admins do not.
- **Invite:** an admin invites an email as an internal member (the application) or an external one (the request portal only), with a tenant role. The worker emails a link valid for 7 days, which can be sent again or revoked.
- **Accept:** opening the link creates the account with the name and password chosen there, or adds the tenant to an existing account, whose password stays. An internal member is then signed in under the tenant's policy.
- **Change or remove:** a role change applies to the member's next request. Removing a member, or making them external, ends their sessions in that tenant at once. Their account and their other tenants stay. The last active tenant admin cannot be demoted or removed.
- **Groups:** admins gather members in groups, to grant them roles together.
- **Audit:** these changes are logged with the `audit` log target.

**SAML and LDAP / Active Directory** go through Keycloak (profile `sso`): configure the SAML identity provider or the LDAP user federation in Keycloak, then add Keycloak to the tenant as an OIDC provider (issuer `https://<domain>/auth/realms/<realm>`).

After 5 failed sign-ins on an email, or 30 from one client address, sign-in is refused for 15 minutes. The client address is the last entry of `X-Forwarded-For`, which Traefik sets: do not expose the api without it.

## Scaling

```sh
docker compose -f deploy/compose.yaml up -d --scale api=3 --scale worker=2
```

Traefik discovers the new instances, checks their health (`/health/live`) and spreads the requests across them. The services are stateless; the worker queue relies on `SKIP LOCKED` (L02), so any number of workers can run.

## TLS

Traefik gets a Let's Encrypt certificate for `MLBPP_DOMAIN` (TLS-ALPN challenge on port 443). HTTP redirects to HTTPS.

In multi-tenant mode (`TENANCY_MODE=multi`, one subdomain per tenant), the routes also answer on `*.MLBPP_DOMAIN`, but the TLS challenge cannot issue a wildcard certificate: configure a DNS challenge for your DNS provider in Traefik, or provide your own wildcard certificate. `MLBPP_HOST_RULE` replaces the host rule of every route if needed.

## Backups

Target (specification §19): data loss under 15 minutes (RPO), service back in under 4 hours (RTO). Both are checked by a restore drill (`just restore-drill`, below).

### Database (pgBackRest)

- **WAL archiving**: PostgreSQL archives each WAL segment to the pgBackRest repository, at least every `POSTGRES_ARCHIVE_TIMEOUT` seconds (default 300): the data lost in a crash is bounded to minutes, and the database can be restored to any point in time covered by the backups.
- **Scheduled backups**, by the `backup` service at `BACKUP_TIME` (UTC, default 02:00): a full backup on `BACKUP_FULL_DAY` (default 7, Sunday), a differential one (changes since the full backup) the other days, and an incremental one (changes since the last backup) every `BACKUP_INCR_HOURS` hours in between (default 6; 0 for none). A first full backup is taken as soon as the stack starts.
- **Retention**: `BACKUP_RETENTION_FULL` full backups (default 4, so about a month of point-in-time recovery); older backups and their WAL are expired after each backup.
- **Repository**: encrypted (AES-256, key `pgbackrest_cipher_pass`), compressed (zstd), on the `pgbackrest-repo` volume. To keep backups off the machine, use an S3 repository: set `PGBACKREST_REPO1_TYPE=s3`, `PGBACKREST_REPO1_S3_BUCKET`, `PGBACKREST_REPO1_S3_ENDPOINT`, `PGBACKREST_REPO1_S3_REGION`, `PGBACKREST_REPO1_PATH` on both `postgres` and `backup`, and provide the keys as secret files through `PGBACKREST_REPO1_S3_KEY_FILE` and `PGBACKREST_REPO1_S3_KEY_SECRET_FILE`.
- **Checking**: `docker compose -f deploy/compose.yaml exec backup backup-scheduler.sh check` checks the repository and refreshes the metrics; `… exec backup with-backup-secrets.sh pgbackrest --stanza=main info` lists the backups. The `backup` service turns unhealthy when a scheduled backup fails.

### Files (SeaweedFS)

The `files-backup` service follows the storage's changes and copies every file to the `files-backup` volume as soon as it is written (`weed filer.backup`). A deleted file is not deleted from the backup at once: once a day, after `BACKUP_TIME`, files gone from the storage are moved to `deleted/<day>/` in the volume and kept `FILES_BACKUP_RETENTION_DAYS` days (default 35, over the database's retention). A database restored to any point of its backups therefore finds its files. Every `FILES_BACKUP_CHECK_SECONDS` (300), it writes a canary file to the storage and checks it reaches the backup; it turns unhealthy when the canary has not arrived for 30 minutes.

The volume is on the same machine as the storage: keep it on another disk, or copy it off the machine (`docker run --rm -v mlbpp_files-backup:/data:ro …`, rsync, a snapshot of the volume).

### Alerts

The `backup` and `files-backup` services write their state as metrics (`mlbpp_backup_*`, `mlbpp_wal_archive_*`, `mlbpp_files_backup_*`) to the `backup-metrics` volume. With the `observability` profile, Alloy sends them to Prometheus, which evaluates the rules of `deploy/observability/alerts/backups.yml`:

| Alert | When |
| --- | --- |
| `BackupRepositoryUnavailable` (critical) | the repository does not answer (disk, share or bucket gone, key wrong) |
| `BackupFailed` (critical) | the last scheduled backup failed |
| `BackupTooOld` (critical) | no backup has ended for 26 hours |
| `WalArchivingFailing` (critical) | PostgreSQL fails to archive its WAL (the RPO is no longer held) |
| `FilesBackupBehind` (critical) | the canary has not reached the files' backup for 30 minutes |
| `FilesBackupStopped` (critical) | the files' copy is not running |
| `BackupMetricsMissing`, `FilesBackupMetricsMissing`, `FilesBackupPruneLate` (warning) | the checks themselves stopped |

Alertmanager emails them through the stack's SMTP server (secret `smtp_url`) to `ALERT_EMAIL_TO` (comma-separated), from `ALERT_EMAIL_FROM`, and again once resolved. Without `ALERT_EMAIL_TO`, they are only shown by Prometheus and Alertmanager. `just deploy-unit` tests the rules (promtool) and the Alertmanager configuration (amtool); the profile test makes the repository unreadable and waits for the email.

### Restore

`deploy/scripts/restore.sh` **replaces** the stack's database and files with those of the backups. On a new machine: install the stack (same `deploy/.env`, and the secrets of the old one, `pgbackrest_cipher_pass` above all), put the `pgbackrest-repo` and `files-backup` volumes back (or point to the S3 repository), then:

```sh
COMPOSE_FILE=deploy/compose.yaml deploy/scripts/restore.sh --yes                                   # the latest transaction archived
COMPOSE_FILE=deploy/compose.yaml deploy/scripts/restore.sh --target '2026-12-21 14:30:00+00' --yes # a point in time (UTC)
```

It stops the services, restores the database (`pgbackrest restore`, to the target if given), recreates the storage and copies the files back from the backup (deleted ones included), then runs `storage-check --delete-orphans`: every file the restored database names must be in the storage (it stops with an error otherwise, listing them), and the files it does not name (written after the target) are removed. It then starts the stack, prints the time taken, and takes a full backup of the restored database (`--no-backup` to skip it). Locally: `just restore` or `just restore '2026-12-21 14:30:00+00'`.

`storage-check` also runs alone, read-only: `docker compose -f deploy/compose.yaml run --rm storage-check` (profile `tools`).

### Restore drill

`just restore-drill` restores the local stack twice, as on a new machine, and checks the targets:

1. to a point in time: an attachment deleted after the target comes back with its row, a file written after it is removed;
2. to the latest transaction after a crash: markers are written every second, PostgreSQL is killed and its volume deleted; the markers lost give the RPO, the restore's time the RTO.

It writes its report to `deploy/build/restore/` and runs in the CI deployment job on a small dataset. Measured on the load test's full dataset (`just load-test`): see [the restore drill](../docs/en/developer-guide/restore-drill.md).

## Persistent data

| Volume | Content |
| --- | --- |
| `postgres-data` | Database |
| `pgbackrest-repo` | Backups and archived WAL |
| `seaweedfs-data` | Files |
| `files-backup` | Backup of the files, and the files deleted within their retention |
| `backup-metrics` | State of the backups, for the alerts |
| `valkey-data` | Valkey append-only file |
| `clamav-db` | Antivirus signatures |
| `letsencrypt` | Certificates |
| `prometheus-data`, `alertmanager-data`, `loki-data`, `tempo-data`, `alloy-data`, `grafana-data` | Profile `observability` |

`docker compose down` keeps them; only `down --volumes` deletes them.

## Observability

### Health

Every service answers two endpoints, never exposed through Traefik:

| Endpoint | Answers 200 when | Used by |
| --- | --- | --- |
| `/health/live` | the process runs | the image's own `HEALTHCHECK` (`api healthcheck`), later Kubernetes liveness probes |
| `/health/ready` | its dependencies are reachable (api and worker: PostgreSQL, Valkey, S3; mcp: the API); 503 otherwise, with the state of each one | the compose health checks (`healthcheck --ready`), Traefik's choice of instances, later Kubernetes readiness probes |

`docker compose ps` therefore shows `api` unhealthy while PostgreSQL is down, and Traefik sends no request to an instance that cannot serve it.

### Logs

The services write one JSON object per line on standard output. Each request yields one INFO line with its status and duration, and every line of a request carries its span: `request_id` (the `x-request-id` correlation ID, also returned in the response), `method`, `route`, `tenant` and `client_ip` (from Traefik's `X-Forwarded-For`).

These technical logs hold client IP addresses (GDPR, specification §14):

- on the host, Docker rotates each container's logs by size (`LOG_MAX_SIZE`, `LOG_MAX_FILES`);
- with the `observability` profile, Loki keeps them `LOG_RETENTION` (default 6 months, in line with the CNIL recommendation), then deletes them;
- Traefik's access log also holds them and follows the same path.

### Traces and metrics

The services export OpenTelemetry traces and metrics when `OTEL_EXPORTER_OTLP_ENDPOINT` is set. To run the profile, add `OTEL_EXPORTER_OTLP_ENDPOINT=http://alloy:4318` to the stack variables, then start it with `--profile observability`.

- **Traces** (Tempo, kept `TRACE_RETENTION`, 14 days by default): one server span per request, named after its route (`GET /api/v1/reference-items/{id}`). A W3C `traceparent` header from the caller continues its trace.
- **Metrics** (Prometheus): `http_server_request_duration_seconds` (histogram by method, route and status: rate, latency percentiles, errors) and `db_client_connection_count` (PostgreSQL pool, used and idle), with the service as `job`; Traefik's own metrics too.
- **Dashboard**: Grafana › Dashboards › My Little Big Project Planner › Services (`deploy/observability/dashboards/mlbpp-services.json`), with the latency targets of the specification.

To send telemetry to another backend, point Alloy at it (`deploy/observability/config.alloy`): the services only talk to the collector, in plain HTTP inside the network.

## Running the stack locally

```sh
just compose-up        # builds the images, starts the stack: https://localhost:18443 (or https://127.0.0.1:18443)
just compose-test      # smoke, backup, scaling and profile tests
just images-test       # image tests and SBOMs
just compose-down      # stops it (data kept); just compose-reset deletes the data
```

Emails are caught by Mailpit instead of being sent: read them on http://localhost:18026.

The browser shows a certificate warning: Traefik's default certificate is self-signed.
