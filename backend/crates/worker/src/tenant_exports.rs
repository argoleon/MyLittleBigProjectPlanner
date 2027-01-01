//! Runs the exports of whole organizations (L18-US01), one at a time.
//!
//! Apart from the job queue: an export may last hours, during which the
//! other jobs must go on, and its lease is renewed as it runs. A worker that
//! stops leaves its export to another one once the lease expires; after
//! [`infra::tenant_exports::MAX_ATTEMPTS`] runs it fails for good.

use std::time::Duration;

use infra::email::{EMAIL_JOB, EmailJob, EmailMessage};
use infra::sqlx::PgPool;
use infra::storage::{Storage, tenant_export_key};
use infra::tenant_archive::{self, ArchiveError, Written};
use infra::tenant_exports::{self as repo, Claimed, KEPT_DAYS, MAX_ATTEMPTS};
use tokio_util::sync::CancellationToken;

use crate::Batch;

/// How often a requested export is looked for.
pub const EXPORTS_EVERY: Duration = Duration::from_secs(5);
/// How long an export is kept for a worker without news of it.
const LEASE: Duration = Duration::from_secs(2 * 60);
/// Expired exports removed at a time.
const EXPIRED_BATCH: i32 = 20;

/// Why a run ended without an archive.
#[derive(Debug)]
enum RunError {
    /// Worth another run.
    Failed(ArchiveError),
    /// Another worker has the export, or its organization was deleted.
    Lost,
}

impl<E: Into<ArchiveError>> From<E> for RunError {
    fn from(err: E) -> Self {
        Self::Failed(err.into())
    }
}

/// Runs the exports of every organization.
#[derive(Debug, Clone)]
pub struct TenantExporter {
    pool: PgPool,
    storage: Storage,
    /// `PUBLIC_URL`, with `{tenant}` in multi-tenant mode.
    public_url: Option<String>,
    worker_id: String,
    lease: Duration,
}

impl TenantExporter {
    pub fn new(pool: PgPool, storage: Storage, public_url: Option<String>) -> Self {
        Self {
            pool,
            storage,
            public_url,
            worker_id: format!("exporter-{}", infra::id::new_id().simple()),
            lease: LEASE,
        }
    }

    #[must_use]
    pub fn with_lease(mut self, lease: Duration) -> Self {
        self.lease = lease;
        self
    }

    /// Removes the expired exports, then runs the next one asked for.
    /// `Idle` when none was, or the database is unreachable (logged).
    pub async fn next(&self) -> Batch {
        if let Err(err) = self.remove_expired().await {
            tracing::warn!(error = %err, "expired organization exports not removed");
        }
        let claimed = match repo::claim(&self.pool, &self.worker_id, self.lease).await {
            Ok(Some(claimed)) => claimed,
            Ok(None) => return Batch::Idle,
            Err(err) => {
                tracing::warn!(error = %err, "cannot claim an organization export");
                return Batch::Idle;
            }
        };
        let (export, tenant) = (claimed.id, claimed.tenant_id);
        tracing::info!(%export, %tenant, attempt = claimed.attempt, "organization export started");
        match self.run(&claimed).await {
            Ok(written) => tracing::info!(
                target: "audit",
                %export,
                %tenant,
                bytes = written.bytes,
                rows = written.rows,
                files = written.files,
                "organization exported"
            ),
            Err(RunError::Lost) => {
                tracing::warn!(%export, %tenant, "organization export given up: no longer ours");
            }
            Err(RunError::Failed(err)) => {
                let retry_in = (claimed.attempt < MAX_ATTEMPTS)
                    .then(|| Duration::from_secs(60) * claimed.attempt.unsigned_abs());
                tracing::error!(%export, %tenant, error = %err, retried = retry_in.is_some(), "organization export failed");
                if let Err(err) = self.give_back(&claimed, retry_in).await {
                    tracing::warn!(error = %err, "cannot record the failed export: its lease will expire");
                }
            }
        }
        Batch::Processed
    }

    async fn run(&self, claimed: &Claimed) -> Result<Written, RunError> {
        let object = tenant_export_key(claimed.tenant_id, claimed.id);
        if let Some(earlier) = &claimed.upload_id {
            self.storage.abort_upload(&object, earlier).await?;
        }
        let upload = self.storage.start_upload(&object).await?;
        let outcome = self.write(claimed, &object, &upload).await;
        if outcome.is_err()
            && let Err(err) = self.storage.abort_upload(&object, &upload).await
        {
            tracing::warn!(error = %err, "parts of an unfinished export left in the storage");
        }
        let written = outcome?;
        if self.complete(claimed, &written).await? {
            return Ok(written);
        }
        // Another run owns the row: it writes the same object again. An
        // organization deleted meanwhile leaves nothing behind.
        if self.tenant_deleted(claimed).await? {
            self.storage.delete(&object).await?;
        }
        Err(RunError::Lost)
    }

    /// Writes the archive, renewing the lease meanwhile.
    async fn write(&self, claimed: &Claimed, object: &str, upload: &str) -> Result<Written, RunError> {
        let mut tx = infra::db::begin_tenant_tx(&self.pool, claimed.tenant_id).await?;
        let ours = repo::uploading(&mut tx, claimed.id, &self.worker_id, upload).await?;
        tx.commit().await?;
        if !ours {
            return Err(RunError::Lost);
        }
        let writing = tenant_archive::write(
            &self.pool,
            &self.storage,
            claimed.tenant_id,
            claimed.id,
            object,
            upload,
        );
        tokio::select! {
            written = writing => Ok(written?),
            () = self.keep_lease(claimed) => Err(RunError::Lost),
        }
    }

    /// Renews the lease until it is lost. A database error is not a loss:
    /// the next renewal may come in time.
    async fn keep_lease(&self, claimed: &Claimed) {
        loop {
            tokio::time::sleep(self.lease / 4).await;
            let renewed = async {
                let mut tx = infra::db::begin_tenant_tx(&self.pool, claimed.tenant_id).await?;
                let ours = repo::renew(&mut tx, claimed.id, &self.worker_id, self.lease).await?;
                tx.commit().await?;
                Ok::<bool, infra::sqlx::Error>(ours)
            }
            .await;
            match renewed {
                Ok(true) => {}
                Ok(false) => return,
                Err(err) => tracing::warn!(error = %err, "lease of an organization export not renewed"),
            }
        }
    }

    /// Marks the export ready and tells its requester, together.
    async fn complete(&self, claimed: &Claimed, written: &Written) -> Result<bool, infra::sqlx::Error> {
        let mut tx = infra::db::begin_tenant_tx(&self.pool, claimed.tenant_id).await?;
        if !repo::complete(&mut tx, claimed.id, &self.worker_id, written).await? {
            return Ok(false);
        }
        if let Some(requester) = repo::requester(&mut tx, claimed.id).await? {
            let tenant = repo::current(&mut tx, claimed.id).await?;
            // Its page: the organization's administration, or the platform's
            // on a tenant where that super admin signs in.
            let page = if tenant.by_platform {
                repo::platform_slug(&mut tx, claimed.id)
                    .await?
                    .map(|slug| (slug, format!("/platform/organizations/{}", claimed.tenant_id)))
            } else {
                Some((tenant.slug, "/admin/export".to_owned()))
            };
            let email = EmailJob {
                to: requester.email,
                locale: requester.locale,
                message: EmailMessage::TenantExportReady {
                    tenant_name: tenant.name,
                    link: self
                        .public_url
                        .as_ref()
                        .zip(page)
                        .map(|(url, (slug, path))| format!("{}{path}", url.replace("{tenant}", &slug))),
                    valid_days: i64::from(KEPT_DAYS),
                },
            };
            match serde_json::to_value(&email) {
                Ok(payload) => {
                    infra::jobs::enqueue(&mut tx, EMAIL_JOB, &payload).await?;
                }
                Err(err) => tracing::error!(error = %err, "email of an export not written"),
            }
        }
        tx.commit().await?;
        Ok(true)
    }

    async fn tenant_deleted(&self, claimed: &Claimed) -> Result<bool, infra::sqlx::Error> {
        let mut tx = infra::db::begin_tenant_tx(&self.pool, claimed.tenant_id).await?;
        let deleted = repo::tenant_deleted(&mut tx).await?;
        tx.commit().await?;
        Ok(deleted)
    }

    async fn give_back(
        &self,
        claimed: &Claimed,
        retry_in: Option<Duration>,
    ) -> Result<(), infra::sqlx::Error> {
        let mut tx = infra::db::begin_tenant_tx(&self.pool, claimed.tenant_id).await?;
        repo::give_back(&mut tx, claimed.id, &self.worker_id, retry_in).await?;
        tx.commit().await
    }

    /// Deletes the archives whose retention is over; how many.
    pub async fn remove_expired(&self) -> Result<usize, ArchiveError> {
        let expired = repo::expired(&self.pool, EXPIRED_BATCH).await?;
        for export in &expired {
            let object = tenant_export_key(export.tenant_id, export.id);
            if let Some(upload) = &export.upload_id {
                self.storage.abort_upload(&object, upload).await?;
            }
            // The file first: the row is what makes it found again.
            self.storage.delete(&object).await?;
            let mut tx = infra::db::begin_tenant_tx(&self.pool, export.tenant_id).await?;
            repo::delete(&mut tx, export.id).await?;
            tx.commit().await?;
            tracing::info!(export = %export.id, tenant = %export.tenant_id, "organization export expired");
        }
        Ok(expired.len())
    }
}

/// Runs the exports until `token` is cancelled. One under way is then given
/// up: another worker takes it once its lease expires.
pub async fn run_exports(exporter: TenantExporter, token: CancellationToken, every: Duration) {
    loop {
        let batch = tokio::select! {
            () = token.cancelled() => return,
            batch = exporter.next() => batch,
        };
        if batch == Batch::Idle {
            tokio::select! {
                () = token.cancelled() => return,
                () = tokio::time::sleep(every) => {}
            }
        }
    }
}
