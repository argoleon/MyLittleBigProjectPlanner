//! Personal API tokens (specification §15, L15-US01). Rules in
//! `domain::api_tokens`.
//!
//! A token's value is shown once, by [`create`]; the database keeps its
//! lookup id and a SHA-256 hash of its secret only. [`find_by_lookup`] runs
//! in the tenant of the request, so a token of another tenant is never
//! found. Its owner lists and revokes their tokens of every tenant with
//! [`list_mine`] and [`revoke_mine`] (owner-defined functions answering for
//! `app.account_id` only).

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

/// A token found by its lookup id, to authenticate a request.
#[derive(Debug, Clone)]
pub struct StoredToken {
    pub id: Uuid,
    pub account_id: Uuid,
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

/// How many tokens `account` holds in the current tenant that still work.
pub async fn count_active(conn: &mut PgConnection, account: Uuid) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(
        r#"
        SELECT count(*) AS "count!"
        FROM api_token
        WHERE account_id = $1 AND revoked_at IS NULL AND expires_at > now()
        "#,
        account
    )
    .fetch_one(conn)
    .await
}

/// Serializes, until the transaction ends, the creations of `account`'s
/// tokens in the current tenant, so that two at once cannot both pass the
/// limit.
pub async fn lock_owner(conn: &mut PgConnection, account: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended('api_token:' || app_current_tenant()::text || ':' || $1::uuid::text, 0))",
        account
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Creates a token of `account` in the current tenant, checked by
/// `domain::api_tokens::validate_new`. It works until the end of its last
/// day in the owner's time zone (else the tenant's). Returns it with its
/// value, which is never stored nor shown again.
pub async fn create(
    conn: &mut PgConnection,
    account: Uuid,
    token: &NewToken,
) -> Result<(MyToken, String), sqlx::Error> {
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
        INSERT INTO api_token (id, tenant_id, account_id, name, lookup, secret_hash, scopes,
                               expires_on, expires_at)
        SELECT $1, app_current_tenant(), $2, $3, $4, $5, $6, $7,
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
        SELECT id, account_id, scopes, expires_at, revoked_at, last_used_at, secret_hash
        FROM api_token
        WHERE lookup = $1
        "#,
        lookup
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|row| StoredToken {
        id: row.id,
        account_id: row.account_id,
        scopes: scopes_of(&row.scopes),
        expires_at: row.expires_at,
        revoked_at: row.revoked_at,
        last_used_at: row.last_used_at,
        secret_hash: row.secret_hash,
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
