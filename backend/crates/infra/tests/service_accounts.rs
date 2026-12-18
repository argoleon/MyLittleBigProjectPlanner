//! Integration tests on a real PostgreSQL: service accounts (L15-US04).
//! Row-level security keeps a tenant's service accounts, their grants and
//! their tokens to itself; a service account holds node roles and tokens
//! like a member, is registered as a principal, has no account, and shows
//! under its name as an author.

#![allow(clippy::unwrap_used)]

use domain::api_tokens::{NewToken, Scope, parse_token};
use domain::dates::Date;
use domain::hierarchy::{Health, NodeType};
use domain::service_accounts::Details;
use infra::accounts::TenantRole;
use infra::api_tokens::{self, Owner};
use infra::db::begin_tenant_tx;
use infra::grants::{self, GrantConflict, Grantee, Holder, NewGrant};
use infra::id::new_id;
use infra::nodes::{self, NewNode, NodeFields};
use infra::service_accounts::{self, WriteConflict};
use infra::sqlx::{self, PgConnection};
use infra::uuid::Uuid;
use testkit::{SeedTenant, TestDb};

fn details(name: &str, tenant_role: TenantRole) -> Details {
    Details {
        name: name.to_owned(),
        description: None,
        tenant_role,
    }
}

/// Creates a service account in `tenant`, by `creator`; its id.
async fn create(db: &TestDb, tenant: &SeedTenant, name: &str, creator: Uuid) -> Uuid {
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let id = service_accounts::insert(&mut tx, new_id(), &details(name, TenantRole::Member), creator)
        .await
        .unwrap()
        .unwrap()
        .id;
    tx.commit().await.unwrap();
    id
}

async fn project(conn: &mut PgConnection, key: &str, creator: Uuid) -> Uuid {
    let new = NewNode {
        id: new_id(),
        node_type: NodeType::Project,
        key,
        fields: NodeFields {
            key: None,
            name: key,
            description: "",
            objectives: "",
            start_date: None,
            end_date: None,
            health: Health::OnTrack,
            owners: &[],
        },
        parent: None,
        created_by: creator,
    };
    nodes::insert(conn, &new).await.unwrap().unwrap().id
}

async fn role(conn: &mut PgConnection, label: &str) -> Uuid {
    sqlx::query_scalar("SELECT id FROM role WHERE label ->> 'en' = $1")
        .bind(label)
        .fetch_one(conn)
        .await
        .unwrap()
}

#[tokio::test]
async fn service_accounts_stay_in_their_tenant() {
    let db = TestDb::new().await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let admin = db.add_member(a, TenantRole::TenantAdmin).await;
    let id = create(&db, a, "ERP sync", admin.account_id).await;

    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let found = service_accounts::find(&mut tx, id).await.unwrap().unwrap();
    assert_eq!(found.name, "ERP sync");
    let seen: i64 = sqlx::query_scalar("SELECT count(*) FROM principal WHERE id = ANY($1)")
        .bind(vec![id, admin.account_id])
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(seen, 2, "its own service account and its members");
    assert_eq!(found.tenant_role, TenantRole::Member);
    assert!(found.enabled());
    assert_eq!(found.created_by, Some(admin.account_id));
    assert_eq!(found.created_by_name.as_deref(), Some("Test Member"));
    // The same name, whatever its case, is taken in this tenant only.
    let taken = service_accounts::insert(
        &mut tx,
        new_id(),
        &details("erp SYNC", TenantRole::Member),
        admin.account_id,
    )
    .await
    .unwrap();
    assert_eq!(taken, Err(WriteConflict::NameTaken));
    tx.rollback().await.unwrap();

    let other_admin = db.add_member(b, TenantRole::TenantAdmin).await;
    let mut tx = begin_tenant_tx(&db.app_pool, b.id).await.unwrap();
    assert_eq!(service_accounts::find(&mut tx, id).await.unwrap(), None);
    // Nor is it a principal there.
    let seen: i64 = sqlx::query_scalar("SELECT count(*) FROM principal WHERE id = $1")
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(seen, 0);
    assert!(service_accounts::list(&mut tx).await.unwrap().is_empty());
    // Not even a write reaches it.
    let changed = service_accounts::update(
        &mut tx,
        id,
        None,
        &details("Hijacked", TenantRole::TenantAdmin),
        false,
    )
    .await
    .unwrap();
    assert_eq!(changed, Err(WriteConflict::NotFound));
    tx.commit().await.unwrap();
    create(&db, b, "ERP sync", other_admin.account_id).await;

    // A principal, never an account.
    let kind: String = sqlx::query_scalar("SELECT kind FROM principal WHERE id = $1")
        .bind(id)
        .fetch_one(&db.owner_pool)
        .await
        .unwrap();
    assert_eq!(kind, "service_account");
    let accounts: i64 = sqlx::query_scalar("SELECT count(*) FROM account WHERE id = $1")
        .bind(id)
        .fetch_one(&db.owner_pool)
        .await
        .unwrap();
    assert_eq!(accounts, 0);
}

#[tokio::test]
async fn a_service_account_holds_node_roles_like_a_member() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let admin = db.add_member(a, TenantRole::TenantAdmin).await;
    let id = create(&db, a, "ERP sync", admin.account_id).await;

    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let plat = project(&mut tx, "PLAT", admin.account_id).await;
    let other = project(&mut tx, "OPS", admin.account_id).await;
    let contributor = role(&mut tx, "Contributor").await;
    assert!(
        grants::roles_reaching(&mut tx, id, plat)
            .await
            .unwrap()
            .is_empty()
    );
    let grant = NewGrant {
        id: new_id(),
        node: plat,
        role: contributor,
        grantee: Grantee::ServiceAccount(id),
        created_by: admin.account_id,
    };
    grants::insert(&mut tx, &grant).await.unwrap().unwrap();
    let again = NewGrant {
        id: new_id(),
        ..grant
    };
    // The refused insert aborts what follows it: keep it apart.
    sqlx::query("SAVEPOINT duplicate")
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(
        grants::insert(&mut tx, &again).await.unwrap(),
        Err(GrantConflict::Exists)
    );
    sqlx::query("ROLLBACK TO SAVEPOINT duplicate")
        .execute(&mut *tx)
        .await
        .unwrap();

    assert_eq!(
        grants::roles_reaching(&mut tx, id, plat).await.unwrap(),
        vec![contributor]
    );
    assert!(
        grants::roles_reaching(&mut tx, id, other)
            .await
            .unwrap()
            .is_empty()
    );
    let sight = grants::sight(&mut tx, id).await.unwrap();
    assert!(sight.visible.contains(&plat));
    assert!(!sight.visible.contains(&other));
    let access = grants::access(&mut tx, plat).await.unwrap();
    assert_eq!(
        access[0].holder,
        Holder::ServiceAccount {
            id,
            name: "ERP sync".to_owned()
        }
    );
    // Disabled, it is no longer offered; its grants stay.
    let found = service_accounts::find(&mut tx, id).await.unwrap().unwrap();
    assert!(
        grants::candidates(&mut tx, Some("erp"), 10)
            .await
            .unwrap()
            .iter()
            .any(|c| matches!(c, grants::Candidate::ServiceAccount { id: c, .. } if *c == id))
    );
    service_accounts::update(
        &mut tx,
        id,
        Some(&[found.version]),
        &details("ERP sync", TenantRole::Member),
        true,
    )
    .await
    .unwrap()
    .unwrap();
    assert!(
        grants::candidates(&mut tx, Some("erp"), 10)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        grants::roles_reaching(&mut tx, id, plat).await.unwrap(),
        vec![contributor]
    );
    tx.commit().await.unwrap();

    // Another tenant's service account is no grantee here.
    let b_admin = db.add_member(&db.tenant_b, TenantRole::TenantAdmin).await;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_b.id).await.unwrap();
    let ops = project(&mut tx, "OPS", b_admin.account_id).await;
    let reader = role(&mut tx, "Reader").await;
    let refused = grants::insert(
        &mut tx,
        &NewGrant {
            id: new_id(),
            node: ops,
            role: reader,
            grantee: Grantee::ServiceAccount(id),
            created_by: b_admin.account_id,
        },
    )
    .await
    .unwrap();
    assert_eq!(refused, Err(GrantConflict::ServiceAccountNotFound));
}

#[tokio::test]
async fn a_service_account_owns_tokens_of_its_tenant() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let admin = db.add_member(a, TenantRole::TenantAdmin).await;
    let id = create(&db, a, "ERP sync", admin.account_id).await;
    let new = NewToken {
        name: "Nightly".to_owned(),
        scopes: vec![Scope::TicketsRead],
        expires_on: Date::from_ymd(2099, 3, 31).unwrap(),
    };

    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let (created, value) = api_tokens::create(&mut tx, Owner::ServiceAccount(id), &new)
        .await
        .unwrap();
    assert_eq!(
        api_tokens::count_active(&mut tx, Owner::ServiceAccount(id))
            .await
            .unwrap(),
        1
    );
    // Not the creator's.
    assert_eq!(
        api_tokens::count_active(&mut tx, Owner::Account(admin.account_id))
            .await
            .unwrap(),
        0
    );
    let (lookup, _) = parse_token(&value).unwrap();
    let found = api_tokens::find_by_lookup(&mut tx, lookup)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.owner, Owner::ServiceAccount(id));
    let listed = api_tokens::list_of_service_account(&mut tx, id).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, created.id);
    assert_eq!(
        service_accounts::find(&mut tx, id)
            .await
            .unwrap()
            .unwrap()
            .active_tokens,
        1
    );
    tx.commit().await.unwrap();

    // Another tenant neither finds nor revokes it.
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_b.id).await.unwrap();
    assert!(
        api_tokens::find_by_lookup(&mut tx, lookup)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        !api_tokens::revoke_of_service_account(&mut tx, id, created.id)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();

    // Revoked by its tenant, once.
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    assert!(
        api_tokens::revoke_of_service_account(&mut tx, id, created.id)
            .await
            .unwrap()
    );
    assert!(
        !api_tokens::revoke_of_service_account(&mut tx, id, created.id)
            .await
            .unwrap()
    );
    assert!(
        api_tokens::list_of_service_account(&mut tx, id)
            .await
            .unwrap()
            .is_empty()
    );
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn a_service_account_shows_under_its_name_one_account_or_many_at_a_time() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let admin = db.add_member(a, TenantRole::TenantAdmin).await.account_id;
    let bot = create(&db, a, "Deploy bot", admin).await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let alone: Option<String> = sqlx::query_scalar("SELECT app_member_name($1)")
        .bind(bot)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(alone.as_deref(), Some("Deploy bot"));
    let many = infra::audit::names(&mut tx, &[bot, admin, bot]).await.unwrap();
    assert_eq!(many.get(&bot).map(String::as_str), Some("Deploy bot"));
    assert_eq!(many.get(&admin).map(String::as_str), Some("Test Member"));
    tx.commit().await.unwrap();
    // Another tenant does not see it.
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_b.id).await.unwrap();
    assert!(infra::audit::names(&mut tx, &[bot]).await.unwrap().is_empty());
    tx.commit().await.unwrap();
}
