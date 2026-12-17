//! Integration tests on a real PostgreSQL: the OAuth 2.1 storage of each
//! tenant (L15-US03). Row-level security keeps a tenant's clients, codes
//! and tokens to itself, codes are exchanged once, and a member lists and
//! revokes their own authorizations only.

#![allow(clippy::unwrap_used)]

use domain::api_tokens::Scope;
use domain::oauth::{Audience, ClientKind, NewClient};
use infra::accounts::TenantRole;
use infra::db::{begin_tenant_tx, set_account};
use infra::oauth;
use infra::uuid::Uuid;
use testkit::{SeedTenant, TestDb};

const CHALLENGE: &str = "mRjyZ9zVS5M5jJ3WfAYOD6XKfMDxkYRvQF44JdsY9KE";

fn client(name: &str) -> NewClient {
    NewClient {
        name: name.to_owned(),
        redirect_uris: vec!["https://app.example/cb".to_owned()],
        kind: ClientKind::Public,
    }
}

/// Registers a client in `tenant`; its row id and client id.
async fn register(db: &TestDb, tenant: &SeedTenant) -> (Uuid, String) {
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let (created, secret) = oauth::create_client(&mut tx, &client("App"), true, None)
        .await
        .unwrap();
    assert_eq!(secret, None);
    tx.commit().await.unwrap();
    (created.id, created.client_id)
}

/// `account` authorizes `client` in `tenant`: the code.
async fn authorize(db: &TestDb, tenant: &SeedTenant, account: Uuid, client: Uuid) -> String {
    authorize_for(db, tenant, account, client, Audience::Tenant).await
}

/// [`authorize`], for tokens of `audience`.
async fn authorize_for(
    db: &TestDb,
    tenant: &SeedTenant,
    account: Uuid,
    client: Uuid,
    audience: Audience,
) -> String {
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    set_account(&mut tx, account).await.unwrap();
    let code = oauth::authorize(
        &mut tx,
        client,
        &[Scope::TicketsRead],
        "https://app.example/cb",
        CHALLENGE,
        audience,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    code
}

#[tokio::test]
async fn clients_codes_and_tokens_stay_in_their_tenant() {
    let db = TestDb::new().await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let member = db.add_member(a, TenantRole::Member).await;
    let (client, client_id) = register(&db, a).await;
    let code = authorize(&db, a, member.account_id, client).await;
    assert!(code.starts_with("mlbpp_oac_"));

    let mut tx = begin_tenant_tx(&db.app_pool, b.id).await.unwrap();
    assert!(oauth::find_client(&mut tx, &client_id).await.unwrap().is_none());
    assert!(oauth::list_clients(&mut tx).await.unwrap().is_empty());
    assert!(oauth::take_code(&mut tx, &code).await.unwrap().is_none());
    assert!(!oauth::delete_client(&mut tx, client).await.unwrap());
    tx.rollback().await.unwrap();

    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let taken = oauth::take_code(&mut tx, &code).await.unwrap().unwrap();
    let tokens = oauth::issue_tokens(
        &mut tx,
        taken.grant_id,
        taken.id,
        &taken.scopes,
        &taken.scopes,
        taken.audience,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let now = time::OffsetDateTime::now_utc();
    let mut tx = begin_tenant_tx(&db.app_pool, b.id).await.unwrap();
    assert!(
        oauth::find_access_token(&mut tx, &tokens.access_token, now)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        oauth::find_refresh_token(&mut tx, &tokens.refresh_token)
            .await
            .unwrap()
            .is_none()
    );
    tx.rollback().await.unwrap();
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let found = oauth::find_access_token(&mut tx, &tokens.access_token, now)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.account_id, member.account_id);
    assert_eq!(found.scopes, vec![Scope::TicketsRead]);
    // An hour later, it no longer works.
    let later = now + time::Duration::seconds(domain::oauth::ACCESS_TOKEN_LIFETIME_SECS);
    assert!(
        oauth::find_access_token(&mut tx, &tokens.access_token, later)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_code_is_exchanged_once_and_only_its_hash_is_stored() {
    let db = TestDb::new().await;
    let t = &db.tenant_a;
    let member = db.add_member(t, TenantRole::Member).await;
    let (client, _) = register(&db, t).await;
    let code = authorize(&db, t, member.account_id, client).await;

    let mut tx = begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    let first = oauth::take_code(&mut tx, &code).await.unwrap().unwrap();
    assert!(!first.used);
    assert_eq!(first.client, client);
    assert_eq!(first.account_id, member.account_id);
    assert_eq!(first.redirect_uri, "https://app.example/cb");
    tx.commit().await.unwrap();
    let mut tx = begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    let second = oauth::take_code(&mut tx, &code).await.unwrap().unwrap();
    assert!(second.used, "a second exchange is told apart");
    tx.commit().await.unwrap();

    let mut tx = begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    let stored: Vec<u8> = sqlx::query_scalar("SELECT code_hash FROM oauth_code")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(stored, infra::credentials::token_hash(&code), "its hash only");
}

#[tokio::test]
async fn one_active_grant_per_member_and_client_revoked_by_its_member_only() {
    let db = TestDb::new().await;
    let t = &db.tenant_a;
    let member = db.add_member(t, TenantRole::Member).await;
    let other = db.add_member(t, TenantRole::Member).await;
    let (client, _) = register(&db, t).await;
    authorize(&db, t, member.account_id, client).await;
    authorize(&db, t, member.account_id, client).await;

    let mut tx = begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    set_account(&mut tx, member.account_id).await.unwrap();
    let grants = oauth::list_my_grants(&mut tx).await.unwrap();
    assert_eq!(grants.len(), 1, "authorizing again updates the grant");
    assert_eq!(grants[0].client_name, "App");
    assert_eq!(grants[0].tenant_id, t.id);
    tx.commit().await.unwrap();

    let mut tx = begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    set_account(&mut tx, other.account_id).await.unwrap();
    assert!(oauth::list_my_grants(&mut tx).await.unwrap().is_empty());
    assert!(!oauth::revoke_my_grant(&mut tx, grants[0].id).await.unwrap());
    tx.commit().await.unwrap();

    let mut tx = begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    set_account(&mut tx, member.account_id).await.unwrap();
    assert!(oauth::revoke_my_grant(&mut tx, grants[0].id).await.unwrap());
    assert!(oauth::list_my_grants(&mut tx).await.unwrap().is_empty());
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn a_code_for_the_mcp_server_gives_tokens_for_it() {
    let db = TestDb::new().await;
    let t = &db.tenant_a;
    let member = db.add_member(t, TenantRole::Member).await;
    let (client, _) = register(&db, t).await;
    let code = authorize_for(&db, t, member.account_id, client, Audience::Mcp).await;

    let mut tx = begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    let taken = oauth::take_code(&mut tx, &code).await.unwrap().unwrap();
    assert_eq!(taken.audience, Audience::Mcp);
    let tokens = oauth::issue_tokens(
        &mut tx,
        taken.grant_id,
        taken.id,
        &taken.scopes,
        &taken.scopes,
        taken.audience,
    )
    .await
    .unwrap();
    let refresh = oauth::find_refresh_token(&mut tx, &tokens.refresh_token)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(refresh.audience, Audience::Mcp);
    tx.commit().await.unwrap();

    let now = time::OffsetDateTime::now_utc();
    let mut tx = begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    let access = oauth::find_access_token(&mut tx, &tokens.access_token, now)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(access.audience, Audience::Mcp);
    let lifetime = (access.expires_at - now).whole_seconds();
    assert!(
        (domain::oauth::ACCESS_TOKEN_LIFETIME_SECS - 60..=domain::oauth::ACCESS_TOKEN_LIFETIME_SECS)
            .contains(&lifetime),
        "{lifetime}"
    );

    // A code that named no resource is for the tenant as a whole.
    let plain = authorize(&db, t, member.account_id, client).await;
    let taken = oauth::take_code(&mut tx, &plain).await.unwrap().unwrap();
    assert_eq!(taken.audience, Audience::Tenant);
    tx.commit().await.unwrap();
}
