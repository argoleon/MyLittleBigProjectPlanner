//! Runs the imports of projects from another tool (P01), one at a time.
//!
//! Apart from the job queue, as the exports of organizations: reading a
//! source may last hours. Each step (a page read, some tickets written) is
//! one transaction that starts by renewing the lease of the import: a worker
//! that lost it writes nothing, and the next one goes on from the last step.
//! Files are copied one by one once the tickets exist, out of a transaction.

use std::collections::BTreeSet;
use std::time::Duration;

use domain::import::{Catalog, Finding, Loss, State};
use infra::crypto::SecretCipher;
use infra::http_client::HttpClient;
use infra::imports::content::{self, CopyError, Room, ToCopy};
use infra::imports::docs::{ReportDoc, merge};
use infra::imports::plan::{self, Done, PlanError, Planner};
use infra::imports::source::{Metadata, Source, SourceError, System};
use infra::imports::{self as repo, Claimed, Import, MAX_ATTEMPTS, update};
use infra::sqlx::{PgPool, Postgres, Transaction};
use infra::storage::{Storage, StorageError};
use tokio_util::sync::CancellationToken;

use crate::Batch;

/// How often an import to run is looked for.
pub const IMPORTS_EVERY: Duration = Duration::from_secs(2);
/// How often the imports left unfinished are forgotten.
const FORGET_EVERY: Duration = Duration::from_secs(60 * 60);
/// How long an import is kept for a worker without news of it: longer than
/// any step, requests to the source included.
const LEASE: Duration = Duration::from_secs(5 * 60);
/// Longest wait a source can ask for.
const MAX_WAIT: Duration = Duration::from_secs(60 * 60);
/// Wait when a source is busy without telling for how long.
const BUSY_WAIT: Duration = Duration::from_secs(60);
/// Tickets handled per transaction.
const BATCH: i64 = 100;

/// Why a run stopped before the end of its state.
#[derive(Debug)]
enum RunError {
    /// Worth another run.
    Database(infra::sqlx::Error),
    Raced,
    Source(SourceError),
    Storage(StorageError),
    /// Up to an admin, for this reason.
    Stopped(&'static str),
    /// Another worker has the import, or it was deleted.
    Lost,
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(err) => write!(f, "database: {err}"),
            Self::Raced => f.write_str("another import created the same ticket"),
            Self::Source(err) => write!(f, "source: {err}"),
            Self::Storage(err) => write!(f, "storage: {err}"),
            Self::Stopped(code) => write!(f, "stopped: {code}"),
            Self::Lost => f.write_str("no longer ours"),
        }
    }
}

impl From<infra::sqlx::Error> for RunError {
    fn from(err: infra::sqlx::Error) -> Self {
        Self::Database(err)
    }
}

impl From<SourceError> for RunError {
    fn from(err: SourceError) -> Self {
        Self::Source(err)
    }
}

impl From<CopyError> for RunError {
    fn from(err: CopyError) -> Self {
        match err {
            CopyError::Source(err) => Self::Source(err),
            CopyError::Storage(err) => Self::Storage(err),
        }
    }
}

impl From<PlanError> for RunError {
    fn from(err: PlanError) -> Self {
        match err {
            PlanError::Database(err) => Self::Database(err),
            PlanError::Stopped(code) => Self::Stopped(code),
            PlanError::Raced => Self::Raced,
        }
    }
}

/// What happens to an import that stopped.
#[derive(Debug, PartialEq, Eq)]
struct Next {
    /// None: an admin resumes it.
    retry_in: Option<Duration>,
    /// The run does not count as an attempt.
    free: bool,
    failure: &'static str,
}

impl RunError {
    fn next(&self, attempt: i32) -> Next {
        let again = (attempt < MAX_ATTEMPTS).then(|| Duration::from_secs(15) * attempt.max(1).unsigned_abs());
        match self {
            Self::Source(SourceError::Busy(wait)) => Next {
                retry_in: Some(wait.unwrap_or(BUSY_WAIT).min(MAX_WAIT)),
                free: true,
                failure: "busy",
            },
            Self::Source(err) => Next {
                retry_in: err
                    .retry()
                    .and_then(|wait| again.map(|again| wait.map_or(again, |w| w.min(MAX_WAIT).max(again)))),
                free: false,
                failure: err.code(),
            },
            Self::Stopped(code) => Next {
                retry_in: None,
                free: false,
                failure: code,
            },
            Self::Database(_) | Self::Storage(_) | Self::Raced | Self::Lost => Next {
                retry_in: again,
                free: false,
                failure: "interrupted",
            },
        }
    }
}

/// Runs the imports of every organization.
#[derive(Debug, Clone)]
pub struct Importer {
    pool: PgPool,
    cipher: SecretCipher,
    http: HttpClient,
    /// Where the files go; without it, an import that has some stops.
    storage: Option<Storage>,
    worker_id: String,
    lease: Duration,
}

impl Importer {
    pub fn new(pool: PgPool, cipher: SecretCipher, http: HttpClient, storage: Option<Storage>) -> Self {
        Self {
            pool,
            cipher,
            http,
            storage,
            worker_id: format!("importer-{}", infra::id::new_id().simple()),
            lease: LEASE,
        }
    }

    /// Runs the next import to the end of its state. `Idle` when none waits,
    /// or the database is unreachable (logged).
    pub async fn next(&self) -> Batch {
        let claimed = match repo::claim(&self.pool, &self.worker_id, self.lease).await {
            Ok(Some(claimed)) => claimed,
            Ok(None) => return Batch::Idle,
            Err(err) => {
                tracing::warn!(error = %err, "cannot claim an import");
                return Batch::Idle;
            }
        };
        let (import, tenant) = (claimed.id, claimed.tenant_id);
        // Steps done since make earlier attempts no longer count.
        let mut attempt = claimed.attempt;
        match self.run(&claimed, &mut attempt).await {
            Ok(state) => {
                tracing::info!(target: "audit", %import, %tenant, state = state.as_str(), "import went on");
            }
            Err(RunError::Lost) => tracing::warn!(%import, %tenant, "import given up: no longer ours"),
            Err(err) => {
                let next = err.next(attempt);
                tracing::warn!(%import, %tenant, error = %err, retried = next.retry_in.is_some(), "import stopped");
                if let Err(err) = self.give_back(&claimed, &next).await {
                    tracing::warn!(error = %err, "cannot record the stopped import: its lease will expire");
                }
            }
        }
        Batch::Processed
    }

    async fn give_back(&self, claimed: &Claimed, next: &Next) -> Result<(), infra::sqlx::Error> {
        let mut tx = infra::db::begin_tenant_tx(&self.pool, claimed.tenant_id).await?;
        repo::give_back(
            &mut tx,
            claimed.id,
            &self.worker_id,
            next.retry_in,
            next.free,
            next.failure,
        )
        .await?;
        tx.commit().await
    }

    /// A transaction of the organization that holds the import.
    async fn step(&self, claimed: &Claimed) -> Result<Transaction<'static, Postgres>, RunError> {
        let mut tx = infra::db::begin_tenant_tx(&self.pool, claimed.tenant_id).await?;
        if repo::hold(&mut tx, claimed.id, &self.worker_id, self.lease).await? {
            Ok(tx)
        } else {
            Err(RunError::Lost)
        }
    }

    /// Runs the import to the end of its state; the next one.
    async fn run(&self, claimed: &Claimed, attempt: &mut i32) -> Result<State, RunError> {
        let mut tx = self.step(claimed).await?;
        let import = repo::find(&mut tx, claimed.id).await?.ok_or(RunError::Lost)?;
        tx.commit().await?;
        match import.state {
            State::Reading => {
                self.read(claimed, &import, attempt).await?;
                Ok(State::Mapping)
            }
            State::Checking => {
                self.check(claimed, &import).await?;
                Ok(State::Checked)
            }
            State::Writing => {
                self.write(claimed, &import, attempt).await?;
                Ok(State::Completed)
            }
            State::Mapping | State::Checked | State::Completed => Err(RunError::Lost),
        }
    }

    // --- Reading the source ------------------------------------------------

    async fn source(&self, claimed: &Claimed, import: &Import) -> Result<Source, RunError> {
        let mut tx = self.step(claimed).await?;
        let connection = match import.connection_id {
            Some(id) => repo::connection(&mut tx, id).await?,
            None => None,
        }
        .ok_or(RunError::Stopped("connection_missing"))?;
        tx.commit().await?;
        // What was read comes from the site the import started with.
        if connection.site != import.site {
            return Err(RunError::Stopped("connection_changed"));
        }
        let secret = self
            .cipher
            .decrypt(
                connection.id.as_bytes(),
                &connection.secret_ciphertext,
                &connection.secret_nonce,
            )
            .ok()
            .and_then(|secret| String::from_utf8(secret).ok())
            .ok_or(RunError::Stopped("secret_unreadable"))?;
        let system = System::parse(&connection.system).ok_or(RunError::Stopped("connection_changed"))?;
        Ok(Source::new(
            system,
            self.http.clone(),
            &connection.site,
            &connection.login,
            &secret,
        ))
    }

    async fn read(&self, claimed: &Claimed, import: &Import, attempt: &mut i32) -> Result<(), RunError> {
        let source = self.source(claimed, import).await?;
        // Jira answers the search of someone it does not know with no
        // ticket: ask who we are first.
        source.account().await?;
        let metadata = source.metadata().await?;
        let mut tx = self.step(claimed).await?;
        let projects = repo::projects(&mut tx, claimed.id).await?;
        let contents = repo::contents(&mut tx, claimed.id).await?.ok_or(RunError::Lost)?;
        tx.commit().await?;
        let mut catalog = Catalog::from(contents.catalog);
        if import.total_count == 0 {
            let mut total = 0;
            for project in &projects {
                total += source.count(&project.external_id, project.since).await?;
            }
            let mut tx = self.step(claimed).await?;
            repo::set_total(&mut tx, claimed.id, total).await?;
            tx.commit().await?;
        }
        for project in projects.iter().filter(|p| !p.read_done) {
            self.read_project(claimed, &source, &metadata, project, &mut catalog, attempt)
                .await?;
        }
        let mut tx = self.step(claimed).await?;
        repo::finish_reading(&mut tx, claimed.id).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn read_project(
        &self,
        claimed: &Claimed,
        source: &Source,
        metadata: &Metadata,
        project: &repo::ImportProject,
        catalog: &mut Catalog,
        attempt: &mut i32,
    ) -> Result<(), RunError> {
        let mut cursor = project.cursor.clone();
        loop {
            let page = match source
                .page(&project.external_id, cursor.as_deref(), project.since, metadata)
                .await
            {
                // Its tickets already stored are replaced, not added.
                Err(SourceError::CursorExpired) => {
                    let mut tx = self.step(claimed).await?;
                    repo::restart_project(&mut tx, claimed.id, &project.external_id).await?;
                    tx.commit().await?;
                    cursor = None;
                    continue;
                }
                page => page?,
            };
            merge(catalog, page.catalog.clone());
            let mut tx = self.step(claimed).await?;
            repo::store_page(&mut tx, claimed.id, &project.external_id, &page, catalog).await?;
            tx.commit().await?;
            *attempt = 1;
            match page.next {
                Some(next) => cursor = Some(next),
                None => return Ok(()),
            }
        }
    }

    // --- Dry run -------------------------------------------------------------

    /// Foresees what every ticket becomes, without writing any.
    async fn check(&self, claimed: &Claimed, import: &Import) -> Result<(), RunError> {
        let mut tx = self.step(claimed).await?;
        let planner = Planner::load(&mut tx, import).await?;
        let mut room = match &self.storage {
            Some(storage) => Some(Room::load(&mut tx, storage.max_attachment_bytes()).await?),
            None => None,
        };
        tx.commit().await?;
        let mut report = ReportDoc {
            new_fields: planner.new_field_names(),
            ..ReportDoc::default()
        };
        let mut refused = BTreeSet::new();
        let mut after = None;
        loop {
            let mut tx = self.step(claimed).await?;
            let items = repo::items(&mut tx, import, false, after, BATCH).await?;
            let Some(last) = items.last() else { break };
            after = Some((last.depth, last.number, last.id));
            for (item, (prepared, mut findings)) in items.iter().zip(planner.prepare(&items, &mut refused)) {
                let mut follows = prepared.is_some();
                let done = match (&item.existing, prepared) {
                    (Some(known), prepared) if import.previous_id.is_some() => {
                        let prepared = prepared.as_ref();
                        let update =
                            update::compare(&mut tx, &planner, import, item, known, prepared, findings)
                                .await?;
                        findings = update.findings;
                        follows = update.follows;
                        update.done
                    }
                    (_, Some(_)) => {
                        findings.extend(planner.foresee_number(&mut tx, item).await?);
                        Done::Created
                    }
                    (_, None) => Done::Skipped,
                };
                if follows {
                    let (ready, losses) = content::prepare(&planner, item);
                    findings.extend(losses);
                    report.comments += ready.comments();
                    report.time_entries += ready.time_entries();
                    if ready.files() > 0 {
                        let room = room.as_mut().ok_or(RunError::Stopped("storage_missing"))?;
                        let (fit, losses) = room.foresee(&ready);
                        report.files += fit;
                        findings.extend(losses);
                    }
                }
                plan::count(&mut report, done, &findings, &item.external_key);
            }
            repo::set_progress(&mut tx, claimed.id, report.handled(), &report).await?;
            tx.commit().await?;
        }
        // The links once every refused ticket is known.
        after = None;
        loop {
            let mut tx = self.step(claimed).await?;
            let items = repo::items(&mut tx, import, false, after, BATCH).await?;
            let Some(last) = items.last() else { break };
            after = Some((last.depth, last.number, last.id));
            for item in &items {
                let known = item.existing.is_some() && import.previous_id.is_none();
                if known || refused.contains(&item.external_id) {
                    continue;
                }
                for finding in plan::foresee_links(&mut tx, import, item, &refused).await? {
                    report.add(&finding, &item.external_key);
                }
            }
            tx.commit().await?;
        }
        let mut tx = self.step(claimed).await?;
        repo::finish_check(&mut tx, claimed.id, &report).await?;
        tx.commit().await?;
        Ok(())
    }

    // --- Writing -------------------------------------------------------------

    async fn write(&self, claimed: &Claimed, import: &Import, attempt: &mut i32) -> Result<(), RunError> {
        if !import.prepared {
            let mut tx = self.step(claimed).await?;
            Planner::load(&mut tx, import)
                .await?
                .set_up(&mut tx, import)
                .await?;
            tx.commit().await?;
        }
        while self.write_batch(claimed, import).await? {
            *attempt = 1;
        }
        while self.link_batch(claimed, import).await? {
            *attempt = 1;
        }
        self.copy_files(claimed, import, attempt).await?;
        let mut tx = self.step(claimed).await?;
        let mut report = self.report(&mut tx, claimed).await?;
        report.files_left = 0;
        repo::complete(&mut tx, claimed.id, &report).await?;
        tx.commit().await?;
        tracing::info!(
            target: "audit",
            import = %claimed.id,
            tenant = %claimed.tenant_id,
            created = report.created,
            updated = report.updated,
            conflicts = report.conflicts,
            skipped = report.skipped,
            files = report.files,
            "import completed"
        );
        Ok(())
    }

    async fn report(
        &self,
        tx: &mut Transaction<'static, Postgres>,
        claimed: &Claimed,
    ) -> Result<ReportDoc, RunError> {
        let contents = repo::contents(tx, claimed.id).await?.ok_or(RunError::Lost)?;
        Ok(contents.report.unwrap_or_default())
    }

    /// Writes the next tickets; `false` when none is left.
    async fn write_batch(&self, claimed: &Claimed, import: &Import) -> Result<bool, RunError> {
        let mut tx = self.step(claimed).await?;
        let items = repo::items(&mut tx, import, true, None, BATCH).await?;
        if items.is_empty() {
            return Ok(false);
        }
        // Loaded each time: the configuration may change meanwhile.
        let planner = Planner::load(&mut tx, import).await?;
        let mut report = self.report(&mut tx, claimed).await?;
        for (item, (prepared, mut findings)) in items.iter().zip(planner.prepare_to_write(&items)) {
            let (done, issue) = match (&item.existing, prepared) {
                (Some(known), prepared) if import.previous_id.is_some() => {
                    let prepared = prepared.as_ref();
                    let update =
                        update::compare(&mut tx, &planner, import, item, known, prepared, findings).await?;
                    update::apply(&mut tx, &planner, import, item, known, &update).await?;
                    findings = update.findings;
                    (update.done, update.follows.then_some(known.issue_id))
                }
                (_, Some(prepared)) => {
                    let (issue, lost) = planner.write(&mut tx, import, item, &prepared).await?;
                    findings.extend(lost);
                    (Done::Created, Some(issue))
                }
                (known, None) => {
                    // Running this import again brings what it leaves.
                    if let Some(known) = known {
                        repo::mark_behind(&mut tx, item, known.issue_id).await?;
                    }
                    (Done::Skipped, None)
                }
            };
            if let Some(issue) = issue {
                let (ready, losses) = content::prepare(&planner, item);
                content::write(&mut tx, import, item, issue, &ready).await?;
                findings.extend(losses);
                report.comments += ready.comments();
                report.time_entries += ready.time_entries();
                report.files_left += ready.files();
            }
            repo::mark_written(&mut tx, item.id, issue).await?;
            plan::count(&mut report, done, &findings, &item.external_key);
        }
        repo::set_progress(&mut tx, claimed.id, report.handled(), &report).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Creates the links of the next tickets; `false` when none is left.
    async fn link_batch(&self, claimed: &Claimed, import: &Import) -> Result<bool, RunError> {
        let mut tx = self.step(claimed).await?;
        let tickets = repo::to_link(&mut tx, import, BATCH).await?;
        if tickets.is_empty() {
            return Ok(false);
        }
        let mut report = self.report(&mut tx, claimed).await?;
        for ticket in &tickets {
            let (linked, findings) = plan::link(&mut tx, import, ticket).await?;
            report.linked += linked;
            for finding in &findings {
                report.add(finding, &ticket.external_key);
            }
        }
        let ids: Vec<_> = tickets.iter().map(|t| t.id).collect();
        repo::mark_linked(&mut tx, &ids).await?;
        repo::set_progress(&mut tx, claimed.id, report.handled(), &report).await?;
        tx.commit().await?;
        Ok(true)
    }

    // --- Files ---------------------------------------------------------------

    /// Copies the files of the tickets created, one by one.
    async fn copy_files(
        &self,
        claimed: &Claimed,
        import: &Import,
        attempt: &mut i32,
    ) -> Result<(), RunError> {
        let mut source = None;
        loop {
            let mut tx = self.step(claimed).await?;
            let Some(file) = content::next_file(&mut tx, claimed.id).await? else {
                return Ok(());
            };
            let storage = self
                .storage
                .as_ref()
                .ok_or(RunError::Stopped("storage_missing"))?;
            let max = storage.max_attachment_bytes();
            let room = Room::load(&mut tx, max).await?;
            tx.commit().await?;
            let object = infra::storage::upload_key(claimed.tenant_id, file.id);
            let outcome = if let Some(loss) = room.loss(u64::try_from(file.size).unwrap_or(0)) {
                Err(loss)
            } else {
                let source = match &source {
                    Some(source) => source,
                    None => {
                        let found = self.source(claimed, import).await?;
                        // Someone Jira does not know finds no file: a token
                        // refused must stop the import, not lose them all.
                        found.account().await?;
                        source.insert(found)
                    }
                };
                match source.file(&file.external_id).await {
                    Ok(body) => {
                        let copied = tokio::select! {
                            copied = content::copy(storage, &object, body, max) => copied?,
                            () = self.keep_lease(claimed) => return Err(RunError::Lost),
                        };
                        copied.ok_or(Loss::FileTooLarge)
                    }
                    Err(SourceError::NotFound) => Err(Loss::FileUnavailable),
                    Err(err) => return Err(err.into()),
                }
            };
            if !self.attach(claimed, &file, &object, max, outcome).await? && outcome.is_ok() {
                storage.delete(&object).await.map_err(RunError::Storage)?;
            }
            *attempt = 1;
        }
    }

    /// Attaches `file`, copied to `object` (its size) or lost, and counts
    /// it; `false` if it is not attached.
    async fn attach(
        &self,
        claimed: &Claimed,
        file: &ToCopy,
        object: &str,
        max: u64,
        outcome: Result<u64, Loss>,
    ) -> Result<bool, RunError> {
        let mut tx = self.step(claimed).await?;
        // One file after another, with those members upload meanwhile.
        infra::attachments::lock_quota(&mut tx).await?;
        let outcome = match outcome {
            Ok(size) => Room::load(&mut tx, max).await?.loss(size).map_or(Ok(size), Err),
            lost => lost,
        };
        let expected = content::handled(&mut tx, file).await?;
        let mut report = self.report(&mut tx, claimed).await?;
        report.files_left = (report.files_left - 1).max(0);
        if expected {
            match outcome {
                Ok(size) => {
                    content::attach(&mut tx, claimed.id, file, size, object).await?;
                    report.files += 1;
                }
                Err(loss) => report.add(&Finding::new(loss, file.name.clone()), &file.external_key),
            }
        }
        repo::set_progress(&mut tx, claimed.id, report.handled(), &report).await?;
        tx.commit().await?;
        Ok(expected && outcome.is_ok())
    }

    /// Renews the lease until it is lost. A database error is not a loss:
    /// the next renewal may come in time.
    async fn keep_lease(&self, claimed: &Claimed) {
        loop {
            tokio::time::sleep(self.lease / 4).await;
            match self.step(claimed).await {
                Ok(tx) => {
                    if let Err(err) = tx.commit().await {
                        tracing::warn!(error = %err, "cannot renew the lease of an import");
                    }
                }
                Err(RunError::Lost) => return,
                Err(err) => tracing::warn!(error = %err, "cannot renew the lease of an import"),
            }
        }
    }
}

/// Runs the imports until `token` is cancelled. One under way is then given
/// up: another worker goes on with it once its lease expires.
pub async fn run_imports(importer: Importer, token: CancellationToken, every: Duration) {
    let mut forget_at = tokio::time::Instant::now();
    loop {
        // Between two imports, never during one.
        if forget_at <= tokio::time::Instant::now() {
            forget_at = tokio::time::Instant::now() + FORGET_EVERY;
            match repo::forget_stale(&importer.pool).await {
                Ok(0) => {}
                Ok(forgotten) => tracing::info!(forgotten, "unfinished imports forgotten"),
                Err(err) => tracing::warn!(error = %err, "unfinished imports not forgotten"),
            }
        }
        let batch = tokio::select! {
            () = token.cancelled() => return,
            batch = importer.next() => batch,
        };
        if batch == Batch::Idle {
            tokio::select! {
                () = token.cancelled() => return,
                () = tokio::time::sleep(every) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_source_is_waited_for_without_losing_an_attempt() {
        let busy = RunError::Source(SourceError::Busy(Some(Duration::from_secs(7))));
        assert_eq!(
            busy.next(MAX_ATTEMPTS),
            Next {
                retry_in: Some(Duration::from_secs(7)),
                free: true,
                failure: "busy"
            }
        );
        let forever = RunError::Source(SourceError::Busy(Some(Duration::MAX)));
        assert_eq!(forever.next(1).retry_in, Some(MAX_WAIT));
    }

    #[test]
    fn what_may_pass_is_tried_again_a_few_times() {
        let down = RunError::Source(SourceError::Unavailable(None));
        assert_eq!(down.next(2).retry_in, Some(Duration::from_secs(30)));
        assert_eq!(down.next(MAX_ATTEMPTS).retry_in, None);
        assert_eq!(down.next(MAX_ATTEMPTS).failure, "unavailable");
        assert!(RunError::Raced.next(1).retry_in.is_some());
    }

    #[test]
    fn what_needs_an_admin_is_not_tried_again() {
        assert_eq!(
            RunError::Source(SourceError::Unauthorized).next(1),
            Next {
                retry_in: None,
                free: false,
                failure: "unauthorized"
            }
        );
        assert_eq!(RunError::Stopped("config_draft").next(1).retry_in, None);
    }
}
