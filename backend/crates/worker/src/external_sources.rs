//! Reads the addresses that feed list fields (P02-US05), one at a time, at
//! the pace each source asks.
//!
//! Apart from the job queue: an address may take a minute to answer, and no
//! transaction is held meanwhile. A source changed while it was read is read
//! again with its new settings.

use std::time::Duration;

use infra::crypto::SecretCipher;
use infra::email::{EMAIL_JOB, EmailJob, EmailMessage};
use infra::external_sources::{self as repo, Claimed, Location, SyncError};
use infra::http_client::HttpClient;
use infra::sqlx::{self, PgPool};
use tokio_util::sync::CancellationToken;

use crate::Batch;

/// How often a source to read is looked for.
pub const SOURCES_EVERY: Duration = Duration::from_secs(5);
/// How long a source is kept for a worker: longer than an address may take.
const LEASE: Duration = Duration::from_secs(5 * 60);

/// Reads the sources of every organization.
#[derive(Debug)]
pub struct SourceReader {
    pool: PgPool,
    cipher: SecretCipher,
    http: HttpClient,
    /// `PUBLIC_URL`, with `{tenant}` in multi-tenant mode.
    public_url: Option<String>,
}

impl SourceReader {
    pub const fn new(
        pool: PgPool,
        cipher: SecretCipher,
        http: HttpClient,
        public_url: Option<String>,
    ) -> Self {
        Self {
            pool,
            cipher,
            http,
            public_url,
        }
    }

    /// Reads the next source due, if there is one.
    pub async fn next(&self) -> Batch {
        let claimed = match repo::claim(&self.pool, LEASE).await {
            Ok(Some(claimed)) => claimed,
            Ok(None) => return Batch::Idle,
            Err(err) => {
                tracing::warn!(error = %err, "sources of lists not looked for");
                return Batch::Idle;
            }
        };
        if let Err(err) = self.read(&claimed).await {
            // Its lease expires: it is read again then.
            tracing::error!(error = %err, source = %claimed.id, "source of a list not recorded");
        }
        Batch::Processed
    }

    async fn read(&self, claimed: &Claimed) -> Result<(), sqlx::Error> {
        let mut tx = infra::db::begin_tenant_tx(&self.pool, claimed.tenant_id).await?;
        let source = repo::find(&mut tx, claimed.id).await?;
        tx.commit().await?;
        let Some((source, url)) = source.and_then(|s| s.url.clone().map(|url| (s, url))) else {
            return Ok(());
        };
        let authorization = match (&source.secret_ciphertext, &source.secret_nonce) {
            (Some(ciphertext), Some(nonce)) => self
                .cipher
                .decrypt(source.id.as_bytes(), ciphertext, nonce)
                .ok()
                .and_then(|secret| String::from_utf8(secret).ok())
                .map(Some)
                .ok_or("secret_unreadable"),
            _ => Ok(None),
        };
        let location = Location {
            items_path: &source.items_path,
            key_field: &source.key_field,
            label_field: &source.label_field,
        };
        let read = match authorization {
            Ok(authorization) => repo::fetch(&self.http, &url, authorization.as_deref(), location)
                .await
                .map_err(|err| {
                    tracing::warn!(error = %err, source = %source.id, "source of a list not readable");
                    err.code()
                }),
            Err(code) => Err(code),
        };

        let mut tx = infra::db::begin_tenant_tx(&self.pool, claimed.tenant_id).await?;
        if repo::lock(&mut tx, source.id).await? != Some(source.version) {
            return Ok(());
        }
        let stored = match read {
            Ok(read) => repo::store(&mut tx, source.id, &read)
                .await?
                .map_err(|err: SyncError| err.code()),
            Err(code) => Err(code),
        };
        if let Err(code) = stored
            && repo::fail(&mut tx, source.id, code).await?
        {
            self.tell_admins(&mut tx, &source.name, code).await?;
        }
        tx.commit().await
    }

    /// Writes to the admins of the organization, once per streak of
    /// failures.
    async fn tell_admins(
        &self,
        conn: &mut sqlx::PgConnection,
        source: &str,
        code: &str,
    ) -> Result<(), sqlx::Error> {
        let tenant = repo::tenant(conn).await?;
        let link = self
            .public_url
            .as_ref()
            .map(|url| format!("{}/admin/sources", url.replace("{tenant}", &tenant.slug)));
        for admin in repo::admins(conn).await? {
            let email = EmailJob {
                to: admin.email,
                locale: admin.locale,
                message: EmailMessage::ExternalSourceFailing {
                    tenant_name: tenant.name.clone(),
                    source_name: source.to_owned(),
                    reason: code.to_owned(),
                    link: link.clone(),
                },
            };
            match serde_json::to_value(&email) {
                Ok(payload) => {
                    infra::jobs::enqueue(conn, EMAIL_JOB, &payload).await?;
                }
                Err(err) => tracing::error!(error = %err, "email of a failing source not written"),
            }
        }
        Ok(())
    }
}

/// Reads the sources due until `token` is cancelled. One under way is then
/// given up: another worker reads it once its lease expires.
pub async fn run_sources(reader: SourceReader, token: CancellationToken, every: Duration) {
    loop {
        let batch = tokio::select! {
            () = token.cancelled() => return,
            batch = reader.next() => batch,
        };
        if batch == Batch::Idle {
            tokio::select! {
                () = token.cancelled() => return,
                () = tokio::time::sleep(every) => {}
            }
        }
    }
}
