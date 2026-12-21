# Deployment

The whole stack runs with Docker Compose on one machine. The operations guide covers installation, configuration, upgrades, backups and the rest: [English](../docs/en/operations/README.md), [français](../docs/fr/operations/README.md).

## Quick start

```sh
cp deploy/.env.example deploy/.env       # set MLBPP_DOMAIN, MLBPP_VERSION, ACME_EMAIL, MAIL_FROM, BOOTSTRAP_ADMIN_EMAIL
deploy/scripts/generate-secrets.sh       # then write the SMTP server's URL to deploy/secrets/smtp_url
docker compose -f deploy/compose.yaml up -d --wait
```

Sign in at `https://<MLBPP_DOMAIN>` as `BOOTSTRAP_ADMIN_EMAIL`, with the password of `deploy/secrets/bootstrap_admin_password`. Details: [Installation](../docs/en/operations/installation.md).

| File | Use |
| --- | --- |
| `compose.yaml` | Production stack, with the optional profiles `sso` and `observability` |
| `.env.example` | Every variable, with its default ([reference](../docs/en/operations/configuration.md)) |
| `scripts/generate-secrets.sh` | Creates the secret files of `secrets/` |
| `scripts/restore.sh` | Restores the database and the files from their backups ([Backups and restore](../docs/en/operations/backup-and-restore.md)) |
| `observability/` | Configuration of the `observability` profile |
| `compose.local.yaml` | Override running the same stack on a development machine (images built from the sources, self-signed certificate) |
| `compose.dev.yaml` | Development environment: toolchain containers, live reload (`just dev`); see `CLAUDE.md` |
| `docker/*.Dockerfile` | Production images |
| `tests/` | Tests of the images and of the stack |

## Running the stack locally

```sh
just compose-up        # builds the images, starts the stack: https://localhost:18443 (or https://127.0.0.1:18443)
just compose-test      # smoke, backup, scaling and profile tests
just images-test       # image tests and SBOMs
just restore-drill     # restore drill (replaces the local stack's data)
just docs-screenshots  # user guide screenshots, on a stack started empty (demo data)
just compose-down      # stops it (data kept); just compose-reset deletes the data
```

Emails are caught by Mailpit instead of being sent: read them on http://localhost:18026. The browser shows a certificate warning: Traefik's default certificate is self-signed.
