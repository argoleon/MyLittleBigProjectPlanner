//! Integration tests on a real PostgreSQL: request portals (L13-US01) —
//! slugs unique per tenant, the target project checked, the slug fixed while
//! published, deletion of unpublished portals only, the visibility
//! constraints, and tenant isolation.

#![allow(clippy::unwrap_used)]

use domain::hierarchy::NodeType;
use domain::portals::{PortalInput, Visibility};
use infra::accounts::TenantRole;
use infra::db::begin_tenant_tx;
use infra::id::new_id;
use infra::nodes::{self, NewNode, NodeFields};
use infra::portals::{self, Portal, WriteConflict};
use infra::sqlx::{self, PgConnection};
use infra::uuid::Uuid;
use testkit::{SeedTenant, TestDb};

fn input(slug: &str) -> PortalInput {
    PortalInput {
        name: " IT support ".to_owned(),
        slug: slug.to_owned(),
        visibility: Visibility::Public,
        anonymous_enabled: true,
        self_signup_enabled: true,
    }
}

async fn node(conn: &mut PgConnection, admin: Uuid, node_type: NodeType, name: &str) -> Uuid {
    nodes::insert(
        conn,
        &NewNode {
            id: new_id(),
            node_type,
            key: name,
            fields: NodeFields {
                key: None,
                name,
                description: "",
                objectives: "",
                start_date: None,
                end_date: None,
                health: domain::hierarchy::Health::OnTrack,
                owners: &[],
            },
            parent: None,
            created_by: admin,
        },
    )
    .await
    .unwrap()
    .unwrap()
    .id
}

/// A tenant admin and a project of `tenant`.
async fn setup(db: &TestDb, tenant: &SeedTenant, key: &str) -> (Uuid, Uuid) {
    let admin = db.add_member(tenant, TenantRole::TenantAdmin).await.account_id;
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let project = node(&mut tx, admin, NodeType::Project, key).await;
    tx.commit().await.unwrap();
    (admin, project)
}

async fn create(db: &TestDb, tenant: &SeedTenant, admin: Uuid, project: Uuid, slug: &str) -> Portal {
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let portal = portals::insert(&mut tx, new_id(), project, &input(slug), admin)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
    portal
}

#[tokio::test]
async fn a_portal_is_created_as_a_draft_on_a_project() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let (admin, project) = setup(&db, a, "SUP").await;
    let portal = create(&db, a, admin, project, "it-support").await;
    assert_eq!(portal.name, "IT support");
    assert_eq!(portal.slug, "it-support");
    assert_eq!(portal.project.id, project);
    assert_eq!(portal.project.key, "SUP");
    assert!(!portal.project.archived);
    assert_eq!(portal.visibility, Visibility::Public);
    assert!(portal.anonymous_enabled && portal.self_signup_enabled);
    assert!(!portal.published());
    assert_eq!(portal.version, 1);

    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    assert_eq!(portals::list(&mut tx).await.unwrap(), vec![portal.clone()]);
    assert_eq!(
        portals::find_by_slug(&mut tx, "it-support").await.unwrap(),
        Some(portal)
    );
    assert_eq!(portals::find_by_slug(&mut tx, "other").await.unwrap(), None);
}

#[tokio::test]
async fn slugs_are_unique_per_tenant() {
    let db = TestDb::new().await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let (admin_a, project_a) = setup(&db, a, "SUP").await;
    let (admin_b, project_b) = setup(&db, b, "SUP").await;
    create(&db, a, admin_a, project_a, "help").await;
    // Another tenant may use the same slug.
    create(&db, b, admin_b, project_b, "help").await;

    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let taken = portals::insert(&mut tx, new_id(), project_a, &input("help"), admin_a)
        .await
        .unwrap();
    assert_eq!(taken, Err(WriteConflict::SlugTaken));
    drop(tx);

    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let other = portals::insert(&mut tx, new_id(), project_a, &input("help-2"), admin_a)
        .await
        .unwrap()
        .unwrap();
    let renamed = portals::update(&mut tx, other.id, None, project_a, &input("help"))
        .await
        .unwrap();
    assert_eq!(renamed, Err(WriteConflict::SlugTaken));
}

#[tokio::test]
async fn the_target_must_be_a_live_project_of_the_tenant() {
    let db = TestDb::new().await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let (admin, project) = setup(&db, a, "SUP").await;
    let (_, foreign) = setup(&db, b, "OTH").await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let portfolio = node(&mut tx, admin, NodeType::Portfolio, "EVERY").await;
    let archived = node(&mut tx, admin, NodeType::Project, "OLD").await;
    sqlx::query("UPDATE node SET archived_at = now() WHERE id = $1")
        .bind(archived)
        .execute(&mut *tx)
        .await
        .unwrap();
    for (target, conflict) in [
        (portfolio, WriteConflict::NoProject),
        (foreign, WriteConflict::NoProject),
        (Uuid::from_u128(7), WriteConflict::NoProject),
        (archived, WriteConflict::ProjectArchived),
    ] {
        let created = portals::insert(&mut tx, new_id(), target, &input("help"), admin)
            .await
            .unwrap();
        assert_eq!(created, Err(conflict), "{target}");
    }
    let portal = portals::insert(&mut tx, new_id(), project, &input("help"), admin)
        .await
        .unwrap()
        .unwrap();
    let moved = portals::update(&mut tx, portal.id, None, archived, &input("help"))
        .await
        .unwrap();
    assert_eq!(moved, Err(WriteConflict::ProjectArchived));
    tx.commit().await.unwrap();

    // A portal whose project was archived since still changes, and cannot be published.
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    sqlx::query("UPDATE node SET archived_at = now() WHERE id = $1")
        .bind(project)
        .execute(&mut *tx)
        .await
        .unwrap();
    let mut renamed = input("help");
    renamed.name = "Help".to_owned();
    let changed = portals::update(&mut tx, portal.id, Some(&[1]), project, &renamed)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((changed.name.as_str(), changed.version), ("Help", 2));
    assert!(changed.project.archived);
    let published = portals::set_published(&mut tx, portal.id, None, true)
        .await
        .unwrap();
    assert_eq!(published, Err(WriteConflict::ProjectArchived));
}

#[tokio::test]
async fn publishing_locks_the_slug_and_prevents_deletion() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let (admin, project) = setup(&db, a, "SUP").await;
    let portal = create(&db, a, admin, project, "help").await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();

    let stale = portals::set_published(&mut tx, portal.id, Some(&[9]), true)
        .await
        .unwrap();
    assert_eq!(stale, Err(WriteConflict::VersionMismatch));
    let published = portals::set_published(&mut tx, portal.id, Some(&[1]), true)
        .await
        .unwrap()
        .unwrap();
    assert!(published.published());
    assert_eq!(published.version, 2);
    // Publishing again changes nothing.
    let again = portals::set_published(&mut tx, portal.id, None, true)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(again, published);

    let moved = portals::update(&mut tx, portal.id, None, project, &input("help-desk"))
        .await
        .unwrap();
    assert_eq!(moved, Err(WriteConflict::SlugLocked));
    // Other settings still change.
    let mut internal = input("help");
    internal.visibility = Visibility::Internal;
    internal.anonymous_enabled = false;
    internal.self_signup_enabled = false;
    let changed = portals::update(&mut tx, portal.id, None, project, &internal)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(changed.visibility, Visibility::Internal);
    assert_eq!(
        portals::delete(&mut tx, portal.id, None).await.unwrap(),
        Err(WriteConflict::Published)
    );

    let unpublished = portals::set_published(&mut tx, portal.id, None, false)
        .await
        .unwrap()
        .unwrap();
    assert!(!unpublished.published());
    let renamed = portals::update(&mut tx, portal.id, None, project, &input("help-desk"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(renamed.slug, "help-desk");
    assert_eq!(
        portals::delete(&mut tx, portal.id, Some(&[1])).await.unwrap(),
        Err(WriteConflict::VersionMismatch)
    );
    assert_eq!(
        portals::delete(&mut tx, portal.id, Some(&[renamed.version]))
            .await
            .unwrap(),
        Ok(())
    );
    assert_eq!(portals::find(&mut tx, portal.id).await.unwrap(), None);
    assert_eq!(
        portals::delete(&mut tx, portal.id, None).await.unwrap(),
        Err(WriteConflict::NotFound)
    );
}

#[tokio::test]
async fn the_database_refuses_options_the_visibility_does_not_allow() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let (admin, project) = setup(&db, a, "SUP").await;
    let portal = create(&db, a, admin, project, "help").await;
    for (visibility, anonymous, signup, constraint) in [
        ("authenticated", true, false, "portal_anonymous_public"),
        ("internal", false, true, "portal_signup_visibility"),
        ("invitation_only", false, true, "portal_signup_visibility"),
    ] {
        let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
        let err = sqlx::query(
            "UPDATE portal SET visibility = $2, anonymous_enabled = $3, self_signup_enabled = $4 WHERE id = $1",
        )
        .bind(portal.id)
        .bind(visibility)
        .bind(anonymous)
        .bind(signup)
        .execute(&mut *tx)
        .await
        .unwrap_err();
        let constraint_hit = err
            .as_database_error()
            .and_then(|e| e.constraint().map(str::to_owned));
        assert_eq!(constraint_hit.as_deref(), Some(constraint), "{visibility}");
    }
}

#[tokio::test]
async fn another_tenant_never_sees_nor_changes_a_portal() {
    let db = TestDb::new().await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let (admin, project) = setup(&db, a, "SUP").await;
    let portal = create(&db, a, admin, project, "help").await;

    let mut tx = begin_tenant_tx(&db.app_pool, b.id).await.unwrap();
    assert!(portals::list(&mut tx).await.unwrap().is_empty());
    assert_eq!(portals::find(&mut tx, portal.id).await.unwrap(), None);
    assert_eq!(portals::find_by_slug(&mut tx, "help").await.unwrap(), None);
    assert_eq!(
        portals::set_published(&mut tx, portal.id, None, true)
            .await
            .unwrap(),
        Err(WriteConflict::NotFound)
    );
    assert_eq!(
        portals::delete(&mut tx, portal.id, None).await.unwrap(),
        Err(WriteConflict::NotFound)
    );
    let deleted = sqlx::query("DELETE FROM portal").execute(&mut *tx).await.unwrap();
    assert_eq!(deleted.rows_affected(), 0);
    tx.commit().await.unwrap();

    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    assert_eq!(portals::find(&mut tx, portal.id).await.unwrap(), Some(portal));
}
