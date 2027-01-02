//! The archive of a whole organization (specification §3 and §14, L18-US01):
//! a ZIP file streamed to the object storage in parts, so that memory stays
//! bounded whatever the size of the organization.
//!
//! - `data/<table>.jsonl`: one JSON object per row, for every table of
//!   [`EXPORTED`], read in one consistent snapshot.
//! - `files/attachments/<id>/<name>` and `files/logos/<id>.png`: the files
//!   checked by the antivirus.
//! - `manifest.json`, last: the format's version, the organization, and the
//!   rows, bytes and SHA-256 of each table.
//!
//! Every table with a `tenant_id` is either in [`EXPORTED`] or in
//! [`EXCLUDED`], with why: a test compares both lists with the database, so
//! a new table must join one. Secrets never leave: [`Table::without`] names
//! the columns left out, and the same test refuses a binary or secret-looking
//! column that would go.

use std::io::Write;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_util::TryStreamExt;
use http_body_util::BodyExt;
use hyper::body::Bytes;
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::postgres::{PgConnection, PgPool};
use sqlx::{AssertSqlSafe, Row};
use time::OffsetDateTime;
use uuid::Uuid;
use zip::write::{SimpleFileOptions, StreamWriter};
use zip::{CompressionMethod, ZipWriter};

use crate::storage::{Storage, StorageError};

/// Version of the archive's format, for whoever reads it later.
pub const FORMAT: &str = "mlbpp.tenant-export.v1";

/// Size of the first parts sent to the storage. It grows every
/// [`PARTS_PER_STEP`] parts, so that the 10,000 parts the storage accepts
/// hold about 460 GB.
const PART_BYTES: usize = 8 * 1024 * 1024;
const PARTS_PER_STEP: usize = 1_000;
const MAX_PARTS: usize = 10_000;
/// Files looked up at a time.
const FILES_PAGE: i64 = 500;
/// How long the storage may stay silent in the middle of a file.
const READ_TIMEOUT: Duration = Duration::from_secs(60);
/// Longest file name kept in the archive, in bytes.
const MAX_NAME_BYTES: usize = 150;

/// A table of the archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Table {
    pub name: &'static str,
    /// Columns left out: secrets, and what only the application uses.
    pub without: &'static [&'static str],
}

const fn all(name: &'static str) -> Table {
    Table { name, without: &[] }
}

const fn without(name: &'static str, without: &'static [&'static str]) -> Table {
    Table { name, without }
}

/// The tables of the archive: the organization, its members' accounts, then
/// every table holding its data.
pub const EXPORTED: &[Table] = &[
    all("tenant"),
    // The accounts of its members only (row-level security).
    without("account", &["password_hash", "password_changed_at"]),
    all("absence"),
    all("anonymous_requester"),
    without("api_token", &["lookup", "secret_hash"]),
    all("assignment"),
    all("assignment_segment"),
    without("attachment", &["object_key", "thumbnail_key"]),
    all("audit_log"),
    all("automation_identity"),
    all("automation_off"),
    all("automation_rule"),
    all("automation_run"),
    all("board"),
    all("board_column"),
    all("board_rank"),
    all("calendar"),
    all("calendar_exception"),
    all("capacity_pattern"),
    without("comment", &["search_vector"]),
    all("config_migration"),
    all("dashboard"),
    all("dashboard_home"),
    all("dashboard_last_viewed"),
    all("dashboard_share"),
    all("data_import"),
    all("data_import_project"),
    all("erased_member"),
    without("external_ref", &["source_hash"]),
    without("external_source", &["secret_ciphertext", "secret_nonce"]),
    all("external_value"),
    all("field_def"),
    all("field_rule"),
    all("forced_overload"),
    all("gadget"),
    all("group"),
    all("group_member"),
    without("import_connection", &["secret_ciphertext", "secret_nonce"]),
    without("invitation", &["token_hash"]),
    without("issue", &["search_vector"]),
    all("issue_fix_version"),
    all("issue_key_alias"),
    all("issue_link"),
    all("issue_type"),
    all("issue_watcher"),
    all("membership"),
    all("node"),
    all("node_edge"),
    all("node_owner"),
    all("node_role_grant"),
    all("notification"),
    all("notification_rule"),
    without("oauth_client", &["secret_hash"]),
    all("oauth_grant"),
    without(
        "oidc_provider",
        &["client_secret_ciphertext", "client_secret_nonce"],
    ),
    all("portal"),
    all("portal_email_template"),
    without("portal_invitation", &["token_hash"]),
    without("portal_logo", &["upload_key", "image_key"]),
    all("portal_status_label"),
    all("project_config"),
    all("project_config_change"),
    all("project_config_version"),
    all("project_issue_counter"),
    all("recurring_series"),
    all("reference_item"),
    all("request_type"),
    all("resource"),
    all("role"),
    all("saved_filter"),
    all("saved_filter_group"),
    all("screen"),
    all("series_assignment"),
    all("service_account"),
    all("sprint"),
    all("sprint_issue"),
    all("team"),
    all("team_member"),
    all("tenant_auth_policy"),
    all("theme"),
    all("theme_choice"),
    all("theme_default"),
    all("time_entry"),
    all("time_slot"),
    without("tracking_link", &["token_hash"]),
    all("version"),
    all("workflow"),
    all("workflow_status"),
    all("workflow_transition"),
    all("workload_conflict"),
];

const COMPUTED: &str = "computed from the other tables";
const QUEUE: &str = "work in progress of the application";
const TEMPORARY: &str = "temporary, deleted after a few days";
const SECRET: &str = "short-lived secrets";

/// The tables with a `tenant_id` left out of the archive, and why.
pub const EXCLUDED: &[(&str, &str)] = &[
    ("automation_slot", QUEUE),
    ("bulk_action", TEMPORARY),
    ("bulk_action_item", TEMPORARY),
    ("data_import_file", TEMPORARY),
    ("data_import_item", TEMPORARY),
    ("idempotency_key", TEMPORARY),
    ("job", QUEUE),
    ("job_turn", QUEUE),
    ("late_ticket_round", QUEUE),
    ("list_export", TEMPORARY),
    ("load_aggregate", COMPUTED),
    ("load_aggregate_project", COMPUTED),
    ("load_aggregate_stale", QUEUE),
    ("magic_link", SECRET),
    ("node_aggregate", COMPUTED),
    ("node_aggregate_stale", QUEUE),
    ("node_closure", COMPUTED),
    ("oauth_access_token", SECRET),
    ("oauth_code", SECRET),
    ("oauth_refresh_token", SECRET),
    ("outbox_event", QUEUE),
    ("password_reset", SECRET),
    ("portal_sign_up", SECRET),
    ("project_figure", COMPUTED),
    ("project_ticket_stale", QUEUE),
    ("resource_day_load", COMPUTED),
    ("search_word", COMPUTED),
    ("tenant_export", TEMPORARY),
];

/// Why an archive could not be written.
#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    #[error("database: {0}")]
    Database(#[from] sqlx::Error),
    #[error("storage: {0}")]
    Storage(#[from] StorageError),
    #[error("archive: {0}")]
    File(String),
}

impl From<zip::result::ZipError> for ArchiveError {
    fn from(err: zip::result::ZipError) -> Self {
        Self::File(err.to_string())
    }
}

impl From<std::io::Error> for ArchiveError {
    fn from(err: std::io::Error) -> Self {
        Self::File(err.to_string())
    }
}

/// An archive written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Written {
    pub bytes: u64,
    pub rows: u64,
    pub files: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Manifest<'a> {
    format: &'static str,
    application_version: &'static str,
    export_id: Uuid,
    organization: Organization,
    /// When the data was read: later changes are not in the archive.
    #[serde(with = "time::serde::rfc3339")]
    snapshot_at: OffsetDateTime,
    tables: &'a [TableEntry],
    attachments: FileEntries,
    logos: FileEntries,
    left_out: Vec<LeftOut>,
}

#[derive(Debug, Serialize)]
struct Organization {
    id: Uuid,
    slug: String,
    name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TableEntry {
    table: &'static str,
    path: String,
    rows: u64,
    bytes: u64,
    sha256: String,
    columns_left_out: &'static [&'static str],
}

#[derive(Debug, Default, Serialize)]
struct FileEntries {
    files: u64,
    bytes: u64,
    /// Those the storage did not have, deleted since the snapshot.
    missing: Vec<Uuid>,
}

#[derive(Debug, Serialize)]
struct LeftOut {
    table: &'static str,
    reason: &'static str,
}

/// What the ZIP writer produced and the storage does not have yet.
#[derive(Debug, Clone, Default)]
struct Pending(Arc<Mutex<Vec<u8>>>);

impl Pending {
    fn len(&self) -> usize {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl Write for Pending {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The size of the part after `sent` ones.
const fn part_size(sent: usize) -> usize {
    PART_BYTES * (1 + sent / PARTS_PER_STEP)
}

/// A ZIP file sent to the storage part by part as it is written.
struct Archive<'a> {
    storage: &'a Storage,
    key: &'a str,
    upload: &'a str,
    zip: ZipWriter<StreamWriter<Pending>>,
    pending: Pending,
    etags: Vec<String>,
    bytes: u64,
    modified: zip::DateTime,
}

impl<'a> Archive<'a> {
    fn new(storage: &'a Storage, key: &'a str, upload: &'a str, at: OffsetDateTime) -> Self {
        let pending = Pending::default();
        let modified = u16::try_from(at.year())
            .ok()
            .and_then(|year| {
                zip::DateTime::from_date_and_time(
                    year,
                    at.month().into(),
                    at.day(),
                    at.hour(),
                    at.minute(),
                    at.second(),
                )
                .ok()
            })
            .unwrap_or_default();
        Self {
            storage,
            key,
            upload,
            zip: ZipWriter::new_stream(pending.clone()),
            pending,
            etags: Vec::new(),
            bytes: 0,
            modified,
        }
    }

    /// Starts the file `path`; `compressed` for text, not for attachments,
    /// most of which already are.
    fn start(&mut self, path: &str, compressed: bool) -> Result<(), ArchiveError> {
        let method = if compressed {
            CompressionMethod::Deflated
        } else {
            CompressionMethod::Stored
        };
        let options = SimpleFileOptions::default()
            .compression_method(method)
            .last_modified_time(self.modified)
            // Its size is not known yet: it may pass 4 GiB.
            .large_file(true);
        self.zip.start_file(path, options)?;
        Ok(())
    }

    async fn write(&mut self, content: &[u8]) -> Result<(), ArchiveError> {
        self.zip.write_all(content)?;
        if self.pending.len() >= part_size(self.etags.len()) {
            self.send().await?;
        }
        Ok(())
    }

    async fn send(&mut self) -> Result<(), ArchiveError> {
        if self.etags.len() >= MAX_PARTS {
            return Err(ArchiveError::File("larger than the storage accepts".to_owned()));
        }
        let number = u16::try_from(self.etags.len() + 1)
            .map_err(|_| ArchiveError::File("too many parts".to_owned()))?;
        let part = self.pending.take();
        self.bytes += part.len() as u64;
        let etag = self
            .storage
            .upload_part(self.key, self.upload, number, Bytes::from(part))
            .await?;
        self.etags.push(etag);
        Ok(())
    }

    /// Ends the archive; its size.
    async fn finish(mut self) -> Result<u64, ArchiveError> {
        // The end of the archive goes to `pending` as well.
        let zip = std::mem::replace(&mut self.zip, ZipWriter::new_stream(Pending::default()));
        zip.finish()?;
        if self.pending.len() > 0 {
            self.send().await?;
        }
        self.storage
            .finish_upload(self.key, self.upload, &self.etags)
            .await?;
        Ok(self.bytes)
    }
}

/// The query of the rows of `table`, as JSON. Names come from the constants
/// above, never from a request.
fn rows_query(table: &Table) -> String {
    let left_out = if table.without.is_empty() {
        String::new()
    } else {
        format!(" - '{{{}}}'::text[]", table.without.join(","))
    };
    format!(
        r#"SELECT (to_jsonb(t){left_out})::text FROM "{}" AS t"#,
        table.name
    )
}

/// `name`, safe as the last part of a path in the archive: no separator, no
/// control character, no `..`, of a reasonable length (its extension kept).
fn safe_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    // Windows drops leading and trailing dots and spaces.
    let clean = clean.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if clean.is_empty() {
        return "file".to_owned();
    }
    if clean.len() <= MAX_NAME_BYTES {
        return clean.to_owned();
    }
    let extension = clean
        .rsplit_once('.')
        .map(|(_, extension)| extension)
        .filter(|extension| extension.len() <= 10)
        .map(|extension| format!(".{extension}"))
        .unwrap_or_default();
    let mut end = MAX_NAME_BYTES - extension.len();
    while !clean.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{extension}", &clean[..end])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

async fn write_table(
    conn: &mut PgConnection,
    archive: &mut Archive<'_>,
    table: &Table,
) -> Result<TableEntry, ArchiveError> {
    let path = format!("data/{}.jsonl", table.name);
    archive.start(&path, true)?;
    let mut digest = Sha256::new();
    let (mut rows, mut bytes) = (0_u64, 0_u64);
    // Read row by row: a table never sits in memory.
    let mut stream = sqlx::query(AssertSqlSafe(rows_query(table))).fetch(conn);
    while let Some(row) = stream.try_next().await? {
        let mut line: String = row.try_get(0)?;
        line.push('\n');
        digest.update(line.as_bytes());
        rows += 1;
        bytes += line.len() as u64;
        archive.write(line.as_bytes()).await?;
    }
    Ok(TableEntry {
        table: table.name,
        path,
        rows,
        bytes,
        sha256: hex(&digest.finalize()),
        columns_left_out: table.without,
    })
}

/// A file to copy: its id, its key in the storage, its name.
struct StoredFile {
    id: Uuid,
    key: String,
    name: String,
}

/// Copies `file` to `path` in the archive.
async fn write_file(
    archive: &mut Archive<'_>,
    entries: &mut FileEntries,
    file: &StoredFile,
    path: &str,
) -> Result<(), ArchiveError> {
    let Some(mut body) = archive.storage.read(&file.key).await? else {
        entries.missing.push(file.id);
        return Ok(());
    };
    archive.start(path, false)?;
    loop {
        let frame = tokio::time::timeout(READ_TIMEOUT, body.frame())
            .await
            .map_err(|_| StorageError::Timeout)?;
        let Some(frame) = frame else { break };
        let frame = frame.map_err(|e| StorageError::Request(e.to_string()))?;
        if let Some(data) = frame.data_ref() {
            entries.bytes += data.len() as u64;
            archive.write(data).await?;
        }
    }
    entries.files += 1;
    Ok(())
}

/// The clean attachments of `tenant` that existed at `at`, after `after`.
/// Read in transactions of their own: copying the files may last hours,
/// during which no snapshot must hold back the database's cleaning.
async fn attachments_after(
    pool: &PgPool,
    tenant: Uuid,
    at: OffsetDateTime,
    after: Option<Uuid>,
) -> Result<Vec<StoredFile>, sqlx::Error> {
    let mut tx = crate::db::begin_tenant_tx(pool, tenant).await?;
    let files = sqlx::query_as!(
        StoredFile,
        r#"
        SELECT id, object_key AS key, name FROM attachment
        WHERE status = 'clean' AND created_at <= $1 AND ($2::uuid IS NULL OR id > $2)
        ORDER BY id
        LIMIT $3
        "#,
        at,
        after,
        FILES_PAGE
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(files)
}

/// Writes the archive of `tenant`, the export `export`, as the upload
/// `upload` of `key`.
pub async fn write(
    pool: &PgPool,
    storage: &Storage,
    tenant: Uuid,
    export: Uuid,
    key: &str,
    upload: &str,
) -> Result<Written, ArchiveError> {
    // One snapshot for every table, whatever is written meanwhile. Its level
    // must be set before anything is read.
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SET LOCAL statement_timeout = 0")
        .execute(&mut *tx)
        .await?;
    crate::db::set_tenant(&mut tx, tenant).await?;
    let organization = sqlx::query!(
        r#"SELECT id, slug, name, now() AS "at!" FROM tenant WHERE id = $1"#,
        tenant
    )
    .fetch_one(&mut *tx)
    .await?;
    let snapshot_at = organization.at;

    let mut archive = Archive::new(storage, key, upload, snapshot_at);
    let mut tables = Vec::with_capacity(EXPORTED.len());
    for table in EXPORTED {
        tables.push(write_table(&mut tx, &mut archive, table).await?);
    }
    let stored_logos = sqlx::query_as!(
        StoredFile,
        r#"
        SELECT id, image_key AS "key!", id::text AS "name!" FROM portal_logo
        WHERE status = 'clean' AND image_key IS NOT NULL
        "#
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;

    let mut logos = FileEntries::default();
    for logo in &stored_logos {
        let path = format!("files/logos/{}.png", logo.name);
        write_file(&mut archive, &mut logos, logo, &path).await?;
    }
    let mut attachments = FileEntries::default();
    let mut after = None;
    loop {
        let page = attachments_after(pool, tenant, snapshot_at, after).await?;
        let Some(last) = page.last() else { break };
        after = Some(last.id);
        for file in &page {
            let path = format!("files/attachments/{}/{}", file.id, safe_name(&file.name));
            write_file(&mut archive, &mut attachments, file, &path).await?;
        }
    }

    let rows = tables.iter().map(|t| t.rows).sum();
    let files = logos.files + attachments.files;
    let manifest = Manifest {
        format: FORMAT,
        application_version: env!("CARGO_PKG_VERSION"),
        export_id: export,
        organization: Organization {
            id: organization.id,
            slug: organization.slug,
            name: organization.name,
        },
        snapshot_at,
        tables: &tables,
        attachments,
        logos,
        left_out: EXCLUDED
            .iter()
            .map(|(table, reason)| LeftOut { table, reason })
            .collect(),
    };
    let manifest = serde_json::to_vec_pretty(&manifest).map_err(|e| ArchiveError::File(e.to_string()))?;
    archive.start("manifest.json", true)?;
    archive.write(&manifest).await?;
    let bytes = archive.finish().await?;
    Ok(Written { bytes, rows, files })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_is_read_without_the_columns_left_out() {
        assert_eq!(
            rows_query(&all("group")),
            r#"SELECT (to_jsonb(t))::text FROM "group" AS t"#
        );
        assert_eq!(
            rows_query(&without("api_token", &["lookup", "secret_hash"])),
            r#"SELECT (to_jsonb(t) - '{lookup,secret_hash}'::text[])::text FROM "api_token" AS t"#
        );
    }

    #[test]
    fn a_file_name_never_leaves_its_folder() {
        assert_eq!(safe_name("Plan été v2.pdf"), "Plan été v2.pdf");
        assert_eq!(safe_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(safe_name("..\\x\u{0}.txt"), "_x_.txt");
        for empty in ["", "..", " . "] {
            assert_eq!(safe_name(empty), "file");
        }
        let long = safe_name(&format!("{}.docx", "é".repeat(200)));
        assert!(long.len() <= MAX_NAME_BYTES && long.ends_with(".docx"), "{long}");
    }

    #[test]
    fn the_parts_of_an_archive_hold_hundreds_of_gigabytes() {
        assert_eq!(part_size(0), PART_BYTES);
        assert_eq!(part_size(PARTS_PER_STEP), 2 * PART_BYTES);
        let total: u64 = (0..MAX_PARTS).map(|sent| part_size(sent) as u64).sum();
        assert!(total > 450_000_000_000, "{total}");
    }

    #[test]
    fn a_table_is_listed_once() {
        let mut names: Vec<&str> = EXPORTED
            .iter()
            .map(|t| t.name)
            .chain(EXCLUDED.iter().map(|(name, _)| *name))
            .collect();
        let listed = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), listed);
    }
}
