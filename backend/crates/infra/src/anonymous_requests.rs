//! SQL of the requests sent without an account on a portal (L13-US05):
//! anonymous requesters, their tracking links, and the attachment of their
//! tickets to the account of their email. Row-level security scopes every
//! query to the current tenant; only the SHA-256 of a token is stored.

use domain::audit::Origin;
use serde_json::json;
use sqlx::postgres::PgConnection;
use uuid::Uuid;

use crate::audit::{Author, Entry};
use crate::id::new_id;

/// A requester without an account, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requester {
    pub id: Uuid,
    /// None once erased.
    pub email: Option<String>,
    /// The account its tickets were attached to.
    pub account_id: Option<Uuid>,
}

/// The requester of `email` (normalized), created if it is new.
pub async fn requester_of(conn: &mut PgConnection, email: &str) -> Result<Requester, sqlx::Error> {
    sqlx::query_as!(
        Requester,
        r#"
        INSERT INTO anonymous_requester (id, tenant_id, email)
        VALUES ($1, app_current_tenant(), $2)
        ON CONFLICT (tenant_id, email) WHERE email IS NOT NULL
        DO UPDATE SET updated_at = now()
        RETURNING id, email, account_id
        "#,
        new_id(),
        email
    )
    .fetch_one(conn)
    .await
}

/// Makes `requester` the requester of the ticket `issue`, just created
/// without a reporter.
pub async fn set_requester(conn: &mut PgConnection, issue: Uuid, requester: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE issue SET anonymous_requester_id = $2 WHERE id = $1",
        issue,
        requester
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// The requester without an account of the ticket `issue`, if it has one.
pub async fn of_issue(conn: &mut PgConnection, issue: Uuid) -> Result<Option<Requester>, sqlx::Error> {
    sqlx::query_as!(
        Requester,
        r#"
        SELECT r.id, r.email, r.account_id
        FROM issue i JOIN anonymous_requester r ON r.id = i.anonymous_requester_id
        WHERE i.id = $1
        "#,
        issue
    )
    .fetch_optional(conn)
    .await
}

// --- Tracking links -------------------------------------------------------------

/// Records the tracking link of `token_hash`: the ticket `issue` of
/// `requester`, on the portal `portal`.
pub async fn create_link(
    conn: &mut PgConnection,
    issue: Uuid,
    requester: Uuid,
    portal: Uuid,
    token_hash: &[u8],
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        INSERT INTO tracking_link (id, tenant_id, issue_id, anonymous_requester_id, portal_id, token_hash)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5)
        "#,
        new_id(),
        issue,
        requester,
        portal,
        token_hash
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// A tracking link, with what it opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub portal_id: Uuid,
    pub requester_id: Uuid,
    /// Its requester's email (never erased while a link exists).
    pub email: String,
}

/// The tracking link of `token_hash` on the portal `portal`, if it exists.
pub async fn find_link(
    conn: &mut PgConnection,
    portal: Uuid,
    token_hash: &[u8],
) -> Result<Option<Link>, sqlx::Error> {
    sqlx::query_as!(
        Link,
        r#"
        SELECT l.id, l.issue_id, l.portal_id, l.anonymous_requester_id AS requester_id,
               r.email AS "email!"
        FROM tracking_link l JOIN anonymous_requester r ON r.id = l.anonymous_requester_id
        WHERE l.token_hash = $1 AND l.portal_id = $2 AND r.email IS NOT NULL
        "#,
        token_hash,
        portal
    )
    .fetch_optional(conn)
    .await
}

/// Notes that the link `link` was opened: its requester's email is proven.
pub async fn opened(conn: &mut PgConnection, link: &Link) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE tracking_link SET last_used_at = now() WHERE id = $1",
        link.id
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE anonymous_requester SET verified_at = now() WHERE id = $1 AND verified_at IS NULL",
        link.requester_id
    )
    .execute(conn)
    .await?;
    Ok(())
}

// --- Attachment to an account ---------------------------------------------------

/// Attaches the tickets of the requester of `email` (normalized) that have
/// no reporter yet to `account`, a member of the tenant who proved the
/// email: it becomes their reporter, follows them, and becomes the author
/// of the requester's comments. Each ticket's history records the new
/// reporter, by `account` through the portal. The tickets attached.
pub async fn attach(conn: &mut PgConnection, email: &str, account: Uuid) -> Result<Vec<Uuid>, sqlx::Error> {
    let requester = sqlx::query_scalar!(
        r#"
        UPDATE anonymous_requester SET account_id = $2, attached_at = now(), version = version + 1
        WHERE email = $1
        RETURNING id
        "#,
        email,
        account
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(requester) = requester else {
        return Ok(Vec::new());
    };
    let issues = sqlx::query_scalar!(
        r#"
        UPDATE issue SET reporter_id = $2, version = version + 1
        WHERE anonymous_requester_id = $1 AND reporter_id IS NULL
        RETURNING id
        "#,
        requester,
        account
    )
    .fetch_all(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE comment SET author_id = $2 WHERE anonymous_requester_id = $1 AND author_id IS NULL",
        requester,
        account
    )
    .execute(&mut *conn)
    .await?;
    let author = Author {
        actor_id: Some(account),
        origin: Origin::Portal,
    };
    for issue in &issues {
        crate::watchers::watch(conn, *issue, account).await?;
        let entry = Entry::field("reporter", serde_json::Value::Null, json!(account));
        crate::audit::record(conn, *issue, author, &[entry]).await?;
    }
    Ok(issues)
}

// --- Erasure --------------------------------------------------------------------

/// Erases the requester of `email` (normalized): its email goes, and every
/// tracking link with it; its tickets and comments stay, without anyone's
/// email. Whether there was one.
pub async fn erase(conn: &mut PgConnection, email: &str) -> Result<bool, sqlx::Error> {
    let requester = sqlx::query_scalar!(
        r#"
        UPDATE anonymous_requester SET email = NULL, erased_at = now(), version = version + 1
        WHERE email = $1
        RETURNING id
        "#,
        email
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(requester) = requester else {
        return Ok(false);
    };
    sqlx::query!(
        "DELETE FROM tracking_link WHERE anonymous_requester_id = $1",
        requester
    )
    .execute(conn)
    .await?;
    Ok(true)
}
