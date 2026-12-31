# Operations guide

How to install, configure, upgrade and run My Little Big Project Planner with Docker Compose. In French: [Guide d'exploitation](../../fr/operations/README.md).

| Page | Covers |
| --- | --- |
| [Installation](installation.md) | Requirements, first installation, first tenant and super admin, TLS, optional profiles |
| [Configuration reference](configuration.md) | Every variable of the stack and of the services, and the secrets |
| [Upgrades](upgrades.md) | Moving to a new release, database migrations, going back |
| [Environments](environments.md) | Acceptance and production: release candidates, deploying, checking and rolling back from a workstation |
| [Going live](go-live.md) | From the release branch to production: acceptance rounds, go/no-go checklist, going back |
| [Members and sign-in](members-and-sign-in.md) | Sessions, two-step verification, identity providers (OIDC, SAML, LDAP), members and invitations |
| [Scaling and attachments](scaling.md) | Running more instances, attachment storage, antivirus and limits |
| [Observability](observability.md) | Health endpoints, logs, traces, metrics, the dashboard, the alerts |
| [Backups and restore](backup-and-restore.md) | Database and file backups, restoring to a point in time, the restore drill |
| [Data protection (GDPR)](data-protection.md) | Retention of logs, personal data export and erasure, what stays in backups |
| [Exporting an organization](organization-export.md) | The archive of all its data and files: who asks for it, retention, format, before a deletion |

The user guide, for the people using the application, is in [User guide](../user-guide/README.md).

## Architecture in one page

The whole stack runs on one machine (specification §17). Traefik receives every request and sends it to the right service. The application services hold no state, so `api` and `worker` can run as several instances.

| Service | Image | Role | Instances |
| --- | --- | --- | --- |
| `traefik` | `traefik:v3.7` | Reverse proxy, TLS (Let's Encrypt), load balancing, access log | 1 |
| `web` | `mlbpp-web` | Both Angular applications, served by nginx: `/` (internal application), `/portal/` (request portal) | 1 or more |
| `api` | `mlbpp-api` | REST API, under `/api` | `--scale api=N` |
| `worker` | `mlbpp-worker` | Background jobs: emails, antivirus scans, exports, recurrences (no public route) | `--scale worker=N` |
| `mcp` | `mlbpp-mcp` | MCP server for AI assistants, under `/mcp`. It checks every request with the API | 1 or more |
| `migrate` | `mlbpp-api` | Applies the database migrations, then exits; `api` and `worker` wait for it | one-shot |
| `postgres` | `mlbpp-postgres` | PostgreSQL 18 with pgBackRest; archives every WAL segment | 1 |
| `backup` | `mlbpp-postgres` | Scheduled database backups; checks the repository for the alerts | 1 |
| `files-backup` | `chrislusf/seaweedfs:4.59` | Continuous copy of the stored files to the `files-backup` volume | 1 |
| `valkey` | `valkey/valkey:9.2-alpine` | Sessions, rate limits, short-lived data | 1 |
| `seaweedfs` | `chrislusf/seaweedfs:4.59` | S3-compatible storage of the attachments | 1 |
| `clamav` | `clamav/clamav:1.5` | Antivirus of the attachments | 1 |

Optional profiles:

- `sso`: `keycloak` (under `/auth`) and `keycloak-db-init`, which creates its database in the shared PostgreSQL. Needed only for SAML or LDAP sign-in.
- `observability`: `alloy` (collects logs, traces and metrics), `loki` (logs), `tempo` (traces), `prometheus` (metrics and alert rules), `alertmanager` (emails the alerts), `grafana` (dashboards, under `/grafana`).

Three networks separate them: `edge` (Traefik and what it exposes), `backend` (services and their data), and `storage`, without any way out, where the file storage's own services answer to `files-backup` only. The others reach its S3 API, with a key.

Every container runs without Linux capabilities, or with the few its entrypoint needs (`cap_add` in `compose.yaml`), and with `no-new-privileges`. Images are pinned by digest: to move to another one, change the tag and the digest together (`docker buildx imagetools inspect <image>:<tag>` gives it).

The images of the project (`api`, `worker`, `mcp`: distroless; `web`: nginx) run as non-root users, hold no secret, and check their own health. Each one has an SBOM.

## Files of the deployment

| File | Use |
| --- | --- |
| `deploy/compose.yaml` | The production stack, with its profiles |
| `deploy/.env.example` | Every variable, with its default: copy it to `deploy/.env` |
| `deploy/scripts/generate-secrets.sh` | Creates the secret files of `deploy/secrets/` |
| `deploy/scripts/restore.sh` | Restores the database and the files from their backups |
| `deploy/scripts/upgrade.sh`, `deploy/scripts/rollback.sh` | Deploy a version with a restore point, and go back to the previous one |
| `deploy/scripts/environment.sh`, `deploy/environments/` | Deploy, check and roll back an environment from a workstation, over SSH |
| `deploy/observability/` | Configuration of the `observability` profile: Alloy, Prometheus, alert rules, Grafana dashboards |
| `deploy/compose.local.yaml`, `deploy/compose.dev.yaml` | Development only: the same stack built from the sources, and the development environment |

## Volumes

| Volume | Content |
| --- | --- |
| `postgres-data` | Database |
| `pgbackrest-repo` | Database backups and archived WAL |
| `seaweedfs-data` | Files |
| `files-backup` | Backup of the files, and the files deleted within their retention |
| `backup-metrics` | State of the backups, for the alerts |
| `valkey-data` | Valkey append-only file |
| `clamav-db` | Antivirus signatures |
| `letsencrypt` | Certificates |
| `prometheus-data`, `alertmanager-data`, `loki-data`, `tempo-data`, `alloy-data`, `grafana-data` | Profile `observability` |

`docker compose down` keeps them; only `down --volumes` deletes them. Docker names them after the Compose project, `mlbpp`: `mlbpp_postgres-data` and so on.
