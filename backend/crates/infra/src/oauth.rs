//! The OAuth 2.1 authorization server of the current tenant (L15-US03).
//! Rules in `domain::oauth`.
//!
//! Every query runs in the tenant of the request (row-level security):
//! clients, codes and tokens of another tenant are never found. Codes,
//! tokens and client secrets are random 256-bit values shown once; only
//! their SHA-256 hash is stored, and they are found by it. The member lists
//! and revokes the applications they authorized in every tenant with
//! [`list_my_grants`] and [`revoke_my_grant`] (owner-defined functions
//! answering for `app.account_id` only).

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use domain::api_tokens::Scope;
use domain::oauth::Audience;
use domain::oauth::{
    ACCESS_TOKEN_LIFETIME_SECS, ACCESS_TOKEN_PREFIX, CLIENT_ID_PREFIX, CLIENT_SECRET_PREFIX,
    CODE_LIFETIME_SECS, CODE_PREFIX, ClientKind, NewClient, REFRESH_TOKEN_IDLE_DAYS, REFRESH_TOKEN_PREFIX,
};
use sha2::{Digest, Sha256};
use sqlx::postgres::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::credentials::{constant_time_eq_bytes, random_token, token_hash};
use crate::id::new_id;

/// Whether `verifier` is the PKCE verifier of the `S256` `challenge`:
/// URL-safe base64 of its SHA-256 hash, compared in constant time.
pub fn pkce_matches(verifier: &str, challenge: &str) -> bool {
    let computed = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    constant_time_eq_bytes(computed.as_bytes(), challenge.as_bytes())
}

fn scopes_of(codes: &[String]) -> Vec<Scope> {
    // The database only holds codes of the catalog.
    codes.iter().filter_map(|code| Scope::parse(code)).collect()
}

/// The audience stored as `code`; the check constraint allows no other.
fn audience_of(code: &str) -> Audience {
    Audience::parse(code).unwrap_or_default()
}

fn codes_of(scopes: &[Scope]) -> Vec<String> {
    scopes.iter().map(|scope| scope.as_str().to_owned()).collect()
}

/// A new value: `prefix` then 256 random bits.
fn new_value(prefix: &str) -> String {
    format!("{prefix}{}", random_token())
}

// --- Clients ----------------------------------------------------------------------

/// A client of the tenant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Client {
    pub id: Uuid,
    pub client_id: String,
    pub name: String,
    pub redirect_uris: Vec<String>,
    pub kind: ClientKind,
    pub dynamic: bool,
    pub created_at: OffsetDateTime,
    secret_hash: Option<Vec<u8>>,
}

impl Client {
    /// Whether `secret` is this confidential client's, in constant time.
    pub fn secret_matches(&self, secret: &str) -> bool {
        self.secret_hash
            .as_deref()
            .is_some_and(|hash| constant_time_eq_bytes(&token_hash(secret), hash))
    }
}

struct ClientRow {
    id: Uuid,
    client_id: String,
    name: String,
    redirect_uris: Vec<String>,
    kind: String,
    secret_hash: Option<Vec<u8>>,
    dynamic: bool,
    created_at: OffsetDateTime,
}

impl From<ClientRow> for Client {
    fn from(row: ClientRow) -> Self {
        Self {
            id: row.id,
            client_id: row.client_id,
            name: row.name,
            redirect_uris: row.redirect_uris,
            kind: ClientKind::parse(&row.kind).unwrap_or(ClientKind::Public),
            dynamic: row.dynamic,
            created_at: row.created_at,
            secret_hash: row.secret_hash,
        }
    }
}

/// Registers `client`, checked, in the current tenant: by the admin
/// `created_by`, or by itself (`dynamic`). Returns it with its secret,
/// shown this once, for a confidential client.
pub async fn create_client(
    conn: &mut PgConnection,
    client: &NewClient,
    dynamic: bool,
    created_by: Option<Uuid>,
) -> Result<(Client, Option<String>), sqlx::Error> {
    let id_bytes: [u8; 16] = rand::random();
    let client_id = format!("{CLIENT_ID_PREFIX}{}", URL_SAFE_NO_PAD.encode(id_bytes));
    let secret = (client.kind == ClientKind::Confidential).then(|| new_value(CLIENT_SECRET_PREFIX));
    let secret_hash = secret.as_deref().map(token_hash);
    let row = sqlx::query_as!(
        ClientRow,
        r#"
        INSERT INTO oauth_client (id, tenant_id, client_id, name, redirect_uris, kind, secret_hash, dynamic, created_by)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, $7, $8)
        RETURNING id, client_id, name, redirect_uris, kind, secret_hash, dynamic, created_at
        "#,
        new_id(),
        client_id,
        client.name,
        &client.redirect_uris,
        client.kind.as_str(),
        secret_hash,
        dynamic,
        created_by
    )
    .fetch_one(conn)
    .await?;
    Ok((row.into(), secret))
}

/// The client `client_id` of the current tenant.
pub async fn find_client(conn: &mut PgConnection, client_id: &str) -> Result<Option<Client>, sqlx::Error> {
    let row = sqlx::query_as!(
        ClientRow,
        r#"
        SELECT id, client_id, name, redirect_uris, kind, secret_hash, dynamic, created_at
        FROM oauth_client WHERE client_id = $1
        "#,
        client_id
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map(Client::from))
}

/// The clients of the current tenant, newest first.
pub async fn list_clients(conn: &mut PgConnection) -> Result<Vec<Client>, sqlx::Error> {
    let rows = sqlx::query_as!(
        ClientRow,
        r#"
        SELECT id, client_id, name, redirect_uris, kind, secret_hash, dynamic, created_at
        FROM oauth_client ORDER BY created_at DESC, id DESC
        "#
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(Client::from).collect())
}

/// Deletes the client `id`, with its grants and tokens. False when the
/// tenant has no such client.
pub async fn delete_client(conn: &mut PgConnection, id: Uuid) -> Result<bool, sqlx::Error> {
    let done = sqlx::query!("DELETE FROM oauth_client WHERE id = $1", id)
        .execute(conn)
        .await?;
    Ok(done.rows_affected() > 0)
}

// --- Grants and codes ------------------------------------------------------------------

/// Records the consent of the transaction's account to the client `client`
/// with `scopes`: its active grant gets these scopes, or a new grant is made.
/// Then issues an authorization code for `redirect_uri`, the PKCE
/// `code_challenge` and tokens for `audience`. Returns the code, shown once.
pub async fn authorize(
    conn: &mut PgConnection,
    client: Uuid,
    scopes: &[Scope],
    redirect_uri: &str,
    code_challenge: &str,
    audience: Audience,
) -> Result<String, sqlx::Error> {
    let codes = codes_of(scopes);
    let grant = sqlx::query_scalar!(
        r#"
        INSERT INTO oauth_grant (id, tenant_id, account_id, client_id, scopes)
        VALUES ($1, app_current_tenant(), app_current_account(), $2, $3)
        ON CONFLICT (tenant_id, account_id, client_id) WHERE revoked_at IS NULL
        DO UPDATE SET scopes = EXCLUDED.scopes, granted_at = now()
        RETURNING id
        "#,
        new_id(),
        client,
        &codes
    )
    .fetch_one(&mut *conn)
    .await?;
    let code = new_value(CODE_PREFIX);
    let expires_at = OffsetDateTime::now_utc() + time::Duration::seconds(CODE_LIFETIME_SECS);
    sqlx::query!(
        r#"
        INSERT INTO oauth_code (id, tenant_id, grant_id, code_hash, redirect_uri, code_challenge, scopes, expires_at,
                                audience)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, $7, $8)
        "#,
        new_id(),
        grant,
        token_hash(&code),
        redirect_uri,
        code_challenge,
        &codes,
        expires_at,
        audience.as_str()
    )
    .execute(conn)
    .await?;
    Ok(code)
}

/// An authorization code presented at the token endpoint.
#[derive(Debug, Clone)]
pub struct Code {
    /// Also the id of the token family it starts.
    pub id: Uuid,
    pub grant_id: Uuid,
    pub account_id: Uuid,
    /// The client's row id.
    pub client: Uuid,
    pub redirect_uri: String,
    pub code_challenge: String,
    pub scopes: Vec<Scope>,
    /// The resource its tokens are for.
    pub audience: Audience,
    pub expires_at: OffsetDateTime,
    /// Already exchanged: a replay.
    pub used: bool,
    /// Its grant was revoked since.
    pub grant_revoked: bool,
}

/// The code of value `value`, locked, and marked used: a code is
/// exchanged at most once, even by concurrent requests.
pub async fn take_code(conn: &mut PgConnection, value: &str) -> Result<Option<Code>, sqlx::Error> {
    let row = sqlx::query!(
        r#"
        SELECT c.id, c.grant_id, g.account_id, g.client_id AS client, c.redirect_uri, c.code_challenge,
               c.scopes, c.audience, c.expires_at, c.used_at IS NOT NULL AS "used!",
               g.revoked_at IS NOT NULL AS "grant_revoked!"
        FROM oauth_code c JOIN oauth_grant g ON g.id = c.grant_id
        WHERE c.code_hash = $1
        FOR UPDATE OF c
        "#,
        token_hash(value)
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else { return Ok(None) };
    if !row.used {
        sqlx::query!("UPDATE oauth_code SET used_at = now() WHERE id = $1", row.id)
            .execute(conn)
            .await?;
    }
    Ok(Some(Code {
        id: row.id,
        grant_id: row.grant_id,
        account_id: row.account_id,
        client: row.client,
        redirect_uri: row.redirect_uri,
        code_challenge: row.code_challenge,
        scopes: scopes_of(&row.scopes),
        audience: audience_of(&row.audience),
        expires_at: row.expires_at,
        used: row.used,
        grant_revoked: row.grant_revoked,
    }))
}

// --- Tokens -----------------------------------------------------------------------------

/// A pair of tokens just issued, shown once.
#[derive(Debug, Clone)]
pub struct IssuedTokens {
    pub access_token: String,
    pub refresh_token: String,
    pub scopes: Vec<Scope>,
}

/// Issues an access token with `scopes` and a refresh token with
/// `refresh_scopes` (a refresh may narrow the first, never the second), both
/// for `audience`, of the family `family` under the grant `grant`, and
/// records the grant's use. The family's expired tokens are deleted on the
/// way.
pub async fn issue_tokens(
    conn: &mut PgConnection,
    grant: Uuid,
    family: Uuid,
    scopes: &[Scope],
    refresh_scopes: &[Scope],
    audience: Audience,
) -> Result<IssuedTokens, sqlx::Error> {
    let now = OffsetDateTime::now_utc();
    let codes = codes_of(scopes);
    let access_token = new_value(ACCESS_TOKEN_PREFIX);
    let refresh_token = new_value(REFRESH_TOKEN_PREFIX);
    sqlx::query!(
        r#"
        INSERT INTO oauth_access_token (id, tenant_id, grant_id, family_id, token_hash, scopes, expires_at, audience)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, $7)
        "#,
        new_id(),
        grant,
        family,
        token_hash(&access_token),
        &codes,
        now + time::Duration::seconds(ACCESS_TOKEN_LIFETIME_SECS),
        audience.as_str()
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        r#"
        INSERT INTO oauth_refresh_token (id, tenant_id, grant_id, family_id, token_hash, scopes, expires_at, audience)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, $7)
        "#,
        new_id(),
        grant,
        family,
        token_hash(&refresh_token),
        &codes_of(refresh_scopes),
        now + time::Duration::days(REFRESH_TOKEN_IDLE_DAYS),
        audience.as_str()
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!("UPDATE oauth_grant SET last_used_at = now() WHERE id = $1", grant)
        .execute(&mut *conn)
        .await?;
    // The family's expired tokens are of no use any more. Used refresh tokens
    // stay until they expire: presenting one again must still be caught.
    sqlx::query!(
        "DELETE FROM oauth_access_token WHERE family_id = $1 AND expires_at < now()",
        family
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "DELETE FROM oauth_refresh_token WHERE family_id = $1 AND expires_at < now()",
        family
    )
    .execute(conn)
    .await?;
    Ok(IssuedTokens {
        access_token,
        refresh_token,
        scopes: scopes.to_vec(),
    })
}

/// A refresh token presented at the token endpoint.
#[derive(Debug, Clone)]
pub struct RefreshToken {
    pub id: Uuid,
    pub grant_id: Uuid,
    pub family_id: Uuid,
    pub account_id: Uuid,
    /// The client's row id.
    pub client: Uuid,
    pub scopes: Vec<Scope>,
    /// The resource it and the tokens it gives are for.
    pub audience: Audience,
    pub expires_at: OffsetDateTime,
    pub used_at: Option<OffsetDateTime>,
    /// Revoked itself, or its grant.
    pub revoked_at: Option<OffsetDateTime>,
}

/// The refresh token of value `value`, locked.
pub async fn find_refresh_token(
    conn: &mut PgConnection,
    value: &str,
) -> Result<Option<RefreshToken>, sqlx::Error> {
    let row = sqlx::query!(
        r#"
        SELECT r.id, r.grant_id, r.family_id, g.account_id, g.client_id AS client, r.scopes,
               g.scopes AS granted, r.audience,
               r.expires_at, r.used_at, COALESCE(r.revoked_at, g.revoked_at) AS revoked_at
        FROM oauth_refresh_token r JOIN oauth_grant g ON g.id = r.grant_id
        WHERE r.token_hash = $1
        FOR UPDATE OF r
        "#,
        token_hash(value)
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|row| RefreshToken {
        id: row.id,
        grant_id: row.grant_id,
        family_id: row.family_id,
        account_id: row.account_id,
        client: row.client,
        scopes: still_granted(&row.scopes, &row.granted),
        audience: audience_of(&row.audience),
        expires_at: row.expires_at,
        used_at: row.used_at,
        revoked_at: row.revoked_at,
    }))
}

/// The scopes of a token its grant still holds: a member who authorizes the
/// application again with fewer narrows the tokens already issued.
fn still_granted(token: &[String], granted: &[String]) -> Vec<Scope> {
    let held: Vec<String> = token
        .iter()
        .filter(|scope| granted.contains(scope))
        .cloned()
        .collect();
    scopes_of(&held)
}

/// Marks the refresh token `id` used: it has been replaced.
pub async fn mark_refresh_token_used(conn: &mut PgConnection, id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!("UPDATE oauth_refresh_token SET used_at = now() WHERE id = $1", id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Revokes every token of the family `family`.
pub async fn revoke_family(conn: &mut PgConnection, family: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE oauth_refresh_token SET revoked_at = now() WHERE family_id = $1 AND revoked_at IS NULL",
        family
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE oauth_access_token SET revoked_at = now() WHERE family_id = $1 AND revoked_at IS NULL",
        family
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// An access token that works: neither expired nor revoked, nor its grant.
#[derive(Debug, Clone)]
pub struct AccessToken {
    pub id: Uuid,
    pub grant_id: Uuid,
    pub account_id: Uuid,
    pub scopes: Vec<Scope>,
    /// The resource it is for.
    pub audience: Audience,
    pub expires_at: OffsetDateTime,
    pub grant_last_used_at: Option<OffsetDateTime>,
}

/// The access token of value `value` if it works at `now`.
pub async fn find_access_token(
    conn: &mut PgConnection,
    value: &str,
    now: OffsetDateTime,
) -> Result<Option<AccessToken>, sqlx::Error> {
    let row = sqlx::query!(
        r#"
        SELECT a.id, a.grant_id, g.account_id, a.scopes, g.scopes AS granted, a.audience, a.expires_at,
               g.last_used_at AS grant_last_used_at
        FROM oauth_access_token a JOIN oauth_grant g ON g.id = a.grant_id
        WHERE a.token_hash = $1 AND a.revoked_at IS NULL AND a.expires_at > $2 AND g.revoked_at IS NULL
        "#,
        token_hash(value),
        now
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|row| AccessToken {
        id: row.id,
        grant_id: row.grant_id,
        account_id: row.account_id,
        scopes: still_granted(&row.scopes, &row.granted),
        audience: audience_of(&row.audience),
        expires_at: row.expires_at,
        grant_last_used_at: row.grant_last_used_at,
    }))
}

/// Records a use of the grant `grant`.
pub async fn record_grant_use(conn: &mut PgConnection, grant: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!("UPDATE oauth_grant SET last_used_at = now() WHERE id = $1", grant)
        .execute(conn)
        .await?;
    Ok(())
}

/// Revokes the token of value `value` if the client `client` holds it
/// (RFC 7009): an access token alone, a refresh token with its family.
/// Anything else is ignored.
pub async fn revoke_token(conn: &mut PgConnection, value: &str, client: Uuid) -> Result<(), sqlx::Error> {
    let hash = token_hash(value);
    sqlx::query!(
        r#"
        UPDATE oauth_access_token a SET revoked_at = now()
        FROM oauth_grant g
        WHERE a.token_hash = $1 AND g.id = a.grant_id AND g.client_id = $2 AND a.revoked_at IS NULL
        "#,
        hash,
        client
    )
    .execute(&mut *conn)
    .await?;
    let family = sqlx::query_scalar!(
        r#"
        SELECT r.family_id FROM oauth_refresh_token r JOIN oauth_grant g ON g.id = r.grant_id
        WHERE r.token_hash = $1 AND g.client_id = $2
        "#,
        hash,
        client
    )
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(family) = family {
        revoke_family(conn, family).await?;
    }
    Ok(())
}

/// The name of the current tenant, shown on the consent page.
pub async fn tenant_name(conn: &mut PgConnection) -> Result<String, sqlx::Error> {
    sqlx::query_scalar!("SELECT name FROM tenant WHERE id = app_current_tenant()")
        .fetch_one(conn)
        .await
}

// --- The member's grants, in every tenant ---------------------------------------------------

/// An application the signed-in account authorized, as they see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MyGrant {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub tenant_slug: String,
    pub tenant_name: String,
    pub client_name: String,
    pub client_dynamic: bool,
    pub scopes: Vec<Scope>,
    pub granted_at: OffsetDateTime,
    pub last_used_at: Option<OffsetDateTime>,
}

/// The applications the signed-in account authorized, in every tenant.
pub async fn list_my_grants(conn: &mut PgConnection) -> Result<Vec<MyGrant>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT id AS "id!", tenant_id AS "tenant_id!", tenant_slug AS "tenant_slug!",
               tenant_name AS "tenant_name!", client_name AS "client_name!",
               client_dynamic AS "client_dynamic!", scopes AS "scopes!",
               granted_at AS "granted_at!", last_used_at
        FROM app_my_oauth_grants()
        "#
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| MyGrant {
            id: row.id,
            tenant_id: row.tenant_id,
            tenant_slug: row.tenant_slug,
            tenant_name: row.tenant_name,
            client_name: row.client_name,
            client_dynamic: row.client_dynamic,
            scopes: scopes_of(&row.scopes),
            granted_at: row.granted_at,
            last_used_at: row.last_used_at,
        })
        .collect())
}

/// Revokes the signed-in account's grant `id`, in any of its tenants.
/// False when it has no such active grant.
pub async fn revoke_my_grant(conn: &mut PgConnection, id: Uuid) -> Result<bool, sqlx::Error> {
    let revoked = sqlx::query_scalar!(r#"SELECT app_revoke_my_oauth_grant($1) AS "revoked!""#, id)
        .fetch_one(conn)
        .await?;
    Ok(revoked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_s256_hashes_the_verifier() {
        // The challenge computed apart, with Python's hashlib and base64.
        let verifier = "M25iVXpKU3puUjFaYWg3T1NDTDQ0dVotX2tmaG9GbmV0M2Nyb3Y4c0x0";
        let challenge = "mRjyZ9zVS5M5jJ3WfAYOD6XKfMDxkYRvQF44JdsY9KE";
        assert!(pkce_matches(verifier, challenge));
        assert!(!pkce_matches(
            "M25iVXpKU3puUjFaYWg3T1NDTDQ0dVotX2tmaG9GbmV0M2Nyb3Y4c0x1",
            challenge
        ));
        assert!(!pkce_matches(
            verifier,
            "mRjyZ9zVS5M5jJ3WfAYOD6XKfMDxkYRvQF44JdsY9KA"
        ));
        assert!(!pkce_matches(verifier, verifier), "plain is not accepted");
    }

    #[test]
    fn values_carry_their_prefix_and_256_random_bits() {
        let a = new_value(ACCESS_TOKEN_PREFIX);
        let b = new_value(ACCESS_TOKEN_PREFIX);
        assert!(a.starts_with("mlbpp_oat_"));
        assert_eq!(a.len(), "mlbpp_oat_".len() + 43);
        assert_ne!(a, b);
    }
}
