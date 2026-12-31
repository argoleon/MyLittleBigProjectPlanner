//! Exports of a whole organization (specification §3 and §14, L18-US01):
//! who asked for them and where they stand. `infra::tenant_archive` writes
//! the archives, the worker runs them (`worker::tenant_exports`).
//!
//! Asked by a tenant admin, in the organization's context, or by a platform
//! super admin, through functions of the owner that check it by themselves.
//! One at a time for an organization, which keeps its last archive only,
//! [`KEPT_DAYS`] days.

use std::time::Duration;

use sqlx::postgres::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::platform::{PlatformConflict, PlatformResult};

/// How long an archive is kept.
pub const KEPT_DAYS: i32 = 7;
/// Runs of an export before it fails for good.
pub const MAX_ATTEMPTS: i32 = 3;

/// SQLSTATE raised by the platform functions for a non super admin.
const INSUFFICIENT_PRIVILEGE: &str = "42501";
/// Unique index of the export queued or running of an organization.
const ACTIVE_UNIQUE: &str = "tenant_export_active_key";

/// An export of an organization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenantExport {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub requested_by: Option<Uuid>,
    /// Asked by a platform super admin, not by the organization.
    pub by_platform: bool,
    /// `queued`, `running`, `ready` or `failed`.
    pub status: String,
    pub size_bytes: Option<i64>,
    pub row_count: Option<i64>,
    pub file_count: Option<i64>,
    pub created_at: OffsetDateTime,
    pub completed_at: Option<OffsetDateTime>,
    pub expires_at: Option<OffsetDateTime>,
}

/// Another export of the organization is queued or running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InProgress;

fn in_progress<T>(result: Result<T, sqlx::Error>) -> Result<Result<T, InProgress>, sqlx::Error> {
    match result {
        Ok(value) => Ok(Ok(value)),
        Err(sqlx::Error::Database(err)) if err.constraint() == Some(ACTIVE_UNIQUE) => Ok(Err(InProgress)),
        Err(err) => Err(err),
    }
}

fn forbidden<T>(result: Result<T, sqlx::Error>) -> PlatformResult<T> {
    match result {
        Ok(value) => Ok(Ok(value)),
        Err(sqlx::Error::Database(err)) if err.code().as_deref() == Some(INSUFFICIENT_PRIVILEGE) => {
            Ok(Err(PlatformConflict::Forbidden))
        }
        Err(err) => Err(err),
    }
}

/// Asks for the export of the current tenant on behalf of `account`.
pub async fn request(
    conn: &mut PgConnection,
    id: Uuid,
    account: Uuid,
) -> Result<Result<TenantExport, InProgress>, sqlx::Error> {
    in_progress(
        sqlx::query_as!(
            TenantExport,
            r#"
            INSERT INTO tenant_export (id, tenant_id, requested_by, by_platform)
            VALUES ($1, app_current_tenant(), $2, false)
            RETURNING id, tenant_id, requested_by, by_platform, status, size_bytes, row_count, file_count,
                      created_at, completed_at, expires_at
            "#,
            id,
            account
        )
        .fetch_one(conn)
        .await,
    )
}

/// The exports of the current tenant not expired, newest first; only `id`
/// when given.
pub async fn list(conn: &mut PgConnection, id: Option<Uuid>) -> Result<Vec<TenantExport>, sqlx::Error> {
    sqlx::query_as!(
        TenantExport,
        r#"
        SELECT id, tenant_id, requested_by, by_platform, status, size_bytes, row_count, file_count,
               created_at, completed_at, expires_at
        FROM tenant_export
        WHERE ($1::uuid IS NULL OR id = $1) AND (expires_at IS NULL OR expires_at > now())
        ORDER BY created_at DESC, id DESC
        LIMIT 50
        "#,
        id
    )
    .fetch_all(conn)
    .await
}

/// Asks for the export of `tenant` on behalf of the platform super admin
/// `actor`.
pub async fn request_by_platform(
    conn: &mut PgConnection,
    actor: Uuid,
    tenant: Uuid,
    id: Uuid,
) -> PlatformResult<Result<TenantExport, InProgress>> {
    let row = sqlx::query_as!(
        TenantExport,
        r#"
        SELECT id AS "id!", tenant_id AS "tenant_id!", requested_by AS "requested_by?", by_platform AS "by_platform!",
               status AS "status!", size_bytes AS "size_bytes?", row_count AS "row_count?",
               file_count AS "file_count?", created_at AS "created_at!", completed_at AS "completed_at?",
               expires_at AS "expires_at?"
        FROM app_platform_request_tenant_export($1, $2, $3)
        "#,
        actor,
        tenant,
        id
    )
    .fetch_optional(conn)
    .await;
    Ok(match forbidden(in_progress(row))? {
        Ok(Ok(Some(export))) => Ok(Ok(export)),
        Ok(Ok(None)) => Err(PlatformConflict::NotFound),
        Ok(Err(InProgress)) => Ok(Err(InProgress)),
        Err(conflict) => Err(conflict),
    })
}

/// [`list`], of `tenant`, for the platform super admin `actor`.
pub async fn list_for_platform(
    conn: &mut PgConnection,
    actor: Uuid,
    tenant: Uuid,
    id: Option<Uuid>,
) -> PlatformResult<Vec<TenantExport>> {
    let rows = sqlx::query_as!(
        TenantExport,
        r#"
        SELECT id AS "id!", tenant_id AS "tenant_id!", requested_by AS "requested_by?", by_platform AS "by_platform!",
               status AS "status!", size_bytes AS "size_bytes?", row_count AS "row_count?",
               file_count AS "file_count?", created_at AS "created_at!", completed_at AS "completed_at?",
               expires_at AS "expires_at?"
        FROM app_platform_tenant_exports($1, $2, $3)
        "#,
        actor,
        tenant,
        id
    )
    .fetch_all(conn)
    .await;
    forbidden(rows)
}

// --- Running, by the worker ------------------------------------------------

/// An export claimed by a worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claimed {
    pub id: Uuid,
    pub tenant_id: Uuid,
    /// Number of this attempt, from 1.
    pub attempt: i32,
    /// The upload of an earlier attempt, to abort.
    pub upload_id: Option<String>,
}

/// Claims the next export of any organization for `worker`, for `lease`.
pub async fn claim(pool: &PgPool, worker: &str, lease: Duration) -> Result<Option<Claimed>, sqlx::Error> {
    sqlx::query_as!(
        Claimed,
        r#"
        SELECT id AS "id!", tenant_id AS "tenant_id!", attempts AS "attempt!", upload_id AS "upload_id?"
        FROM app_claim_tenant_export($1, $2, $3, $4)
        "#,
        worker,
        i32::try_from(lease.as_secs()).unwrap_or(i32::MAX),
        MAX_ATTEMPTS,
        KEPT_DAYS
    )
    .fetch_optional(pool)
    .await
}

/// Keeps the export `id` of the current tenant for `worker`, for `lease`
/// more; `false` if it lost it, or the tenant is being deleted.
pub async fn renew(
    conn: &mut PgConnection,
    id: Uuid,
    worker: &str,
    lease: Duration,
) -> Result<bool, sqlx::Error> {
    let renewed = sqlx::query!(
        r#"
        UPDATE tenant_export SET locked_until = now() + make_interval(secs => $3)
        WHERE id = $1 AND locked_by = $2 AND status = 'running'
          AND EXISTS (SELECT 1 FROM tenant t WHERE t.id = tenant_id AND t.status = 'active')
        "#,
        id,
        worker,
        lease.as_secs_f64()
    )
    .execute(conn)
    .await?;
    Ok(renewed.rows_affected() == 1)
}

/// Records the upload writing the archive; `false` if `worker` lost it.
pub async fn uploading(
    conn: &mut PgConnection,
    id: Uuid,
    worker: &str,
    upload: &str,
) -> Result<bool, sqlx::Error> {
    let done = sqlx::query!(
        "UPDATE tenant_export SET upload_id = $3 WHERE id = $1 AND locked_by = $2 AND status = 'running'",
        id,
        worker,
        upload
    )
    .execute(conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Marks the export `id` of the current tenant ready, and the earlier ones
/// expired: an organization keeps its last archive. `false` if `worker`
/// lost it, or the tenant is being deleted: its files may be gone already.
pub async fn complete(
    conn: &mut PgConnection,
    id: Uuid,
    worker: &str,
    written: &crate::tenant_archive::Written,
) -> Result<bool, sqlx::Error> {
    let count = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
    let done = sqlx::query!(
        r#"
        UPDATE tenant_export
        SET status = 'ready', size_bytes = $3, row_count = $4, file_count = $5, completed_at = now(),
            expires_at = now() + make_interval(days => $6), locked_by = NULL, locked_until = NULL,
            upload_id = NULL, version = version + 1
        WHERE id = $1 AND locked_by = $2 AND status = 'running'
          AND EXISTS (SELECT 1 FROM tenant t WHERE t.id = tenant_id AND t.status = 'active')
        "#,
        id,
        worker,
        count(written.bytes),
        count(written.rows),
        count(written.files),
        KEPT_DAYS
    )
    .execute(&mut *conn)
    .await?;
    if done.rows_affected() == 0 {
        return Ok(false);
    }
    sqlx::query!(
        "UPDATE tenant_export SET expires_at = now(), version = version + 1 WHERE status = 'ready' AND id <> $1",
        id
    )
    .execute(conn)
    .await?;
    Ok(true)
}

/// Gives back the export `id` of the current tenant after a failed run: to
/// be tried again in `retry_in`, or failed for good when `None`.
pub async fn give_back(
    conn: &mut PgConnection,
    id: Uuid,
    worker: &str,
    retry_in: Option<Duration>,
) -> Result<bool, sqlx::Error> {
    let done = sqlx::query!(
        r#"
        UPDATE tenant_export
        SET status = CASE WHEN $3::float8 IS NULL THEN 'failed' ELSE 'queued' END,
            run_at = CASE WHEN $3::float8 IS NULL THEN run_at ELSE now() + make_interval(secs => $3) END,
            completed_at = CASE WHEN $3::float8 IS NULL THEN now() END,
            expires_at = CASE WHEN $3::float8 IS NULL THEN now() + make_interval(days => $4) END,
            locked_by = NULL, locked_until = NULL, version = version + 1
        WHERE id = $1 AND locked_by = $2 AND status = 'running'
        "#,
        id,
        worker,
        retry_in.map(|d| d.as_secs_f64()),
        KEPT_DAYS
    )
    .execute(conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// The organization of an export, and who asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exported {
    pub slug: String,
    pub name: String,
    pub by_platform: bool,
}

/// The current tenant, of which `id` is an export.
pub async fn current(conn: &mut PgConnection, id: Uuid) -> Result<Exported, sqlx::Error> {
    sqlx::query_as!(
        Exported,
        r#"
        SELECT t.slug, t.name, e.by_platform
        FROM tenant_export e JOIN tenant t ON t.id = e.tenant_id
        WHERE e.id = $1
        "#,
        id
    )
    .fetch_one(conn)
    .await
}

/// Slug of a tenant where the platform super admin who asked for the export
/// `id` of the current tenant signs in, if there is one.
pub async fn platform_slug(conn: &mut PgConnection, id: Uuid) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar!(r#"SELECT app_tenant_export_platform_slug($1) AS "slug""#, id)
        .fetch_one(conn)
        .await
}

/// Whether the current tenant is gone or being deleted.
pub async fn tenant_deleted(conn: &mut PgConnection) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT NOT EXISTS (SELECT 1 FROM tenant WHERE id = app_current_tenant() AND status = 'active') AS "deleted!""#
    )
    .fetch_one(conn)
    .await
}

/// The uploads under way of the current tenant, with their export: a tenant
/// being deleted gives them up.
pub async fn uploads(conn: &mut PgConnection) -> Result<Vec<(Uuid, String)>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"SELECT id, upload_id AS "upload_id!" FROM tenant_export WHERE upload_id IS NOT NULL"#
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|row| (row.id, row.upload_id)).collect())
}

/// Whom to tell that an export is ready.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requester {
    pub email: String,
    pub locale: String,
}

/// The requester of the export `id` of the current tenant, unless erased.
pub async fn requester(conn: &mut PgConnection, id: Uuid) -> Result<Option<Requester>, sqlx::Error> {
    sqlx::query_as!(
        Requester,
        r#"SELECT email AS "email!", locale AS "locale!" FROM app_tenant_export_requester($1)"#,
        id
    )
    .fetch_optional(conn)
    .await
}

/// An export whose retention is over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expired {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub upload_id: Option<String>,
}

/// The exports of any organization whose retention is over, `limit` at most.
pub async fn expired(pool: &PgPool, limit: i32) -> Result<Vec<Expired>, sqlx::Error> {
    sqlx::query_as!(
        Expired,
        r#"
        SELECT id AS "id!", tenant_id AS "tenant_id!", upload_id AS "upload_id?"
        FROM app_expired_tenant_exports($1)
        "#,
        limit
    )
    .fetch_all(pool)
    .await
}

/// Forgets the export `id` of the current tenant.
pub async fn delete(conn: &mut PgConnection, id: Uuid) -> Result<bool, sqlx::Error> {
    let deleted = sqlx::query!("DELETE FROM tenant_export WHERE id = $1", id)
        .execute(conn)
        .await?;
    Ok(deleted.rows_affected() == 1)
}
