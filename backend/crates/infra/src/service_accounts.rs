//! SQL of a tenant's service accounts (L15-US04). Row-level security scopes
//! every query to the current tenant. Rules in `domain::service_accounts`;
//! their tokens are in [`crate::api_tokens`], their node roles in
//! [`crate::grants`].

use domain::account::TenantRole;
use domain::service_accounts::Details;
use sqlx::postgres::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

/// Name of the unique index on `(tenant_id, lower(name))`.
const NAME_UNIQUE: &str = "service_account_name_idx";

/// A service account as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceAccount {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub tenant_role: TenantRole,
    /// Disabled: its tokens are refused.
    pub disabled_at: Option<OffsetDateTime>,
    pub created_by: Option<Uuid>,
    /// Who created it, as they show now.
    pub created_by_name: Option<String>,
    /// Its tokens that still work.
    pub active_tokens: i64,
    /// Its last call with one of its tokens.
    pub last_used_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub version: i64,
}

impl ServiceAccount {
    pub const fn enabled(&self) -> bool {
        self.disabled_at.is_none()
    }
}

/// Why a write did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteConflict {
    NotFound,
    VersionMismatch,
    /// Another service account of the tenant has this name (whatever its
    /// case).
    NameTaken,
}

pub type WriteResult<T> = Result<Result<T, WriteConflict>, sqlx::Error>;

struct Row {
    id: Uuid,
    name: String,
    description: Option<String>,
    tenant_role: String,
    disabled_at: Option<OffsetDateTime>,
    created_by: Option<Uuid>,
    created_by_name: Option<String>,
    active_tokens: i64,
    last_used_at: Option<OffsetDateTime>,
    created_at: OffsetDateTime,
    version: i64,
}

impl From<Row> for ServiceAccount {
    fn from(row: Row) -> Self {
        Self {
            id: row.id,
            name: row.name,
            description: row.description,
            // The database checks the value.
            tenant_role: TenantRole::parse(&row.tenant_role).unwrap_or(TenantRole::Member),
            disabled_at: row.disabled_at,
            created_by: row.created_by,
            created_by_name: row.created_by_name,
            active_tokens: row.active_tokens,
            last_used_at: row.last_used_at,
            created_at: row.created_at,
            version: row.version,
        }
    }
}

/// Creates the service account `id`, enabled, from `details` checked by
/// `domain::service_accounts::validate`.
pub async fn insert(
    conn: &mut PgConnection,
    id: Uuid,
    details: &Details,
    created_by: Uuid,
) -> WriteResult<ServiceAccount> {
    let inserted = sqlx::query!(
        r#"
        INSERT INTO service_account (id, tenant_id, name, description, tenant_role, created_by)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5)
        "#,
        id,
        details.name,
        details.description,
        details.tenant_role.as_str(),
        created_by
    )
    .execute(&mut *conn)
    .await;
    match map_unique_violation(inserted)? {
        Ok(_) => Ok(find(conn, id).await?.ok_or(WriteConflict::NotFound)),
        Err(conflict) => Ok(Err(conflict)),
    }
}

/// The service account `id`, disabled or not.
pub async fn find(conn: &mut PgConnection, id: Uuid) -> Result<Option<ServiceAccount>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        r#"
        SELECT s.id, s.name, s.description, s.tenant_role, s.disabled_at, s.created_by,
               app_member_name(s.created_by) AS "created_by_name?",
               (SELECT count(*) FROM api_token k
                WHERE k.service_account_id = s.id AND k.revoked_at IS NULL AND k.expires_at > now()) AS "active_tokens!",
               (SELECT max(k.last_used_at) FROM api_token k WHERE k.service_account_id = s.id) AS last_used_at,
               s.created_at, s.version
        FROM service_account s
        WHERE s.id = $1
        "#,
        id
    )
    .fetch_optional(conn)
    .await
    .map(|row| row.map(ServiceAccount::from))
}

/// The tenant's service accounts, enabled ones first, each by name.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<ServiceAccount>, sqlx::Error> {
    let rows = sqlx::query_as!(
        Row,
        r#"
        SELECT s.id, s.name, s.description, s.tenant_role, s.disabled_at, s.created_by,
               app_member_name(s.created_by) AS "created_by_name?",
               (SELECT count(*) FROM api_token k
                WHERE k.service_account_id = s.id AND k.revoked_at IS NULL AND k.expires_at > now()) AS "active_tokens!",
               (SELECT max(k.last_used_at) FROM api_token k WHERE k.service_account_id = s.id) AS last_used_at,
               s.created_at, s.version
        FROM service_account s
        ORDER BY (s.disabled_at IS NOT NULL), lower(s.name), s.id
        "#
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(ServiceAccount::from).collect())
}

/// Sets `details` on the service account `id` and enables or disables it,
/// if its version is expected. Disabling an already disabled account keeps
/// the moment it was disabled.
pub async fn update(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    details: &Details,
    disabled: bool,
) -> WriteResult<ServiceAccount> {
    let updated = sqlx::query_scalar!(
        r#"
        UPDATE service_account
        SET name = $3, description = $4, tenant_role = $5,
            disabled_at = CASE WHEN $6 THEN coalesce(disabled_at, now()) END,
            version = version + 1
        WHERE id = $1 AND ($2::bigint[] IS NULL OR version = ANY($2))
        RETURNING id
        "#,
        id,
        expected_versions,
        details.name,
        details.description,
        details.tenant_role.as_str(),
        disabled
    )
    .fetch_optional(&mut *conn)
    .await;
    match map_unique_violation(updated)? {
        Ok(Some(_)) => Ok(find(conn, id).await?.ok_or(WriteConflict::NotFound)),
        Ok(None) => Ok(Err(missing_or_stale(conn, id).await?)),
        Err(conflict) => Ok(Err(conflict)),
    }
}

async fn missing_or_stale(conn: &mut PgConnection, id: Uuid) -> Result<WriteConflict, sqlx::Error> {
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM service_account WHERE id = $1) AS "exists!""#,
        id
    )
    .fetch_one(conn)
    .await?;
    Ok(if exists {
        WriteConflict::VersionMismatch
    } else {
        WriteConflict::NotFound
    })
}

fn map_unique_violation<T>(result: Result<T, sqlx::Error>) -> WriteResult<T> {
    match result {
        Ok(value) => Ok(Ok(value)),
        Err(sqlx::Error::Database(err)) if err.constraint() == Some(NAME_UNIQUE) => {
            Ok(Err(WriteConflict::NameTaken))
        }
        Err(err) => Err(err),
    }
}
