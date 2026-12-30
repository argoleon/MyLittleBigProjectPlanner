//! The signed-in account's memberships across tenants (specification §3),
//! for the tenant switcher. Row-level security shows one tenant at a time:
//! `app_my_memberships()` is the only path across them, and answers for the
//! account the request layer set ([`crate::db::set_account`]) only.

use sqlx::postgres::PgConnection;
use uuid::Uuid;

pub use domain::account::{AccountType, TenantRole};

/// A tenant the signed-in account belongs to (active memberships of active
/// tenants), by tenant name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MyMembership {
    pub tenant_id: Uuid,
    pub slug: String,
    pub name: String,
    pub account_type: AccountType,
    pub tenant_role: TenantRole,
}

/// How many organizations the signed-in account belongs to, whatever the
/// state of its memberships.
pub async fn my_tenant_count(conn: &mut PgConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(r#"SELECT app_my_tenant_count() AS "count!""#)
        .fetch_one(conn)
        .await
}

/// Which of `accounts` belong to people outside the organization
/// (requesters of its portals), in the current tenant.
pub async fn external_among(conn: &mut PgConnection, accounts: &[Uuid]) -> Result<Vec<Uuid>, sqlx::Error> {
    if accounts.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query_scalar!(
        "SELECT account_id FROM membership WHERE account_id = ANY ($1) AND account_type = 'external'",
        accounts
    )
    .fetch_all(conn)
    .await
}

pub async fn mine(conn: &mut PgConnection) -> Result<Vec<MyMembership>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT tenant_id AS "tenant_id!", slug AS "slug!", name AS "name!",
               account_type AS "account_type!", tenant_role AS "tenant_role!"
        FROM app_my_memberships()
        "#
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| MyMembership {
            tenant_id: row.tenant_id,
            slug: row.slug,
            name: row.name,
            // The database checks these values.
            account_type: AccountType::parse(&row.account_type).unwrap_or(AccountType::External),
            tenant_role: TenantRole::parse(&row.tenant_role).unwrap_or(TenantRole::Member),
        })
        .collect())
}
