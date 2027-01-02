//! Runs the jobs of the queue (`infra::jobs`).
//!
//! Each claimed job runs in a transaction of its tenant (row-level security
//! applies, as in the API). On success the transaction commits and the job
//! is removed; on failure the transaction rolls back and the job is retried
//! with an exponential backoff (`domain::jobs`), or fails for good.
//!
//! A job runs at least once: a worker that dies after a job's side effect
//! (an email sent) but before recording it lets another worker run it again
//! once the lease expires. Handlers keep that in mind.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use domain::jobs::{AfterFailure, after_failure};
use infra::aggregates::AGGREGATE_JOB;
use infra::attachments::{
    AttachmentJob, DELETE_OBJECTS_JOB, DeleteObjects, EXPIRE_JOB, SCAN_JOB, ScanError, Scanned,
};
use infra::automation_runs::{self, EventJob as AutomationEventJob, ScheduleJob as AutomationScheduleJob};
use infra::bulk_actions::{self, ItemJob as BulkItemJob, PurgeJob as BulkPurgeJob};
use infra::calculated::{RECALCULATE_JOB, RecalculateJob};
use infra::config_migrations::{MIGRATION_JOB, MigrationJob, Outcome};
use infra::day_load::{RECOMPUTE_JOB, Recompute};
use infra::email::{EMAIL_JOB, EmailJob, MailError, Mailer, render};
use infra::erasure::{ERASURE_JOB, ErasedMember};
use infra::exports::{EXPORT_JOB, ExportJob, ExportStore};
use infra::jobs::ClaimedJob;
use infra::list_exports::{self, ExportJob as ListExportJob, PurgeJob as ListPurgeJob, Ran};
use infra::load_aggregates::AGGREGATES_JOB as LOAD_AGGREGATES_JOB;
use infra::notifications::{DISPATCH_JOB, DispatchJob, PUBLISH_JOB, PublishJob};
use infra::occurrences::{MATERIALIZE_JOB, MaterializeJob};
use infra::platform::PURGE_TENANT_JOB;
use infra::portal_logos;
use infra::sqlx::postgres::{PgConnection, PgPool};
use time::OffsetDateTime;

use crate::Batch;

/// Why a job failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobError {
    /// Worth another attempt later (server unreachable…).
    Retry(String),
    /// Will never succeed (unknown kind, unreadable payload): no retry.
    Permanent(String),
}

/// What a handler returns.
pub type JobFuture<'a> = Pin<Box<dyn Future<Output = Result<(), JobError>> + Send + 'a>>;

/// Does the work of the jobs. `conn` is in the transaction of the job's
/// tenant.
pub trait JobHandler: Send + Sync {
    fn handle<'a>(&'a self, job: &'a ClaimedJob, conn: &'a mut PgConnection) -> JobFuture<'a>;
}

/// The jobs of the product.
#[derive(Debug, Clone)]
pub struct Jobs {
    pub mailer: Mailer,
    /// Exports of personal data, in Valkey.
    pub exports: ExportStore,
    /// The storage of attachments; without it, their jobs wait.
    pub storage: Option<infra::storage::Storage>,
    /// `host:port` of clamd; without it, scans wait.
    pub clamav: Option<String>,
    /// `PUBLIC_URL` (with `{tenant}` in multi-tenant mode): links of
    /// notification emails.
    pub public_url: Option<String>,
    /// The real-time event log; without it, signals are dropped.
    pub events: Option<infra::events::EventLog>,
    /// Runs of automation rules an organization gets in an hour.
    pub automation_runs_per_hour: u32,
}

impl Jobs {
    /// The page `path` (`issues/PLAT-1`, `exports/<id>`) of the tenant
    /// `slug`, if the public address is known.
    pub fn page_link(&self, slug: &str, path: &str) -> Option<String> {
        self.public_url
            .as_ref()
            .map(|url| format!("{}/{path}", url.replace("{tenant}", slug)))
    }

    fn storage(&self) -> Result<&infra::storage::Storage, JobError> {
        self.storage
            .as_ref()
            .ok_or_else(|| JobError::Retry("no storage configured (S3_ENDPOINT)".to_owned()))
    }
}

fn retry(error: impl std::fmt::Display) -> JobError {
    JobError::Retry(error.to_string())
}

fn payload<T: serde::de::DeserializeOwned>(job: &ClaimedJob) -> Result<T, JobError> {
    serde_json::from_value(job.payload.clone())
        .map_err(|e| JobError::Permanent(format!("unreadable payload: {e}")))
}

impl JobHandler for Jobs {
    fn handle<'a>(&'a self, job: &'a ClaimedJob, conn: &'a mut PgConnection) -> JobFuture<'a> {
        Box::pin(async move {
            match job.kind.as_str() {
                EMAIL_JOB => {
                    let email: EmailJob = serde_json::from_value(job.payload.clone())
                        .map_err(|e| JobError::Permanent(format!("unreadable payload: {e}")))?;
                    let rendered = render(&email.message, &email.locale);
                    self.mailer.send(&email.to, &rendered).await.map_err(|e| match e {
                        // The SMTP server may come back.
                        MailError::Send(_) => JobError::Retry(e.to_string()),
                        MailError::Url(_) | MailError::Address(_) | MailError::Build(_) => {
                            JobError::Permanent(e.to_string())
                        }
                    })
                }
                PURGE_TENANT_JOB => {
                    // The files first: the tenant's rows go with the purge.
                    if let Some(storage) = &self.storage {
                        // Parts of an export under way are not files yet.
                        for (export, upload) in infra::tenant_exports::uploads(conn).await.map_err(retry)? {
                            let object = infra::storage::tenant_export_key(job.tenant_id, export);
                            storage.abort_upload(&object, &upload).await.map_err(retry)?;
                        }
                        let files = storage
                            .delete_prefix(&format!("{}/", job.tenant_id))
                            .await
                            .map_err(retry)?;
                        tracing::info!(files, "tenant's files removed");
                    }
                    let removed = infra::platform::purge(conn, job.tenant_id)
                        .await
                        .map_err(|e| JobError::Retry(e.to_string()))?;
                    tracing::info!(removed, "tenant purged");
                    Ok(())
                }
                SCAN_JOB => {
                    let scan: AttachmentJob = payload(job)?;
                    let clamav = self
                        .clamav
                        .as_deref()
                        .ok_or_else(|| JobError::Retry("no antivirus configured (CLAMAV_ADDR)".to_owned()))?;
                    let scanned = infra::attachments::scan(conn, self.storage()?, clamav, scan.attachment_id)
                        .await
                        .map_err(|e: ScanError| retry(e))?;
                    match &scanned {
                        Scanned::Infected(signature) => tracing::warn!(
                            target: "audit",
                            attachment = %scan.attachment_id,
                            signature,
                            "infected file removed"
                        ),
                        Scanned::Rejected => {
                            tracing::warn!(attachment = %scan.attachment_id, "uploaded file rejected");
                        }
                        Scanned::Clean { .. } | Scanned::Skipped => {
                            tracing::info!(attachment = %scan.attachment_id, outcome = ?scanned, "attachment scanned");
                        }
                    }
                    Ok(())
                }
                EXPIRE_JOB => {
                    let expire: AttachmentJob = payload(job)?;
                    if infra::attachments::expire(conn, expire.attachment_id)
                        .await
                        .map_err(retry)?
                    {
                        tracing::info!(attachment = %expire.attachment_id, "upload never came: forgotten");
                    }
                    Ok(())
                }
                portal_logos::SCAN_JOB => {
                    let scan: portal_logos::LogoJob = payload(job)?;
                    let clamav = self
                        .clamav
                        .as_deref()
                        .ok_or_else(|| JobError::Retry("no antivirus configured (CLAMAV_ADDR)".to_owned()))?;
                    let scanned = portal_logos::scan(conn, self.storage()?, clamav, scan.logo_id)
                        .await
                        .map_err(|e: ScanError| retry(e))?;
                    match &scanned {
                        portal_logos::Scanned::Infected(signature) => tracing::warn!(
                            target: "audit",
                            logo = %scan.logo_id,
                            signature,
                            "infected portal logo removed"
                        ),
                        portal_logos::Scanned::Rejected => {
                            tracing::warn!(logo = %scan.logo_id, "uploaded portal logo rejected");
                        }
                        portal_logos::Scanned::Clean { .. } | portal_logos::Scanned::Skipped => {
                            tracing::info!(logo = %scan.logo_id, outcome = ?scanned, "portal logo scanned");
                        }
                    }
                    Ok(())
                }
                portal_logos::EXPIRE_JOB => {
                    let expire: portal_logos::LogoJob = payload(job)?;
                    if portal_logos::expire(conn, expire.logo_id).await.map_err(retry)? {
                        tracing::info!(logo = %expire.logo_id, "portal logo upload never came: forgotten");
                    }
                    Ok(())
                }
                RECOMPUTE_JOB => {
                    let recompute: Recompute = payload(job)?;
                    let assignments = infra::day_load::run(conn, &recompute).await.map_err(retry)?;
                    tracing::info!(assignments, "daily load recomputed");
                    Ok(())
                }
                MATERIALIZE_JOB => {
                    let run: MaterializeJob = payload(job)?;
                    let done = infra::occurrences::materialize(conn, run.series_id)
                        .await
                        .map_err(retry)?;
                    if done.tickets > 0 {
                        tracing::info!(
                            series = done.series,
                            tickets = done.tickets,
                            provisional = done.provisional,
                            "recurring occurrences materialized"
                        );
                    }
                    // The round of every series also catches missed ones (L11-US05).
                    if run.series_id.is_none() {
                        infra::missed::run(conn).await.map_err(retry)?;
                    }
                    Ok(())
                }
                LOAD_AGGREGATES_JOB => {
                    let stored = infra::load_aggregates::recompute(conn).await.map_err(retry)?;
                    tracing::info!(stored, "weekly and monthly load recomputed");
                    Ok(())
                }
                DISPATCH_JOB => {
                    let event: DispatchJob = payload(job)?;
                    let link = |slug: &str, path: &str| self.page_link(slug, path);
                    let dispatched = infra::notifications::dispatch(conn, event.event_id, &link)
                        .await
                        .map_err(retry)?;
                    if dispatched.notified > 0 || dispatched.signals > 0 {
                        tracing::info!(
                            event = %event.event_id,
                            notified = dispatched.notified,
                            emailed = dispatched.emailed,
                            signals = dispatched.signals,
                            "event dispatched"
                        );
                    }
                    Ok(())
                }
                RECALCULATE_JOB => {
                    let run: RecalculateJob = payload(job)?;
                    let changed = infra::calculated::run(conn, &run).await.map_err(retry)?;
                    tracing::info!(config = %run.config_id, changed, "calculated fields follow their formulas");
                    Ok(())
                }
                automation_runs::EVENT_JOB => {
                    let event: AutomationEventJob = payload(job)?;
                    let ran = automation_runs::run_event(conn, &event, self.automation_runs_per_hour)
                        .await
                        .map_err(retry)?;
                    tracing::info!(event = %event.event_id, done = ran.done, failed = ran.failed, held_back = ran.held_back, "automations run");
                    Ok(())
                }
                automation_runs::SCHEDULE_JOB => {
                    let run: AutomationScheduleJob = payload(job)?;
                    let ran = automation_runs::run_schedule(conn, &run, self.automation_runs_per_hour)
                        .await
                        .map_err(retry)?;
                    tracing::info!(rule = %run.rule_id, done = ran.done, failed = ran.failed, held_back = ran.held_back, "scheduled automation run");
                    Ok(())
                }
                PUBLISH_JOB => {
                    let publish: PublishJob = payload(job)?;
                    // Signals only: lost ones are read again by the browsers.
                    if let Some(events) = &self.events {
                        for signal in &publish.signals {
                            events.append(job.tenant_id, signal).await.map_err(retry)?;
                        }
                    }
                    Ok(())
                }
                DELETE_OBJECTS_JOB => {
                    let objects: DeleteObjects = payload(job)?;
                    let removed = infra::attachments::delete_objects(conn, self.storage()?, &objects.keys)
                        .await
                        .map_err(retry)?;
                    tracing::info!(removed, "files removed from the storage");
                    Ok(())
                }
                EXPORT_JOB => {
                    let export: ExportJob = payload(job)?;
                    // The data of that account only (`app_my_personal_data`).
                    infra::db::set_account(conn, export.account_id)
                        .await
                        .map_err(|e| JobError::Retry(e.to_string()))?;
                    let Some(content) = infra::exports::collect(conn, export.only_tenant)
                        .await
                        .map_err(|e| JobError::Retry(e.to_string()))?
                    else {
                        return Err(JobError::Permanent("the account has no data (erased)".to_owned()));
                    };
                    let stored = self
                        .exports
                        .complete(&export.export_id, content)
                        .await
                        .map_err(|e| JobError::Retry(e.to_string()))?;
                    tracing::info!(target: "audit", account = %export.account_id, stored, "personal data exported");
                    Ok(())
                }
                list_exports::EXPORT_JOB => {
                    let export: ListExportJob = payload(job)?;
                    let ran = list_exports::run(conn, self.storage()?, job.tenant_id, export.export_id)
                        .await
                        .map_err(retry)?;
                    match ran {
                        Ran::Ready { rows, bytes } => {
                            tracing::info!(export = %export.export_id, rows, bytes, "list exported");
                        }
                        Ran::Failed(code) => {
                            tracing::warn!(export = %export.export_id, code, "list export refused");
                        }
                        Ran::Nothing => {}
                    }
                    Ok(())
                }
                bulk_actions::ITEM_JOB => {
                    let item: BulkItemJob = payload(job)?;
                    let outcome = bulk_actions::run_job(conn, &item).await.map_err(retry)?;
                    if let Some(outcome) = outcome {
                        tracing::info!(bulk = %item.bulk_id, item = %item.item_id, outcome = outcome.as_str(), "bulk item done");
                    }
                    Ok(())
                }
                bulk_actions::PURGE_JOB => {
                    let purge: BulkPurgeJob = payload(job)?;
                    let deleted = bulk_actions::delete(conn, purge.bulk_id).await.map_err(retry)?;
                    tracing::info!(bulk = %purge.bulk_id, deleted, "bulk action expired");
                    Ok(())
                }
                list_exports::PURGE_JOB => {
                    let purge: ListPurgeJob = payload(job)?;
                    let deleted = list_exports::purge(conn, self.storage()?, &purge)
                        .await
                        .map_err(retry)?;
                    tracing::info!(export = %purge.export_id, deleted, "list export expired");
                    Ok(())
                }
                ERASURE_JOB => {
                    let member: ErasedMember = payload(job)?;
                    let done = infra::erasure::anonymize(conn, &member, &infra::erasure::steps())
                        .await
                        .map_err(|e| JobError::Retry(e.to_string()))?;
                    for (step, changed) in done {
                        tracing::info!(
                            target: "audit",
                            account = %member.account_id,
                            pseudonym = member.pseudonym_number,
                            step,
                            changed,
                            "erased member's content anonymized"
                        );
                    }
                    Ok(())
                }
                AGGREGATE_JOB => {
                    let computed = infra::aggregates::recompute(conn)
                        .await
                        .map_err(|e| JobError::Retry(e.to_string()))?;
                    tracing::info!(computed, "node aggregates recomputed");
                    Ok(())
                }
                MIGRATION_JOB => {
                    let migration: MigrationJob = payload(job)?;
                    let outcome = infra::config_migrations::run(conn, migration.migration_id)
                        .await
                        .map_err(|e| JobError::Retry(e.to_string()))?;
                    match outcome {
                        // The next batch is queued, committed with this one.
                        Outcome::Continues => {
                            tracing::info!(migration = %migration.migration_id, "configuration migration: batch of tickets moved");
                        }
                        Outcome::Published => {
                            tracing::info!(target: "audit", migration = %migration.migration_id, "configuration migrated and published");
                        }
                        // Recorded as failed: committed, not retried.
                        Outcome::DraftChanged => {
                            tracing::warn!(migration = %migration.migration_id, "configuration migration failed: the draft changed");
                        }
                        Outcome::AlreadyOver | Outcome::Missing => {}
                    }
                    Ok(())
                }
                other => Err(JobError::Permanent(format!("unknown job kind {other}"))),
            }
        })
    }
}

/// Claims and runs batches of jobs.
#[derive(Debug, Clone)]
pub struct JobRunner {
    pool: PgPool,
    worker_id: String,
    batch_size: u32,
    lease: Duration,
}

impl JobRunner {
    /// A runner with a unique worker id, claiming 10 jobs at a time with a
    /// 5-minute lease.
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            worker_id: format!("worker-{}", infra::id::new_id().simple()),
            batch_size: 10,
            lease: Duration::from_secs(5 * 60),
        }
    }

    #[must_use]
    pub fn with_lease(mut self, lease: Duration) -> Self {
        self.lease = lease;
        self
    }

    pub fn worker_id(&self) -> &str {
        &self.worker_id
    }

    /// Claims due jobs and runs them with `handler`. `Idle` when there was
    /// nothing to do, or the database is unreachable (logged).
    pub async fn next_batch(&self, handler: &dyn JobHandler) -> Batch {
        let jobs = match infra::jobs::claim(&self.pool, &self.worker_id, self.batch_size, self.lease).await {
            Ok(jobs) => jobs,
            Err(err) => {
                tracing::warn!(error = %err, "cannot claim jobs");
                return Batch::Idle;
            }
        };
        if jobs.is_empty() {
            return Batch::Idle;
        }
        for job in jobs {
            self.run(handler, job).await;
        }
        Batch::Processed
    }

    async fn run(&self, handler: &dyn JobHandler, job: ClaimedJob) {
        let span = tracing::info_span!("job", id = %job.id, kind = %job.kind, tenant = %job.tenant_id, attempt = job.attempt);
        let _entered = span.enter();
        let result = match infra::db::begin_tenant_tx(&self.pool, job.tenant_id).await {
            Ok(mut tx) => match handler.handle(&job, &mut tx).await {
                Ok(()) => tx.commit().await.map_err(|e| JobError::Retry(e.to_string())),
                Err(err) => Err(err),
            },
            Err(err) => Err(JobError::Retry(err.to_string())),
        };
        let recorded = match &result {
            Ok(()) => {
                tracing::info!("job done");
                infra::jobs::complete(&self.pool, job.id, &self.worker_id).await
            }
            Err(JobError::Permanent(reason)) => {
                tracing::error!(%reason, "job failed for good");
                infra::jobs::fail(&self.pool, job.id, &self.worker_id, reason, None).await
            }
            Err(JobError::Retry(reason)) => match after_failure(job.attempt, job.max_attempts) {
                AfterFailure::RetryIn(delay) => {
                    tracing::warn!(%reason, retry_in_secs = delay.as_secs(), "job failed, will retry");
                    let retry_at = OffsetDateTime::now_utc() + delay;
                    infra::jobs::fail(&self.pool, job.id, &self.worker_id, reason, Some(retry_at)).await
                }
                AfterFailure::GiveUp => {
                    tracing::error!(%reason, "job failed on its last attempt");
                    infra::jobs::fail(&self.pool, job.id, &self.worker_id, reason, None).await
                }
            },
        };
        match recorded {
            Ok(true) => {}
            // The purge removed the tenant, its jobs included.
            Ok(false) if result.is_ok() && job.kind == PURGE_TENANT_JOB => {}
            Ok(false) => tracing::warn!("lease lost: another worker may run the job again"),
            Err(err) => tracing::warn!(error = %err, "cannot record the job's outcome"),
        }
    }
}
