//! SQL of the external accounts of the request portal (L13-US04): portal
//! invitations, sign-ups waiting for their email, magic links. Row-level
//! security scopes every query to the current tenant; only the SHA-256 of a
//! token is stored, and each link works once.

use domain::members::InvitationStatus;
use sqlx::postgres::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::id::new_id;
use crate::invitations::like_pattern;
use crate::pagination::{Keyset, Page, page_from_rows};

/// An invitation to a portal, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortalInvitation {
    pub id: Uuid,
    pub portal_id: Uuid,
    pub email: String,
    /// As stored: `pending`, `accepted` or `revoked` ([`Self::status`] tells
    /// expired ones apart).
    pub stored_status: String,
    pub expires_at: OffsetDateTime,
    pub invited_by_name: Option<String>,
    /// Name of the account that accepted it.
    pub account_name: Option<String>,
    pub accepted_at: Option<OffsetDateTime>,
    pub version: i64,
    pub created_at: OffsetDateTime,
}

impl PortalInvitation {
    pub fn keyset(&self) -> Keyset {
        Keyset {
            created_at: self.created_at,
            id: self.id,
        }
    }

    pub fn status(&self, now: OffsetDateTime) -> InvitationStatus {
        InvitationStatus::at(
            &self.stored_status,
            self.expires_at.unix_timestamp(),
            now.unix_timestamp(),
        )
    }
}

/// A new invitation, or one sent again to an email whose invitation was
/// revoked or expired.
#[derive(Debug, Clone, Copy)]
pub struct NewPortalInvitation<'a> {
    pub portal_id: Uuid,
    /// Normalized.
    pub email: &'a str,
    pub token_hash: &'a [u8],
    pub expires_at: OffsetDateTime,
    pub invited_by: Uuid,
}

/// Why a write did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvitationConflict {
    NotFound,
    VersionMismatch,
    /// The email has an open invitation: send it again instead.
    Pending,
    /// The email was invited and accepted: it has access already.
    Accepted,
    /// Revoked: invite the email again instead.
    Revoked,
}

pub type WriteResult<T> = Result<Result<T, InvitationConflict>, sqlx::Error>;

/// Invites `new.email` to the portal: a new invitation, or the revoked or
/// expired one of this email renewed (new token and deadline).
pub async fn invite(conn: &mut PgConnection, new: &NewPortalInvitation<'_>) -> WriteResult<PortalInvitation> {
    let id = sqlx::query_scalar!(
        r#"
        INSERT INTO portal_invitation (id, tenant_id, portal_id, email, token_hash, expires_at, invited_by)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6)
        ON CONFLICT (tenant_id, portal_id, email) DO UPDATE
            SET token_hash = EXCLUDED.token_hash, expires_at = EXCLUDED.expires_at,
                invited_by = EXCLUDED.invited_by, status = 'pending', account_id = NULL,
                accepted_at = NULL, created_at = now(), version = portal_invitation.version + 1
            WHERE portal_invitation.status = 'revoked'
               OR (portal_invitation.status = 'pending' AND portal_invitation.expires_at <= now())
        RETURNING id
        "#,
        new_id(),
        new.portal_id,
        new.email,
        new.token_hash,
        new.expires_at,
        new.invited_by
    )
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(id) = id {
        return Ok(find(conn, new.portal_id, id)
            .await?
            .ok_or(InvitationConflict::NotFound));
    }
    let status = sqlx::query_scalar!(
        "SELECT status FROM portal_invitation WHERE portal_id = $1 AND email = $2",
        new.portal_id,
        new.email
    )
    .fetch_optional(conn)
    .await?;
    Ok(Err(match status.as_deref() {
        Some("accepted") => InvitationConflict::Accepted,
        _ => InvitationConflict::Pending,
    }))
}

struct Row {
    id: Uuid,
    portal_id: Uuid,
    email: String,
    status: String,
    expires_at: OffsetDateTime,
    invited_by_name: Option<String>,
    account_name: Option<String>,
    accepted_at: Option<OffsetDateTime>,
    version: i64,
    created_at: OffsetDateTime,
}

impl From<Row> for PortalInvitation {
    fn from(row: Row) -> Self {
        Self {
            id: row.id,
            portal_id: row.portal_id,
            email: row.email,
            stored_status: row.status,
            expires_at: row.expires_at,
            invited_by_name: row.invited_by_name,
            account_name: row.account_name,
            accepted_at: row.accepted_at,
            version: row.version,
            created_at: row.created_at,
        }
    }
}

/// The invitation `id` of the portal `portal_id`.
pub async fn find(
    conn: &mut PgConnection,
    portal_id: Uuid,
    id: Uuid,
) -> Result<Option<PortalInvitation>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        r#"
        SELECT i.id, i.portal_id, i.email, i.status, i.expires_at,
               inviter.display_name AS "invited_by_name?", invitee.display_name AS "account_name?",
               i.accepted_at, i.version, i.created_at
        FROM portal_invitation i
        LEFT JOIN account inviter ON inviter.id = i.invited_by
        LEFT JOIN account invitee ON invitee.id = i.account_id
        WHERE i.portal_id = $1 AND i.id = $2
        "#,
        portal_id,
        id
    )
    .fetch_optional(conn)
    .await
    .map(|row| row.map(PortalInvitation::from))
}

/// One page of the invitations of a portal, whatever their status, in
/// creation order; `search` is part of the email.
pub async fn list(
    conn: &mut PgConnection,
    portal_id: Uuid,
    search: Option<&str>,
    after: Option<Keyset>,
    limit: usize,
) -> Result<Page<PortalInvitation>, sqlx::Error> {
    let fetch = i64::try_from(limit).unwrap_or(i64::MAX).saturating_add(1);
    let pattern = search.map(like_pattern);
    let rows = sqlx::query_as!(
        Row,
        r#"
        SELECT i.id, i.portal_id, i.email, i.status, i.expires_at,
               inviter.display_name AS "invited_by_name?", invitee.display_name AS "account_name?",
               i.accepted_at, i.version, i.created_at
        FROM portal_invitation i
        LEFT JOIN account inviter ON inviter.id = i.invited_by
        LEFT JOIN account invitee ON invitee.id = i.account_id
        WHERE i.portal_id = $1
          AND ($2::text IS NULL OR i.email LIKE $2)
          AND ($3::timestamptz IS NULL OR (i.created_at, i.id) > ($3, $4::uuid))
        ORDER BY i.created_at, i.id
        LIMIT $5
        "#,
        portal_id,
        pattern,
        after.map(|k| k.created_at),
        after.map(|k| k.id),
        fetch
    )
    .fetch_all(conn)
    .await?;
    let items = rows.into_iter().map(PortalInvitation::from).collect();
    Ok(page_from_rows(items, limit, PortalInvitation::keyset))
}

/// A new token and deadline for an invitation not accepted yet, expired
/// included (sending it again).
pub async fn renew(
    conn: &mut PgConnection,
    portal_id: Uuid,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    token_hash: &[u8],
    expires_at: OffsetDateTime,
) -> WriteResult<PortalInvitation> {
    let renewed = sqlx::query_scalar!(
        r#"
        UPDATE portal_invitation SET token_hash = $4, expires_at = $5, version = version + 1
        WHERE portal_id = $1 AND id = $2 AND status = 'pending'
          AND ($3::bigint[] IS NULL OR version = ANY($3))
        RETURNING id
        "#,
        portal_id,
        id,
        expected_versions,
        token_hash,
        expires_at
    )
    .fetch_optional(&mut *conn)
    .await?;
    match renewed {
        Some(_) => Ok(find(conn, portal_id, id)
            .await?
            .ok_or(InvitationConflict::NotFound)),
        None => Ok(Err(why_not(conn, portal_id, id, &["pending"]).await?)),
    }
}

/// Revokes an invitation, pending or accepted: its link stops working, and
/// the account that accepted it loses the access it gave.
pub async fn revoke(
    conn: &mut PgConnection,
    portal_id: Uuid,
    id: Uuid,
    expected_versions: Option<&[i64]>,
) -> WriteResult<()> {
    let revoked = sqlx::query!(
        r#"
        UPDATE portal_invitation SET status = 'revoked', version = version + 1
        WHERE portal_id = $1 AND id = $2 AND status IN ('pending', 'accepted')
          AND ($3::bigint[] IS NULL OR version = ANY($3))
        "#,
        portal_id,
        id,
        expected_versions
    )
    .execute(&mut *conn)
    .await?;
    if revoked.rows_affected() == 1 {
        Ok(Ok(()))
    } else {
        Ok(Err(why_not(conn, portal_id, id, &["pending", "accepted"]).await?))
    }
}

/// Why the invitation `id` was not written: missing, another version (its
/// status was one of `allowed`), or a status that forbids the write.
async fn why_not(
    conn: &mut PgConnection,
    portal_id: Uuid,
    id: Uuid,
    allowed: &[&str],
) -> Result<InvitationConflict, sqlx::Error> {
    let status = sqlx::query_scalar!(
        "SELECT status FROM portal_invitation WHERE portal_id = $1 AND id = $2",
        portal_id,
        id
    )
    .fetch_optional(conn)
    .await?;
    Ok(match status.as_deref() {
        None => InvitationConflict::NotFound,
        Some(status) if allowed.contains(&status) => InvitationConflict::VersionMismatch,
        Some("accepted") => InvitationConflict::Accepted,
        Some("revoked") => InvitationConflict::Revoked,
        Some(_) => InvitationConflict::Pending,
    })
}

/// The open, unexpired invitation of `token_hash`, if any.
pub async fn find_by_token(
    conn: &mut PgConnection,
    token_hash: &[u8],
) -> Result<Option<PortalInvitation>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        r#"
        SELECT i.id, i.portal_id, i.email, i.status, i.expires_at,
               inviter.display_name AS "invited_by_name?", NULL::text AS "account_name?",
               i.accepted_at, i.version, i.created_at
        FROM portal_invitation i
        LEFT JOIN account inviter ON inviter.id = i.invited_by
        WHERE i.token_hash = $1 AND i.status = 'pending' AND i.expires_at > now()
        "#,
        token_hash
    )
    .fetch_optional(conn)
    .await
    .map(|row| row.map(PortalInvitation::from))
}

/// Marks the invitation accepted by `account_id`, a member of the tenant,
/// once: `false` if it no longer was open.
pub async fn accept(conn: &mut PgConnection, id: Uuid, account_id: Uuid) -> Result<bool, sqlx::Error> {
    let done = sqlx::query!(
        r#"
        UPDATE portal_invitation
        SET status = 'accepted', account_id = $2, accepted_at = now(), version = version + 1
        WHERE id = $1 AND status = 'pending' AND expires_at > now()
        "#,
        id,
        account_id
    )
    .execute(conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Whether `account_id` accepted an invitation to the portal, not revoked since.
pub async fn is_invited(
    conn: &mut PgConnection,
    portal_id: Uuid,
    account_id: Uuid,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"
        SELECT EXISTS (
            SELECT 1 FROM portal_invitation
            WHERE account_id = $1 AND portal_id = $2 AND status = 'accepted'
        ) AS "invited!"
        "#,
        account_id,
        portal_id
    )
    .fetch_one(conn)
    .await
}

// --- Sign-ups -------------------------------------------------------------------

/// A sign-up waiting for its email to be verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignUp {
    pub id: Uuid,
    pub portal_id: Uuid,
    pub email: String,
    pub expires_at: OffsetDateTime,
}

/// Records the sign-up of `email` on the portal, valid until `expires_at`.
pub async fn create_sign_up(
    conn: &mut PgConnection,
    portal_id: Uuid,
    email: &str,
    token_hash: &[u8],
    expires_at: OffsetDateTime,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        INSERT INTO portal_sign_up (id, tenant_id, portal_id, email, token_hash, expires_at)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5)
        "#,
        new_id(),
        portal_id,
        email,
        token_hash,
        expires_at
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// The unused, unexpired sign-up of `token_hash`, if any.
pub async fn find_sign_up(conn: &mut PgConnection, token_hash: &[u8]) -> Result<Option<SignUp>, sqlx::Error> {
    sqlx::query_as!(
        SignUp,
        r#"
        SELECT id, portal_id, email, expires_at FROM portal_sign_up
        WHERE token_hash = $1 AND used_at IS NULL AND expires_at > now()
        "#,
        token_hash
    )
    .fetch_optional(conn)
    .await
}

/// Uses the sign-up `id`, once: `false` if it was used or expired since.
/// Every other sign-up link of the email stops working too.
pub async fn use_sign_up(conn: &mut PgConnection, id: Uuid) -> Result<bool, sqlx::Error> {
    let email = sqlx::query_scalar!(
        r#"
        UPDATE portal_sign_up SET used_at = now(), version = version + 1
        WHERE id = $1 AND used_at IS NULL AND expires_at > now()
        RETURNING email
        "#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(email) = email else {
        return Ok(false);
    };
    sqlx::query!(
        "UPDATE portal_sign_up SET used_at = now(), version = version + 1 WHERE email = $1 AND used_at IS NULL",
        email
    )
    .execute(conn)
    .await?;
    Ok(true)
}

// --- Magic links ----------------------------------------------------------------

/// Records a magic link of `account_id`, a member, to the portal.
pub async fn create_magic_link(
    conn: &mut PgConnection,
    account_id: Uuid,
    portal_id: Uuid,
    token_hash: &[u8],
    expires_at: OffsetDateTime,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        INSERT INTO magic_link (id, tenant_id, account_id, portal_id, token_hash, expires_at)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5)
        "#,
        new_id(),
        account_id,
        portal_id,
        token_hash,
        expires_at
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// A magic link used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsedMagicLink {
    pub account_id: Uuid,
    pub portal_id: Uuid,
}

/// Uses the magic link of `token_hash` to the portal `portal_id`, once:
/// `None` if it is unknown there, expired or already used.
pub async fn consume_magic_link(
    conn: &mut PgConnection,
    portal_id: Uuid,
    token_hash: &[u8],
) -> Result<Option<UsedMagicLink>, sqlx::Error> {
    sqlx::query_as!(
        UsedMagicLink,
        r#"
        UPDATE magic_link SET used_at = now(), version = version + 1
        WHERE token_hash = $1 AND portal_id = $2 AND used_at IS NULL AND expires_at > now()
        RETURNING account_id, portal_id
        "#,
        token_hash,
        portal_id
    )
    .fetch_optional(conn)
    .await
}
