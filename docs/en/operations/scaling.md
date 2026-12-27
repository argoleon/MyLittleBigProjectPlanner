# Scaling and attachments

[Operations guide](README.md) › Scaling and attachments

## More instances

```sh
docker compose -f deploy/compose.yaml up -d --wait --scale api=3 --scale worker=2
```

Traefik finds the new instances, checks their health and spreads the requests across them. The `api`, `worker`, `mcp` and `web` services hold no state: sessions are in Valkey, jobs in PostgreSQL. Workers take jobs with `SKIP LOCKED`, so any number of them can run without doing a job twice. Pass the same `--scale` options on every later `up`, or Compose goes back to one instance.

Each `api` or `worker` instance opens up to `DATABASE_MAX_CONNECTIONS` connections (10). PostgreSQL accepts 100: keep the total under it, or put a connection pooler (PgBouncer) in front of PostgreSQL.

On one machine, the processors are usually the limit before the number of instances: in the load test of the specification, PostgreSQL used most of them. See [the load tests](../developer-guide/load-tests.md) for the measures.

## Attachments

Files attached to tickets live in SeaweedFS, an S3-compatible storage (volume `seaweedfs-data`); the database keeps what describes them.

- **Upload and download.** Browsers send and fetch files with signed links, never through the API. The links are paths on the address the browser uses, `/mlbpp-attachments/…` (`S3_BUCKET`), signed for that host: Traefik routes that prefix to SeaweedFS, which checks every signature and refuses anonymous requests. A proxy in front of Traefik must keep the `Host` header. Files are always served as downloads, with headers that keep them from running on the application's address.
- **Antivirus.** The worker sends each upload to ClamAV; a file can be downloaded only once found clean, and an infected file's content is deleted. On its first start, ClamAV downloads its signatures (a few minutes): uploads stay "Scanning" meanwhile, then are scanned.
- **Limits.** `ATTACHMENT_MAX_BYTES` (50 MB by default, at most 100 MB) and each organization's storage quota, set by the super admin, are checked before an upload starts. The same file uploaded twice in an organization is stored once.
- **Backup.** The `files-backup` service copies every file as it is written: see [Backups and restore](backup-and-restore.md).

## Another S3 storage

To keep the files in another S3-compatible storage, set `S3_ENDPOINT`, `S3_BUCKET`, `S3_REGION` and the keys on `api`, `worker` and `storage-check` in an override file, and route `/<S3_BUCKET>/` to that storage in the reverse proxy, keeping the `Host` header. The `files-backup` service only copies SeaweedFS: back up the other storage with its own tools, keeping deleted files at least as long as the database backups.
