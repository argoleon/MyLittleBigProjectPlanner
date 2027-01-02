# Data protection (GDPR)

[Operations guide](README.md) › Data protection

What the application keeps, for how long, and what the operator must know to answer the people whose data it holds (specification §14). The organization running the installation is the controller of that data.

## Retention

| Data | Kept | Setting |
| --- | --- | --- |
| Business data (tickets, comments, time, attachments…) | Without limit, until deleted by the users or the organization | |
| Technical logs, which hold client IP addresses | 6 months by default in Loki (profile `observability`), then deleted; on the host, rotated by size | `LOG_RETENTION`; `LOG_MAX_SIZE`, `LOG_MAX_FILES` |
| Traces and metrics | 14 and 15 days (profile `observability`) | `TRACE_RETENTION`, `PROMETHEUS_RETENTION` |
| Rate limits and sign-in attempts per address (Valkey) | The time of their window, one hour at most | |
| Sessions (Valkey) | Until they end: 8 hours idle, 3 days at most | `SESSION_IDLE_MINUTES`, `SESSION_MAX_AGE_HOURS` |
| Personal data exports | 15 minutes | |
| List exports (CSV, Excel) | 24 hours | |
| Tickets read by an import, before they are created | Until the import completes or is given up; 30 days after its last change at most | |
| Names and emails of the people of an import | With the import, in its mapping and its report | |
| Archive of a whole organization | 7 days, the last one only | |
| Database backups | `BACKUP_RETENTION_FULL` weeks (4), plus up to a week | `BACKUP_RETENTION_FULL` |
| Deleted files, in the file backup | `FILES_BACKUP_RETENTION_DAYS` days (35) | `FILES_BACKUP_RETENTION_DAYS` |

The database holds no IP address. Keep `LOG_RETENTION` limited: 6 months follows the CNIL's recommendation for such logs.

## Right of access

Members export their personal data as JSON in My account: the worker gathers it, and it can be downloaded for 15 minutes.

## Portability of an organization

An organization admin, or the platform super admin, exports all the data and files of an organization in one archive, without any secret: see [Exporting an organization](organization-export.md).

## Right to erasure

Erasure anonymizes the account: its name, email, password, preferences and personal themes are removed, it leaves every organization, and its author appears as "Deleted user #N" from then on, history included. The content is kept, unless the person asks to delete their comments too.

- **By the member**, in My account: with their password, or, for an account without one, after signing in through their organization less than 10 minutes before, and their email typed.
- **By a tenant admin**, in Administration › Members: removes the member from that organization only.
- **By the platform super admin**, for a global account: **Platform** › **Accounts**, find it by its email, then **Erase the account** (`POST /api/v1/platform/accounts/{id}/erasure`). Looking an account up is logged with the `audit` log target.

Every erasure is logged with the `audit` log target.

An import keeps the names of the authors who have no account here, on their comments, time entries and files. There is no account to erase for them: delete what bears their name. Mapping them to a member before the import avoids it.

## What stays in backups

**Erased or deleted data remains in the backups until they rotate.** The database backups keep it for `BACKUP_RETENTION_FULL` weeks, a little over a month with the defaults; the file backup keeps deleted files `FILES_BACKUP_RETENTION_DAYS` days (35). Tell the people who ask for erasure about this delay. The backups are encrypted and only the operator can read them.

After a restore, an account erased after the backup's time comes back. Erase it again: the audit log (`audit` target, kept with the logs) lists the erasures since.

## Deleting an organization

When the platform super admin deletes an organization, it stops answering at once, then the worker removes all its data in the background, and the accounts that belonged to it only. Its data also stays in the backups until they rotate. To keep a copy, [export the organization](organization-export.md) and download the archive first: it is deleted with the organization.
