# Exporting an organization

[Operations guide](README.md) › Exporting an organization

An organization can be exported as a whole: to hand its data over (portability, GDPR), or to keep it before deleting the organization (specification §3 and §14).

## Asking for an export

- **An organization admin**, in **Administration** › **Export**, for their own organization.
- **The platform super admin**, for any organization, in **Platform** › **Organizations** › the organization › **Export**, or through the API:
  1. `POST /api/v1/platform/tenants/{id}/exports` queues the export (`202`).
  2. `GET /api/v1/platform/tenants/{id}/exports` says where it stands: `queued`, `running`, `ready` or `failed`.
  3. `GET /api/v1/platform/tenants/{id}/exports/{exportId}/file` downloads the archive once it is ready.

The worker writes the archive in the background, one export at a time, then emails whoever asked for it. An organization has one export under way at most (`409 tenant_export.in_progress`). A run that fails is tried again twice, then the export is `failed`: the worker's logs say why.

API tokens and applications cannot export an organization: it takes a session. Every request and every download is logged with the `audit` log target.

## Retention

The last archive of an organization is kept **7 days**, in the object storage, then deleted; a new archive replaces it. The file backup drops it the next day, without setting it aside as it does with other deleted files.

**Before deleting an organization**, export it and download the archive: the archive is deleted with the organization.

The archive holds personal data and the confidential projects. Keep it encrypted, limit who can read it, and delete it once it has served.

## What the archive holds

A ZIP file, `<slug>-export-<date>.zip`:

| Path | Content |
| --- | --- |
| `manifest.json` | The format (`mlbpp.tenant-export.v1`), the version of the application, the organization, the time of the export; for each table, its rows, its size and its SHA-256; what was left out, and why |
| `data/<table>.jsonl` | One table of the database, one JSON object per line: projects, tickets, comments, history, workload, time entries, members, settings… |
| `files/attachments/<id>/<name>` | The attachments the antivirus found clean; `<id>` is their `id` in `data/attachment.jsonl` |
| `files/logos/<id>.png` | The logos of the portals |

- The data is read at one instant, given by `snapshotAt`: what changes during the export is not in it. A file deleted meanwhile is listed under `missing` in the manifest.
- Dates and times are in UTC, in ISO 8601 format.
- No secret is exported: neither passwords, nor two-step verification, nor tokens, nor the secrets of identity providers and applications. What the application computes again (workload totals, search index) and its temporary data are left out too.
- The accounts are those of the organization's members. Their other organizations do not appear.

The archive is meant to be read by other tools. The application does not import it: to restore an installation, use the [backups](backup-and-restore.md).
