//! Personal API tokens (specification §15, L15-US01). Rules in
//! `domain::api_tokens`.
//!
//! A token's value is shown once, by [`create`]; the database keeps its
//! lookup id and a SHA-256 hash of its secret only. [`find_by_lookup`] runs
//! in the tenant of the request, so a token of another tenant is never
//! found. Its owner lists and revokes their tokens of every tenant with
//! [`list_mine`] and [`revoke_mine`] (owner-defined functions answering for
//! `app.account_id` only). Tenant admins manage the tokens of the tenant's
//! service accounts (L15-US04) with [`list_of_service_account`] and
//! [`revoke_of_service_account`].

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use domain::api_tokens::{NewToken, Scope, format_token};
use sqlx::postgres::PgConnection;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::capacity::sql_date;
use crate::credentials::{constant_time_eq_bytes, random_token, token_hash};
use crate::id::new_id;

/// A token of the signed-in account, as its owner sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MyToken {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub tenant_slug: String,
    pub tenant_name: String,
    pub name: String,
    pub scopes: Vec<Scope>,
    /// Last day it works, in its owner's time zone.
    pub expires_on: Date,
    /// The end of that day.
    pub expires_at: OffsetDateTime,
    pub last_used_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

/// Who a token acts as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// A member: one of their personal tokens.
    Account(Uuid),
    /// A service account of the tenant (L15-US04).
    ServiceAccount(Uuid),
}

impl Owner {
    pub const fn id(self) -> Uuid {
        match self {
            Self::Account(id) | Self::ServiceAccount(id) => id,
        }
    }

    const fn columns(self) -> (Option<Uuid>, Option<Uuid>) {
        match self {
            Self::Account(id) => (Some(id), None),
            Self::ServiceAccount(id) => (None, Some(id)),
        }
    }
}

/// A token found by its lookup id, to authenticate a request.
#[derive(Debug, Clone)]
pub struct StoredToken {
    pub id: Uuid,
    pub owner: Owner,
    pub scopes: Vec<Scope>,
    pub expires_at: OffsetDateTime,
    pub revoked_at: Option<OffsetDateTime>,
    pub last_used_at: Option<OffsetDateTime>,
    secret_hash: Vec<u8>,
}

impl StoredToken {
    /// Whether `secret` is this token's, compared in constant time.
    pub fn secret_matches(&self, secret: &str) -> bool {
        constant_time_eq_bytes(&token_hash(secret), &self.secret_hash)
    }

    /// Whether it works at `now`: neither revoked nor expired.
    pub fn is_active(&self, now: OffsetDateTime) -> bool {
        self.revoked_at.is_none() && now < self.expires_at
    }
}

fn scopes_of(codes: &[String]) -> Vec<Scope> {
    // The database only holds codes of the catalog.
    codes.iter().filter_map(|code| Scope::parse(code)).collect()
}

fn codes_of(scopes: &[Scope]) -> Vec<String> {
    scopes.iter().map(|scope| scope.as_str().to_owned()).collect()
}

/// A new random lookup id: 9 random bytes, 12 URL-safe characters.
fn new_lookup() -> String {
    let bytes: [u8; 9] = rand::random();
    URL_SAFE_NO_PAD.encode(bytes)
}

/// How many tokens `owner` (a member or a service account) holds in the
/// current tenant that still work.
pub async fn count_active(conn: &mut PgConnection, owner: Owner) -> Result<i64, sqlx::Error> {
    let (account, service_account) = owner.columns();
    sqlx::query_scalar!(
        r#"
        SELECT count(*) AS "count!"
        FROM api_token
        WHERE (account_id = $1 OR service_account_id = $2) AND revoked_at IS NULL AND expires_at > now()
        "#,
        account,
        service_account
    )
    .fetch_one(conn)
    .await
}

/// Serializes, until the transaction ends, the creations of `owner`'s
/// tokens in the current tenant, so that two at once cannot both pass the
/// limit.
pub async fn lock_owner(conn: &mut PgConnection, owner: Owner) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended('api_token:' || app_current_tenant()::text || ':' || $1::uuid::text, 0))",
        owner.id()
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Creates a token of `owner` in the current tenant, checked by
/// `domain::api_tokens::validate_new`. It works until the end of its last
/// day in the member's time zone (else the tenant's, as for a service
/// account). Returns it with its value, which is never stored nor shown
/// again.
pub async fn create(
    conn: &mut PgConnection,
    owner: Owner,
    token: &NewToken,
) -> Result<(MyToken, String), sqlx::Error> {
    let (account, service_account) = owner.columns();
    let lookup = new_lookup();
    let secret = random_token();
    let expires_on = sql_date(token.expires_on)
        .ok_or_else(|| sqlx::Error::Protocol("expiry date out of range".to_owned()))?;
    let row = sqlx::query!(
        r#"
        WITH zone AS (
            SELECT coalesce((SELECT a.time_zone FROM account a WHERE a.id = $2), t.time_zone) AS name
            FROM tenant t WHERE t.id = app_current_tenant()
        )
        INSERT INTO api_token (id, tenant_id, account_id, service_account_id, name, lookup, secret_hash,
                               scopes, expires_on, expires_at)
        SELECT $1, app_current_tenant(), $2, $8, $3, $4, $5, $6, $7,
               (($7::date + 1)::timestamp AT TIME ZONE zone.name)
        FROM zone
        RETURNING id, tenant_id, name, scopes, expires_on, expires_at, last_used_at, created_at,
                  (SELECT slug FROM tenant WHERE id = app_current_tenant()) AS "tenant_slug!",
                  (SELECT name FROM tenant WHERE id = app_current_tenant()) AS "tenant_name!"
        "#,
        new_id(),
        account,
        token.name,
        lookup,
        token_hash(&secret),
        &codes_of(&token.scopes),
        expires_on,
        service_account,
    )
    .fetch_one(conn)
    .await?;
    let created = MyToken {
        id: row.id,
        tenant_id: row.tenant_id,
        tenant_slug: row.tenant_slug,
        tenant_name: row.tenant_name,
        name: row.name,
        scopes: scopes_of(&row.scopes),
        expires_on: row.expires_on,
        expires_at: row.expires_at,
        last_used_at: row.last_used_at,
        created_at: row.created_at,
    };
    Ok((created, format_token(&lookup, &secret)))
}

/// The token of the current tenant with this lookup id, revoked and
/// expired ones included.
pub async fn find_by_lookup(
    conn: &mut PgConnection,
    lookup: &str,
) -> Result<Option<StoredToken>, sqlx::Error> {
    let row = sqlx::query!(
        r#"
        SELECT id, account_id, service_account_id, scopes, expires_at, revoked_at, last_used_at, secret_hash
        FROM api_token
        WHERE lookup = $1
        "#,
        lookup
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.and_then(|row| {
        // The table's check gives it exactly one owner.
        let owner = match (row.account_id, row.service_account_id) {
            (Some(account), _) => Owner::Account(account),
            (None, Some(service_account)) => Owner::ServiceAccount(service_account),
            (None, None) => return None,
        };
        Some(StoredToken {
            id: row.id,
            owner,
            scopes: scopes_of(&row.scopes),
            expires_at: row.expires_at,
            revoked_at: row.revoked_at,
            last_used_at: row.last_used_at,
            secret_hash: row.secret_hash,
        })
    }))
}

/// Records that the token `id` of the current tenant was used now.
pub async fn record_use(conn: &mut PgConnection, id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!("UPDATE api_token SET last_used_at = now() WHERE id = $1", id)
        .execute(conn)
        .await?;
    Ok(())
}

/// The signed-in account's tokens in every tenant, newest first, revoked
/// ones left out.
pub async fn list_mine(conn: &mut PgConnection) -> Result<Vec<MyToken>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT id AS "id!", tenant_id AS "tenant_id!", tenant_slug AS "tenant_slug!",
               tenant_name AS "tenant_name!", name AS "name!", scopes AS "scopes!",
               expires_on AS "expires_on!", expires_at AS "expires_at!",
               last_used_at, created_at AS "created_at!"
        FROM app_my_api_tokens()
        "#
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| MyToken {
            id: row.id,
            tenant_id: row.tenant_id,
            tenant_slug: row.tenant_slug,
            tenant_name: row.tenant_name,
            name: row.name,
            scopes: scopes_of(&row.scopes),
            expires_on: row.expires_on,
            expires_at: row.expires_at,
            last_used_at: row.last_used_at,
            created_at: row.created_at,
        })
        .collect())
}

/// Revokes the signed-in account's token `id`, in whichever tenant. False
/// when it has no such token, or it was already revoked.
pub async fn revoke_mine(conn: &mut PgConnection, id: Uuid) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(r#"SELECT app_revoke_my_api_token($1) AS "revoked!""#, id)
        .fetch_one(conn)
        .await
}

/// The tokens of the service account `service_account` of the current
/// tenant, newest first, revoked ones left out.
pub async fn list_of_service_account(
    conn: &mut PgConnection,
    service_account: Uuid,
) -> Result<Vec<MyToken>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT k.id, k.tenant_id, t.slug, t.name AS tenant_name, k.name, k.scopes, k.expires_on, k.expires_at,
               k.last_used_at, k.created_at
        FROM api_token k
        JOIN tenant t ON t.id = k.tenant_id
        WHERE k.service_account_id = $1 AND k.revoked_at IS NULL
        ORDER BY k.created_at DESC, k.id DESC
        "#,
        service_account
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| MyToken {
            id: row.id,
            tenant_id: row.tenant_id,
            tenant_slug: row.slug,
            tenant_name: row.tenant_name,
            name: row.name,
            scopes: scopes_of(&row.scopes),
            expires_on: row.expires_on,
            expires_at: row.expires_at,
            last_used_at: row.last_used_at,
            created_at: row.created_at,
        })
        .collect())
}

/// Revokes the token `id` of the service account `service_account` of the
/// current tenant. False when it has no such token, or it was already
/// revoked.
pub async fn revoke_of_service_account(
    conn: &mut PgConnection,
    service_account: Uuid,
    id: Uuid,
) -> Result<bool, sqlx::Error> {
    let revoked = sqlx::query_scalar!(
        r#"
        UPDATE api_token SET revoked_at = now()
        WHERE id = $1 AND service_account_id = $2 AND revoked_at IS NULL
        RETURNING id
        "#,
        id,
        service_account
    )
    .fetch_optional(conn)
    .await?;
    Ok(revoked.is_some())
}
