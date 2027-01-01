# Installation

[Operations guide](README.md) › Installation

## Requirements

- A Linux server with Docker Engine and Docker Compose v2.24 or later (`docker compose version`), and git.
- Ports 80 and 443 reachable from the users, and from Let's Encrypt for the certificate.
- A DNS record pointing the domain (and its subdomains, in multi-tenant mode) to the server.
- An SMTP server to send emails (invitations, password resets, notifications).
- Size: the load test of the specification (§19: 1,000 members, 300,000 tickets, every response time target met) ran on 6 CPUs and 12 GB of memory, for the whole stack and the load generator together. Plan at least 4 CPUs, 8 GB and 50 GB of disk for a few hundred members, plus the space of the attachments and of their backup. Keep the backups on another disk or off the machine (see [Backups and restore](backup-and-restore.md)).

## 1. Get the deployment files

Take the files of the release to install, and pin the same version of the images:

```sh
git clone --branch v0.17.0 --depth 1 https://github.com/argoleon/MyLittleBigProjectPlanner.git mlbpp
cd mlbpp
```

Every command below runs from this folder.

## 2. Variables

```sh
cp deploy/.env.example deploy/.env
```

Then edit `deploy/.env`. Set at least:

| Variable | Value |
| --- | --- |
| `MLBPP_DOMAIN` | The domain name, e.g. `planner.example.org` |
| `MLBPP_VERSION` | The release, e.g. `v0.17.0`, rather than `latest` |
| `ACME_EMAIL` | Contact of the Let's Encrypt account |
| `MAIL_FROM` | Sender of the emails, e.g. `Planner <noreply@planner.example.org>` |
| `BOOTSTRAP_ADMIN_EMAIL` | Email of the first administrator (step 5) |

Every other variable has a default. The [configuration reference](configuration.md) lists them all.

**Single or multi-tenant.** By default (`TENANCY_MODE=single`), the installation serves one organization, whatever the host name. To serve several organizations, one subdomain each (`acme.planner.example.org`), set `TENANCY_MODE=multi`, `TENANT_BASE_DOMAIN=planner.example.org`, `PUBLIC_URL=https://{tenant}.planner.example.org` and `BOOTSTRAP_TENANT_SLUG` (the first organization), and read "TLS" below.

## 3. Secrets

```sh
deploy/scripts/generate-secrets.sh
```

It creates every file of `deploy/secrets/` with random values, and never overwrites an existing one. To use your own values, write the files first. Secrets are mounted in the containers as files (`/run/secrets/…`); none appears in the compose file, in the images, or in `docker inspect`.

| File | Content |
| --- | --- |
| `postgres_password` | PostgreSQL superuser password |
| `mlbpp_owner_password`, `mlbpp_app_password` | Passwords of the owner role (migrations) and of the runtime role |
| `database_url`, `database_migration_url` | `postgres://mlbpp_app:<password>@postgres:5432/mlbpp`, and the same with `mlbpp_owner` |
| `pgbackrest_cipher_pass` | Encryption key of the backups. **Keep a copy off the server**: without it, no restore is possible |
| `data_encryption_key` | Key encrypting the secrets stored in the database (two-step verification, identity provider secrets, tokens of the sources of imports). **Keep a copy with the backups**: without it, members with two-step verification cannot sign in |
| `valkey_password`, `valkey_url` | Valkey password, and its URL for the services |
| `s3_access_key`, `s3_secret_key`, `seaweedfs_s3_config` | Keys of the attachment storage, and the storage's own list of identities made of them |
| `bootstrap_admin_password` | Password of the first administrator, 12 characters or more. Change it once signed in |
| `smtp_url` | SMTP server: `smtp://host:587?tls=required` (STARTTLS) or `smtps://host:465`, with the account in the URL if the server needs one. **The script writes a placeholder: replace it** |
| `keycloak_db_password`, `keycloak_admin_password` | Profile `sso` |
| `grafana_admin_password` | Profile `observability` (user `admin`) |

Copy `pgbackrest_cipher_pass` and `data_encryption_key` to a safe place now, such as a password manager.

## 4. Start

```sh
docker compose -f deploy/compose.yaml up -d --wait
```

The first start takes a few minutes: the images are pulled, and ClamAV downloads its signatures. `--wait` returns once every service is healthy. `docker compose -f deploy/compose.yaml ps` shows their state.

## 5. First organization and administrator

On the first start, the `migrate` service creates the database schema, then the first organization (`TENANT_DEFAULT_SLUG`, `default`, in single-tenant mode; `BOOTSTRAP_TENANT_SLUG` in multi-tenant mode) and its administrator `BOOTSTRAP_ADMIN_EMAIL`. That account is also the **platform super admin**. Sign in at `https://<MLBPP_DOMAIN>` with that email and the password of `deploy/secrets/bootstrap_admin_password`, then change the password in My account.

Nothing is created again once a super admin exists: later starts change nothing.

- **Members.** The administrator invites the members in Administration › Members (see [Members and sign-in](members-and-sign-in.md)). `api add-member` adds an internal member from the command line, for scripts, or when no email can be sent. It reads the password (12 characters or more) from standard input, so it never appears in the shell history:

  ```sh
  docker compose -f deploy/compose.yaml exec -T api /usr/local/bin/api \
    add-member default alice@example.org "Alice Martin" --role tenant_admin
  ```

  Type the password, then Enter.
- **Organizations** (multi-tenant mode). The super admin manages them in **Platform** › **Organizations**, or through the API (`/api/v1/platform/tenants`): create one with its language, time zone, default capacity, overload tolerance and quotas, change them, or delete one. A new organization has no member: on its page, **First admin** invites one by email, with a link valid for 7 days where they choose their password. It can be sent again, or to another address, until the organization has an active admin, who then manages its members. A deletion is confirmed by typing the organization's name (its slug through the API). The organization stops answering at once, then the worker removes all its data in the background, with the accounts that belonged to it only.

## 6. Check the installation

- `https://<MLBPP_DOMAIN>/` shows the sign-in page, with a valid certificate.
- `https://<MLBPP_DOMAIN>/api/v1/ping` answers `{"status":"ok","version":"…"}`.
- Invite yourself as a member: the invitation email arrives, which checks the SMTP server. Until `smtp_url` is right, emails wait in the job queue and the worker logs the failures.
- `docker compose -f deploy/compose.yaml ps`: every service is `healthy`, `backup` and `files-backup` included (the first database backup is taken at the first start).

## TLS

Traefik gets a Let's Encrypt certificate for `MLBPP_DOMAIN` (TLS-ALPN challenge on port 443), renews it, and redirects HTTP to HTTPS.

In multi-tenant mode, the routes also answer on `*.MLBPP_DOMAIN`, but that challenge cannot issue a wildcard certificate: configure a DNS challenge for your DNS provider in Traefik, or provide your own wildcard certificate. `MLBPP_HOST_RULE` replaces the host rule of every route if needed.

A proxy in front of Traefik must keep the `Host` header: the attachment links are signed for it. The client address is the last entry of `X-Forwarded-For`, which Traefik sets: never expose the `api` service without Traefik.

## Optional profiles

Add the profile to **every** `docker compose` command, `up` and `down` included.

- **`sso`**, for SAML or LDAP / Active Directory sign-in through Keycloak (under `/auth`): `docker compose -f deploy/compose.yaml --profile sso up -d --wait`. See [Members and sign-in](members-and-sign-in.md). OIDC providers (Entra ID, Google, Okta…) need no profile.
- **`observability`**, for logs, traces, metrics, dashboards and alerts: set `OTEL_EXPORTER_OTLP_ENDPOINT=http://alloy:4318` and `ALERT_EMAIL_TO` in `deploy/.env`, then `docker compose -f deploy/compose.yaml --profile observability up -d --wait`. Grafana answers at `https://<MLBPP_DOMAIN>/grafana` (user `admin`, password in `deploy/secrets/grafana_admin_password`). See [Observability](observability.md).
