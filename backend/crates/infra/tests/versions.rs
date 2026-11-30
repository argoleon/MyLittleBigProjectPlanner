//! Integration tests of the versions' SQL (L09-US06) on a real PostgreSQL:
//! a name unique in its project whatever its case, release and unrelease
//! guarded by status and version, a ticket's fix versions set, moved and
//! dropped when it leaves the project; the query language's `fixVersion`;
//! row-level security keeping versions and fix versions to their tenant.

#![allow(clippy::unwrap_used)]

use domain::hierarchy::{Health, NodeType};
use infra::db::begin_tenant_tx;
use infra::id::new_id;
use infra::nodes::{self, NewNode, NodeFields};
use infra::sqlx::{self, Acquire, PgConnection};
use infra::uuid::Uuid;
use infra::versions::{self, VersionInput, WriteConflict};
use testkit::{SeedTenant, TestDb};
use time::macros::date;

async fn project(conn: &mut PgConnection, key: &str, by: Uuid) -> Uuid {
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
        created_by: by,
    };
    nodes::insert(conn, &new).await.unwrap().unwrap().id
}

/// The ticket `{key}-{number}` of `project`, a task to do.
async fn ticket(conn: &mut PgConnection, project: Uuid, key: &str, number: i32) -> Uuid {
    sqlx::query_scalar(
        r#"
        INSERT INTO issue (id, tenant_id, project_id, key_number, key, type_id, status_id, summary)
        VALUES ($1, app_current_tenant(), $2, $3, $4 || '-' || $3,
                (SELECT t.item_id FROM issue_type t JOIN project_config_version v ON v.id = t.version_id
                 AND v.state = 'published' WHERE t.key = 'task' LIMIT 1),
                (SELECT s.item_id FROM workflow_status s JOIN project_config_version v ON v.id = s.version_id
                 AND v.state = 'published' WHERE s.key = 'todo' LIMIT 1),
                'Ticket ' || $3)
        RETURNING id
        "#,
    )
    .bind(new_id())
    .bind(project)
    .bind(number)
    .bind(key)
    .fetch_one(conn)
    .await
    .unwrap()
}

async fn version(conn: &mut PgConnection, project: Uuid, by: Uuid, name: &str) -> Uuid {
    versions::insert(
        conn,
        new_id(),
        project,
        by,
        &VersionInput {
            name,
            description: None,
            release_date: None,
        },
    )
    .await
    .unwrap()
    .unwrap()
    .id
}

async fn admin_of(db: &TestDb, tenant: &SeedTenant) -> Uuid {
    db.add_member(tenant, infra::accounts::TenantRole::TenantAdmin)
        .await
        .account_id
}

async fn found(conn: &mut PgConnection, query: &str, by: Uuid) -> Vec<String> {
    let context = infra::search::Context {
        account_id: by,
        time_zone: "Europe/Paris",
        visible_projects: None,
        audience: infra::full_text::Audience::Members,
    };
    let parsed = domain::query::parse(query).unwrap();
    let page = infra::search::search(conn, &parsed, &context, None, 50, true)
        .await
        .unwrap_or_else(|e| panic!("{query}: {e:?}"));
    let mut keys: Vec<String> = page.items.into_iter().map(|i| i.key).collect();
    keys.sort();
    keys
}

fn names(fix: &[versions::FixVersion]) -> Vec<(&str, &str)> {
    fix.iter().map(|f| (f.name.as_str(), f.status.as_str())).collect()
}

#[tokio::test]
async fn a_version_name_is_unique_in_its_project_and_releases_are_guarded() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let by = admin_of(&db, a).await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let plat = project(&mut tx, "PLAT", by).await;
    let pay = project(&mut tx, "PAY", by).await;
    let v21 = version(&mut tx, plat, by, "2.1").await;
    // A refused write aborts its transaction: each one in a savepoint.
    let mut savepoint = tx.begin().await.unwrap();
    let taken = versions::insert(
        &mut savepoint,
        new_id(),
        plat,
        by,
        &VersionInput {
            name: " 2.1 ",
            description: None,
            release_date: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(taken, Err(WriteConflict::NameTaken));
    savepoint.rollback().await.unwrap();
    // Another project may have its own 2.1.
    version(&mut tx, pay, by, "2.1").await;
    let later = versions::insert(
        &mut tx,
        new_id(),
        plat,
        by,
        &VersionInput {
            name: "2.2",
            description: Some("  Passkeys  "),
            release_date: Some(date!(2027 - 02 - 15)),
        },
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(later.description.as_deref(), Some("Passkeys"));
    let mut savepoint = tx.begin().await.unwrap();
    let renamed = versions::update(
        &mut savepoint,
        later.id,
        Some(&[later.version]),
        &VersionInput {
            name: "2.1",
            description: None,
            release_date: None,
        },
        None,
    )
    .await
    .unwrap();
    assert_eq!(renamed, Err(WriteConflict::NameTaken));
    savepoint.rollback().await.unwrap();

    // Released once, with its date; not twice; a stale version refused.
    assert_eq!(
        versions::release(&mut tx, v21, Some(&[7]), date!(2026 - 12 - 11))
            .await
            .unwrap(),
        Err(WriteConflict::VersionMismatch)
    );
    let released = versions::release(&mut tx, v21, Some(&[1]), date!(2026 - 12 - 11))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (released.status.as_str(), released.release_date),
        ("released", Some(date!(2026 - 12 - 11)))
    );
    assert!(released.released_at.is_some());
    assert_eq!(
        versions::release(&mut tx, v21, None, date!(2026 - 12 - 12))
            .await
            .unwrap(),
        Err(WriteConflict::VersionMismatch)
    );
    let back = versions::unrelease(&mut tx, v21, None).await.unwrap().unwrap();
    assert_eq!((back.status.as_str(), back.released_at), ("unreleased", None));
    assert_eq!(
        versions::unrelease(&mut tx, v21, None).await.unwrap(),
        Err(WriteConflict::VersionMismatch)
    );
    // By release date, none last; archived ones only if asked for.
    let undated = version(&mut tx, plat, by, "3.0").await;
    let archived = version(&mut tx, plat, by, "1.9").await;
    versions::update(
        &mut tx,
        archived,
        None,
        &VersionInput {
            name: "1.9",
            description: None,
            release_date: None,
        },
        Some("archived"),
    )
    .await
    .unwrap()
    .unwrap();
    let listed = |all: Vec<versions::Version>| all.into_iter().map(|v| v.id).collect::<Vec<_>>();
    assert_eq!(
        listed(versions::of_project(&mut tx, plat, false).await.unwrap()),
        [v21, later.id, undated]
    );
    assert_eq!(
        listed(versions::of_project(&mut tx, plat, true).await.unwrap()),
        [v21, later.id, undated, archived]
    );
    // The database holds a released version to its dates.
    let refused = sqlx::query("UPDATE version SET status = 'released' WHERE id = $1")
        .bind(undated)
        .execute(&mut *tx)
        .await;
    assert!(refused.is_err(), "{refused:?}");
}

#[tokio::test]
async fn tickets_hold_several_versions_moved_on_release_and_dropped_when_leaving_the_project() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let by = admin_of(&db, a).await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let plat = project(&mut tx, "PLAT", by).await;
    let pay = project(&mut tx, "PAY", by).await;
    let v20 = version(&mut tx, plat, by, "2.0.3").await;
    let v21 = version(&mut tx, plat, by, "2.1").await;
    let v22 = version(&mut tx, plat, by, "2.2").await;
    let (t1, t2) = (
        ticket(&mut tx, plat, "PLAT", 1).await,
        ticket(&mut tx, plat, "PLAT", 2).await,
    );
    versions::set_fix_versions(&mut tx, t1, &[v21, v20])
        .await
        .unwrap();
    versions::set_fix_versions(&mut tx, t2, &[v21, v22])
        .await
        .unwrap();
    assert_eq!(
        names(&versions::fix_versions_of(&mut tx, &[t1]).await.unwrap()),
        [("2.0.3", "unreleased"), ("2.1", "unreleased")]
    );
    // Setting replaces.
    versions::set_fix_versions(&mut tx, t1, &[v21]).await.unwrap();
    assert_eq!(
        names(&versions::fix_versions_of(&mut tx, &[t1]).await.unwrap()),
        [("2.1", "unreleased")]
    );
    let tickets = versions::tickets_of(&mut tx, &[v21]).await.unwrap();
    assert_eq!(
        tickets.iter().map(|t| t.key.as_str()).collect::<Vec<_>>(),
        ["PLAT-1", "PLAT-2"]
    );

    // Moved from 2.1 to 2.2: the other versions stay; 2.2 held once.
    versions::move_tickets(&mut tx, &[t1, t2], v21, v22)
        .await
        .unwrap();
    assert_eq!(
        names(&versions::fix_versions_of(&mut tx, &[t1]).await.unwrap()),
        [("2.2", "unreleased")]
    );
    assert_eq!(
        names(&versions::fix_versions_of(&mut tx, &[t2]).await.unwrap()),
        [("2.2", "unreleased")]
    );

    // Leaving for PAY: PLAT's versions go.
    versions::set_fix_versions(&mut tx, t1, &[v20, v22])
        .await
        .unwrap();
    sqlx::query("UPDATE issue SET project_id = $2 WHERE id = $1")
        .bind(t1)
        .bind(pay)
        .execute(&mut *tx)
        .await
        .unwrap();
    let mut dropped: Vec<String> = versions::drop_foreign(&mut tx, &[t1], pay)
        .await
        .unwrap()
        .into_iter()
        .map(|(_, n)| n)
        .collect();
    dropped.sort();
    assert_eq!(dropped, ["2.0.3", "2.2"]);
    assert!(
        versions::fix_versions_of(&mut tx, &[t1])
            .await
            .unwrap()
            .is_empty()
    );

    // Deleting a version takes it off its tickets.
    versions::delete(&mut tx, v22, None).await.unwrap().unwrap();
    assert!(
        versions::fix_versions_of(&mut tx, &[t2])
            .await
            .unwrap()
            .is_empty()
    );
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn the_query_language_finds_tickets_by_fix_version() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let by = admin_of(&db, a).await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let plat = project(&mut tx, "PLAT", by).await;
    let pay = project(&mut tx, "PAY", by).await;
    let plat21 = version(&mut tx, plat, by, "2.1").await;
    let plat203 = version(&mut tx, plat, by, "2.0.3").await;
    let plat22 = version(&mut tx, plat, by, "2.2-beta").await;
    let pay21 = version(&mut tx, pay, by, "2.1").await;
    let p1 = ticket(&mut tx, plat, "PLAT", 1).await;
    let p2 = ticket(&mut tx, plat, "PLAT", 2).await;
    ticket(&mut tx, plat, "PLAT", 3).await;
    let y1 = ticket(&mut tx, pay, "PAY", 1).await;
    versions::set_fix_versions(&mut tx, p1, &[plat21, plat203])
        .await
        .unwrap();
    versions::set_fix_versions(&mut tx, p2, &[plat22]).await.unwrap();
    versions::set_fix_versions(&mut tx, y1, &[pay21]).await.unwrap();

    // A number or a string, whatever the case, in each ticket's project.
    assert_eq!(found(&mut tx, "fixVersion = 2.1", by).await, ["PAY-1", "PLAT-1"]);
    assert_eq!(
        found(&mut tx, "project = PLAT AND fixVersion = \"2.1\"", by).await,
        ["PLAT-1"]
    );
    assert_eq!(found(&mut tx, "fixVersion = \"2.2-BETA\"", by).await, ["PLAT-2"]);
    assert_eq!(
        found(&mut tx, "fixVersion IN (\"2.0.3\", \"2.2-beta\")", by).await,
        ["PLAT-1", "PLAT-2"]
    );
    // A ticket in no version is unknown to `!=` and `NOT IN`.
    assert_eq!(found(&mut tx, "fixVersion != 2.1", by).await, ["PLAT-2"]);
    assert_eq!(found(&mut tx, "fixVersion NOT IN (2.1)", by).await, ["PLAT-2"]);
    assert_eq!(found(&mut tx, "fixVersion IS EMPTY", by).await, ["PLAT-3"]);
    assert_eq!(
        found(&mut tx, "fixVersion IS NOT EMPTY", by).await,
        ["PAY-1", "PLAT-1", "PLAT-2"]
    );
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn versions_and_fix_versions_stay_in_their_tenant() {
    let db = TestDb::new().await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let by = admin_of(&db, a).await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let plat = project(&mut tx, "PLAT", by).await;
    let v21 = version(&mut tx, plat, by, "2.1").await;
    let t1 = ticket(&mut tx, plat, "PLAT", 1).await;
    versions::set_fix_versions(&mut tx, t1, &[v21]).await.unwrap();
    tx.commit().await.unwrap();

    let mut tx = begin_tenant_tx(&db.app_pool, b.id).await.unwrap();
    assert!(
        versions::of_project(&mut tx, plat, true)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(versions::find(&mut tx, v21).await.unwrap(), None);
    assert!(
        versions::fix_versions_of(&mut tx, &[t1])
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        versions::delete(&mut tx, v21, None).await.unwrap(),
        Err(WriteConflict::NotFound)
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM issue_fix_version")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(count, 0);
    tx.commit().await.unwrap();
}
