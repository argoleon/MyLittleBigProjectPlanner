//! Consistency between the database and the object storage (L17-US05),
//! run by `api storage-check` after a restore and on demand.
//!
//! The database says which files must exist: the content of an attachment
//! once uploaded (its announced size once clean) and its thumbnail, a
//! portal logo's upload while scanned and its image once clean, a ready
//! list export. Every key a row names, whatever its state, is referenced.
//!
//! - **Missing**: a file that must exist and is not in the storage, or not
//!   at its size. The restore is not consistent: the command fails.
//! - **Orphan**: an object no row references (under a tenant's prefix or
//!   another), nor a queued deletion job names (the worker removes those).
//!   After a restore to a point in time, the files written after
//!   it, or removed before it and kept by the file backup, are orphans:
//!   `--delete-orphans` removes them, the application stopped.

use std::collections::{BTreeMap, HashSet};

use sqlx::{Connection, PgConnection};
use uuid::Uuid;

use crate::storage::{Storage, StorageError, StoredObject};

/// A file the database says exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedFile {
    pub key: String,
    /// Its size, when the database knows it for sure.
    pub size: Option<u64>,
}

/// What the rows of a tenant say about its files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TenantFiles {
    pub expected: Vec<ExpectedFile>,
    /// Every key a row names.
    pub referenced: HashSet<String>,
}

/// A file that must exist and does not, or not at its size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingFile {
    pub key: String,
    /// Its size in the storage, if it is there at another size.
    pub stored_size: Option<u64>,
    pub expected_size: Option<u64>,
}

/// The outcome of a check.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub tenants: usize,
    /// Files the database says exist.
    pub expected: usize,
    /// Objects in the storage.
    pub stored: usize,
    pub missing: Vec<MissingFile>,
    /// Keys of the objects no row references.
    pub orphans: Vec<String>,
    /// How many orphans were deleted (`--delete-orphans`).
    pub deleted_orphans: usize,
}

impl Report {
    /// The database and the storage agree: every file it names is there.
    pub fn is_consistent(&self) -> bool {
        self.missing.is_empty()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    #[error("database: {0}")]
    Database(#[from] sqlx::Error),
    #[error("storage: {0}")]
    Storage(#[from] StorageError),
}

/// Compares what the tenants' rows say with the objects of the storage.
pub fn compare(tenants: &BTreeMap<Uuid, TenantFiles>, stored: &[StoredObject]) -> Report {
    let sizes: BTreeMap<&str, u64> = stored.iter().map(|o| (o.key.as_str(), o.size)).collect();
    let mut missing = Vec::new();
    let mut expected = 0;
    for files in tenants.values() {
        for file in &files.expected {
            expected += 1;
            let stored_size = sizes.get(file.key.as_str()).copied();
            let at_size = match (stored_size, file.size) {
                (None, _) => false,
                (Some(_), None) => true,
                (Some(stored), Some(size)) => stored == size,
            };
            if !at_size {
                missing.push(MissingFile {
                    key: file.key.clone(),
                    stored_size,
                    expected_size: file.size,
                });
            }
        }
    }
    let orphans = stored
        .iter()
        .filter(|object| {
            let tenant = object
                .key
                .split_once('/')
                .and_then(|(tenant, _)| Uuid::parse_str(tenant).ok());
            !tenant
                .and_then(|tenant| tenants.get(&tenant))
                .is_some_and(|files| files.referenced.contains(&object.key))
        })
        .map(|object| object.key.clone())
        .collect();
    Report {
        tenants: tenants.len(),
        expected,
        stored: stored.len(),
        missing,
        orphans,
        deleted_orphans: 0,
    }
}

/// What the rows of the current tenant say about its files.
pub async fn files_of_tenant(conn: &mut PgConnection) -> Result<TenantFiles, sqlx::Error> {
    let mut files = TenantFiles::default();
    let attachments = sqlx::query!(r#"SELECT status, size, object_key, thumbnail_key FROM attachment"#)
        .fetch_all(&mut *conn)
        .await?;
    for row in attachments {
        match row.status.as_str() {
            // Uploaded, being scanned: the upload is there, at a size the
            // storage enforced when it was signed.
            "scanning" => files.expect(&row.object_key, None),
            // Its content, possibly shared with an earlier attachment of
            // the same content (deduplication), of the size checked.
            "clean" => files.expect(&row.object_key, u64::try_from(row.size).ok()),
            // Pending: not uploaded yet. Infected or rejected: removed.
            _ => {}
        }
        if let Some(thumbnail) = &row.thumbnail_key {
            files.expect(thumbnail, None);
        }
        files.reference(Some(&row.object_key));
        files.reference(row.thumbnail_key.as_deref());
    }
    let logos = sqlx::query!(r#"SELECT status, upload_key, image_key FROM portal_logo"#)
        .fetch_all(&mut *conn)
        .await?;
    for row in logos {
        match (row.status.as_str(), &row.image_key) {
            ("scanning", _) => files.expect(&row.upload_key, None),
            ("clean", Some(image)) => files.expect(image, None),
            _ => {}
        }
        files.reference(Some(&row.upload_key));
        files.reference(row.image_key.as_deref());
    }
    let exports = sqlx::query!(r#"SELECT object_key, size_bytes FROM list_export WHERE status = 'ready'"#)
        .fetch_all(&mut *conn)
        .await?;
    for row in exports {
        if let Some(key) = &row.object_key {
            files.expect(key, row.size_bytes.and_then(|size| u64::try_from(size).ok()));
            files.reference(Some(key));
        }
    }
    // Archives of the organization: known, but not expected, as the file
    // backup does not keep them (L18-US01).
    let archives =
        sqlx::query!("SELECT id, tenant_id FROM tenant_export WHERE status IN ('running', 'ready')")
            .fetch_all(&mut *conn)
            .await?;
    for archive in archives {
        files.reference(Some(&crate::storage::tenant_export_key(
            archive.tenant_id,
            archive.id,
        )));
    }
    // Objects a job is about to delete (an upload once its content is kept
    // elsewhere, a removed attachment's): known, the worker removes them.
    let queued = sqlx::query_scalar!(
        r#"
        SELECT jsonb_array_elements_text(payload -> 'keys') AS "key!"
        FROM job
        WHERE kind = $1 AND status IN ('queued', 'running')
        "#,
        crate::attachments::DELETE_OBJECTS_JOB
    )
    .fetch_all(&mut *conn)
    .await?;
    for key in &queued {
        files.reference(Some(key));
    }
    Ok(files)
}

impl TenantFiles {
    fn expect(&mut self, key: &str, size: Option<u64>) {
        self.expected.push(ExpectedFile {
            key: key.to_owned(),
            size,
        });
    }

    fn reference(&mut self, key: Option<&str>) {
        if let Some(key) = key {
            self.referenced.insert(key.to_owned());
        }
    }
}

/// Checks every tenant of the database reached by `owner_url` (the owner
/// role's, which lists the tenants) against `storage`; deletes the orphans
/// when asked.
pub async fn check(owner_url: &str, storage: &Storage, delete_orphans: bool) -> Result<Report, CheckError> {
    let mut conn = PgConnection::connect(owner_url).await?;
    let ids = sqlx::query_scalar!("SELECT id FROM tenant ORDER BY id")
        .fetch_all(&mut conn)
        .await?;
    let mut tenants = BTreeMap::new();
    for id in ids {
        let mut tx = conn.begin().await?;
        crate::db::set_tenant(&mut tx, id).await?;
        tenants.insert(id, files_of_tenant(&mut tx).await?);
        tx.rollback().await?;
    }
    let stored = storage.objects("").await?;
    let mut report = compare(&tenants, &stored);
    if delete_orphans {
        for key in &report.orphans {
            storage.delete(key).await?;
            report.deleted_orphans += 1;
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(key: &str, size: u64) -> StoredObject {
        StoredObject {
            key: key.to_owned(),
            size,
        }
    }

    fn tenant_files(expected: &[(&str, Option<u64>)], referenced: &[&str]) -> TenantFiles {
        TenantFiles {
            expected: expected
                .iter()
                .map(|(key, size)| ExpectedFile {
                    key: (*key).to_owned(),
                    size: *size,
                })
                .collect(),
            referenced: referenced.iter().map(|key| (*key).to_owned()).collect(),
        }
    }

    #[test]
    fn files_named_by_the_database_must_be_stored_at_their_size() {
        let tenant = Uuid::from_u128(1);
        let file = format!("{tenant}/files/a");
        let thumbnail = format!("{tenant}/thumbnails/a.png");
        let short = format!("{tenant}/files/b");
        let gone = format!("{tenant}/files/c");
        let tenants = BTreeMap::from([(
            tenant,
            tenant_files(
                &[
                    (&file, Some(10)),
                    (&thumbnail, None),
                    (&short, Some(10)),
                    (&gone, None),
                ],
                &[&file, &thumbnail, &short, &gone],
            ),
        )]);
        let stored = [object(&file, 10), object(&thumbnail, 3), object(&short, 4)];

        let report = compare(&tenants, &stored);

        assert_eq!(report.tenants, 1);
        assert_eq!(report.expected, 4);
        assert_eq!(report.stored, 3);
        assert_eq!(
            report.missing,
            vec![
                MissingFile {
                    key: short,
                    stored_size: Some(4),
                    expected_size: Some(10),
                },
                MissingFile {
                    key: gone,
                    stored_size: None,
                    expected_size: None,
                },
            ]
        );
        assert!(!report.is_consistent());
        assert!(report.orphans.is_empty());
    }

    #[test]
    fn objects_no_row_references_are_orphans_whatever_their_prefix() {
        let tenant = Uuid::from_u128(1);
        let other = Uuid::from_u128(2);
        let pending = format!("{tenant}/uploads/p");
        let written_after = format!("{tenant}/files/new");
        let of_a_deleted_tenant = format!("{other}/files/x");
        let tenants = BTreeMap::from([(tenant, tenant_files(&[], &[&pending]))]);
        let stored = [
            object(&pending, 1),
            object(&written_after, 1),
            object(&of_a_deleted_tenant, 1),
            object("not-a-tenant/file", 1),
            object("loose", 1),
        ];

        let report = compare(&tenants, &stored);

        assert!(report.is_consistent());
        assert_eq!(
            report.orphans,
            vec![
                written_after,
                of_a_deleted_tenant,
                "not-a-tenant/file".to_owned(),
                "loose".to_owned()
            ]
        );
    }

    #[test]
    fn a_key_of_another_tenant_does_not_count_as_referenced() {
        let tenant = Uuid::from_u128(1);
        let other = Uuid::from_u128(2);
        let key = format!("{other}/files/a");
        let tenants = BTreeMap::from([
            (tenant, tenant_files(&[], &[&key])),
            (other, tenant_files(&[], &[])),
        ]);

        let report = compare(&tenants, &[object(&key, 1)]);

        assert_eq!(report.orphans, vec![key]);
    }
}
