//! Integration tests on a real PostgreSQL: personal API tokens (L15-US01).
//! Row-level security keeps a tenant's tokens to itself, only a hash of the
//! secret is stored, and the owner lists and revokes their tokens of every
//! tenant, and nobody else's.

#![allow(clippy::unwrap_used)]

use domain::api_tokens::{NewToken, Scope, parse_token};
use domain::dates::Date;
use infra::accounts::{self, AccountType, NewMember, TenantRole};
use infra::api_tokens::{self, Owner, create, find_by_lookup, list_mine, revoke_mine};
use infra::db::{begin_tenant_tx, set_account};
use infra::uuid::Uuid;
use testkit::{SeedTenant, TestDb};

fn token(name: &str, scopes: &[Scope]) -> NewToken {
    NewToken {
        name: name.to_owned(),
        scopes: scopes.to_vec(),
        expires_on: Date::from_ymd(2099, 3, 31).unwrap(),
    }
}

/// Creates a token of `account` in `tenant`; returns its id and value.
async fn issue(db: &TestDb, tenant: &SeedTenant, account: Uuid, new: &NewToken) -> (Uuid, String) {
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let (created, value) = create(&mut tx, Owner::Account(account), new).await.unwrap();
    tx.commit().await.unwrap();
    (created.id, value)
}

/// Makes the account of `email` a member of `tenant` too.
async fn join(db: &TestDb, tenant: &SeedTenant, email: &str) {
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    accounts::add_member(
        &mut tx,
        &NewMember {
            email,
            display_name: "Test Member",
            password_hash: None,
            account_type: AccountType::Internal,
            tenant_role: TenantRole::Member,
            local_account: false,
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn a_token_is_found_by_its_lookup_id_in_its_tenant_only() {
    let db = TestDb::new().await;
    let member = db.add_member(&db.tenant_a, TenantRole::Member).await;
    let (id, value) = issue(
        &db,
        &db.tenant_a,
        member.account_id,
        &token("ERP", &[Scope::TicketsRead]),
    )
    .await;
    let (lookup, secret) = parse_token(&value).unwrap();

    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let found = find_by_lookup(&mut tx, lookup).await.unwrap().unwrap();
    assert_eq!(found.id, id);
    assert_eq!(found.owner, Owner::Account(member.account_id));
    assert_eq!(found.scopes, vec![Scope::TicketsRead]);
    assert!(found.secret_matches(secret));
    let mut wrong = secret.to_owned();
    let last = wrong.pop().unwrap();
    wrong.push(if last == 'A' { 'B' } else { 'A' });
    assert!(!found.secret_matches(&wrong));
    assert!(!found.secret_matches(""));
    assert!(found.is_active(time::OffsetDateTime::now_utc()));
    assert!(found.last_used_at.is_none());
    tx.commit().await.unwrap();

    // Row-level security: tenant B does not see it.
    let mut other = begin_tenant_tx(&db.app_pool, db.tenant_b.id).await.unwrap();
    assert!(find_by_lookup(&mut other, lookup).await.unwrap().is_none());
    // Nor does it see any token without a tenant context.
    let mut none = db.app_pool.begin().await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM api_token")
        .fetch_one(&mut *none)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn only_a_hash_of_the_secret_is_stored() {
    let db = TestDb::new().await;
    let member = db.add_member(&db.tenant_a, TenantRole::Member).await;
    let (_, value) = issue(
        &db,
        &db.tenant_a,
        member.account_id,
        &token("Report", &[Scope::TimeRead]),
    )
    .await;
    let (_, secret) = parse_token(&value).unwrap();

    // Every column of every row, as text, as the database owner sees it.
    let rows: Vec<String> = sqlx::query_scalar("SELECT row_to_json(t)::text FROM api_token t")
        .fetch_all(&db.owner_pool)
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].contains(secret), "{}", rows[0]);
    assert!(!rows[0].contains(&value));
    let stored: Vec<u8> = sqlx::query_scalar("SELECT secret_hash FROM api_token")
        .fetch_one(&db.owner_pool)
        .await
        .unwrap();
    assert_eq!(stored, infra::credentials::token_hash(secret));
    assert!(!String::from_utf8_lossy(&stored).contains(secret));
}

#[tokio::test]
async fn a_token_works_until_the_end_of_its_last_day_in_its_owners_time_zone() {
    let db = TestDb::new().await;
    let member = db.add_member(&db.tenant_a, TenantRole::Member).await;
    db.exec_as_owner(&format!(
        "UPDATE account SET time_zone = 'America/New_York' WHERE id = '{}'",
        member.account_id
    ))
    .await;
    let new = NewToken {
        expires_on: Date::from_ymd(2099, 7, 14).unwrap(),
        ..token("Summer", &[Scope::TicketsRead])
    };
    let (id, _) = issue(&db, &db.tenant_a, member.account_id, &new).await;
    // Midnight after 14 July in New York, in summer time (UTC-4).
    let (expires_on, expires_at): (time::Date, time::OffsetDateTime) =
        sqlx::query_as("SELECT expires_on, expires_at FROM api_token WHERE id = $1")
            .bind(id)
            .fetch_one(&db.owner_pool)
            .await
            .unwrap();
    assert_eq!(expires_on, time::macros::date!(2099 - 07 - 14));
    assert_eq!(expires_at, time::macros::datetime!(2099-07-15 04:00 UTC));

    // In winter (UTC-5), and the tenant's zone (Europe/Paris, UTC+1) without one of its own.
    let winter = NewToken {
        expires_on: Date::from_ymd(2099, 1, 14).unwrap(),
        ..token("Winter", &[Scope::TicketsRead])
    };
    let (winter_id, _) = issue(&db, &db.tenant_a, member.account_id, &winter).await;
    let other = db.add_member(&db.tenant_a, TenantRole::Member).await;
    let (paris_id, _) = issue(&db, &db.tenant_a, other.account_id, &winter).await;
    for (id, expected) in [
        (winter_id, time::macros::datetime!(2099-01-15 05:00 UTC)),
        (paris_id, time::macros::datetime!(2099-01-14 23:00 UTC)),
    ] {
        let at: time::OffsetDateTime = sqlx::query_scalar("SELECT expires_at FROM api_token WHERE id = $1")
            .bind(id)
            .fetch_one(&db.owner_pool)
            .await
            .unwrap();
        assert_eq!(at, expected);
    }
}

#[tokio::test]
async fn expired_and_revoked_tokens_no_longer_work_nor_count() {
    let db = TestDb::new().await;
    let member = db.add_member(&db.tenant_a, TenantRole::Member).await;
    let (expired, expired_value) = issue(
        &db,
        &db.tenant_a,
        member.account_id,
        &token("Old", &[Scope::TicketsRead]),
    )
    .await;
    let (revoked, revoked_value) = issue(
        &db,
        &db.tenant_a,
        member.account_id,
        &token("Gone", &[Scope::TicketsRead]),
    )
    .await;
    issue(
        &db,
        &db.tenant_a,
        member.account_id,
        &token("Live", &[Scope::TicketsRead]),
    )
    .await;
    db.exec_as_owner(&format!(
        "UPDATE api_token SET expires_at = now() - interval '1 second' WHERE id = '{expired}'"
    ))
    .await;

    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    set_account(&mut tx, member.account_id).await.unwrap();
    assert!(revoke_mine(&mut tx, revoked).await.unwrap());
    assert!(!revoke_mine(&mut tx, revoked).await.unwrap(), "already revoked");
    let now = time::OffsetDateTime::now_utc();
    for value in [&expired_value, &revoked_value] {
        let (lookup, _) = parse_token(value).unwrap();
        let found = find_by_lookup(&mut tx, lookup).await.unwrap().unwrap();
        assert!(!found.is_active(now));
    }
    assert_eq!(
        api_tokens::count_active(&mut tx, Owner::Account(member.account_id))
            .await
            .unwrap(),
        1
    );
    // The revoked one leaves the list; the expired one stays, to be revoked.
    let names: Vec<String> = list_mine(&mut tx)
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert_eq!(names, vec!["Live", "Old"]);
}

#[tokio::test]
async fn the_owner_lists_and_revokes_their_tokens_of_every_tenant_and_nobody_elses() {
    let db = TestDb::new().await;
    let member = db.add_member(&db.tenant_a, TenantRole::Member).await;
    join(&db, &db.tenant_b, &member.email).await;
    let someone = db.add_member(&db.tenant_a, TenantRole::Member).await;
    let (in_a, _) = issue(
        &db,
        &db.tenant_a,
        member.account_id,
        &token("A", &[Scope::TicketsRead]),
    )
    .await;
    let (in_b, _) = issue(
        &db,
        &db.tenant_b,
        member.account_id,
        &token("B", &[Scope::TicketsRead, Scope::TimeWrite]),
    )
    .await;
    let (theirs, _) = issue(
        &db,
        &db.tenant_a,
        someone.account_id,
        &token("Theirs", &[Scope::TicketsRead]),
    )
    .await;

    // From tenant A's transaction, the token of B too.
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    set_account(&mut tx, member.account_id).await.unwrap();
    let listed = list_mine(&mut tx).await.unwrap();
    assert_eq!(
        listed.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![in_b, in_a],
        "newest first"
    );
    assert_eq!(listed[0].tenant_id, db.tenant_b.id);
    assert_eq!(listed[0].tenant_slug, db.tenant_b.slug);
    assert_eq!(listed[0].tenant_name, db.tenant_b.name);
    assert_eq!(listed[0].scopes, vec![Scope::TicketsRead, Scope::TimeWrite]);

    // Someone else's token cannot be revoked, even in the same tenant.
    assert!(!revoke_mine(&mut tx, theirs).await.unwrap());
    // Its own of tenant B can, from tenant A.
    assert!(revoke_mine(&mut tx, in_b).await.unwrap());
    tx.commit().await.unwrap();

    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_b.id).await.unwrap();
    let revoked_at: Option<time::OffsetDateTime> =
        sqlx::query_scalar("SELECT revoked_at FROM api_token WHERE id = $1")
            .bind(in_b)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert!(revoked_at.is_some());

    // Without a signed-in account, nothing is listed.
    let mut anonymous = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    assert!(list_mine(&mut anonymous).await.unwrap().is_empty());
    assert!(!revoke_mine(&mut anonymous, theirs).await.unwrap());
}

#[tokio::test]
async fn tokens_go_with_the_membership() {
    let db = TestDb::new().await;
    let member = db.add_member(&db.tenant_a, TenantRole::Member).await;
    issue(
        &db,
        &db.tenant_a,
        member.account_id,
        &token("ERP", &[Scope::TicketsRead]),
    )
    .await;
    db.exec_as_owner(&format!(
        "DELETE FROM membership WHERE account_id = '{}'",
        member.account_id
    ))
    .await;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM api_token")
        .fetch_one(&db.owner_pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn the_last_use_is_recorded() {
    let db = TestDb::new().await;
    let member = db.add_member(&db.tenant_a, TenantRole::Member).await;
    let (id, value) = issue(
        &db,
        &db.tenant_a,
        member.account_id,
        &token("ERP", &[Scope::TicketsRead]),
    )
    .await;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    api_tokens::record_use(&mut tx, id).await.unwrap();
    let (lookup, _) = parse_token(&value).unwrap();
    let found = find_by_lookup(&mut tx, lookup).await.unwrap().unwrap();
    assert!(found.last_used_at.is_some());
}

#[tokio::test]
async fn the_database_refuses_scopes_outside_the_catalog() {
    let db = TestDb::new().await;
    let member = db.add_member(&db.tenant_a, TenantRole::Member).await;
    issue(
        &db,
        &db.tenant_a,
        member.account_id,
        &token("ERP", &[Scope::TicketsRead]),
    )
    .await;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let refused = sqlx::query("UPDATE api_token SET scopes = ARRAY['tickets:delete']")
        .execute(&mut *tx)
        .await;
    assert!(refused.is_err());
}
