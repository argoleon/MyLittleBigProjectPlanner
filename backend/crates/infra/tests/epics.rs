//! Integration tests of the SQL of epic progress (L09-US07) on a real
//! PostgreSQL: the tickets under epics at any depth, those of projects out
//! of sight left out though they lead to those in sight; row-level
//! security keeping them to their tenant.

#![allow(clippy::unwrap_used)]

use domain::hierarchy::{Health, NodeType};
use infra::db::begin_tenant_tx;
use infra::id::new_id;
use infra::nodes::{self, NewNode, NodeFields};
use infra::sqlx::{self, PgConnection};
use infra::uuid::Uuid;
use testkit::{SeedTenant, TestDb};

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

/// The ticket `{key}-{number}` of `project` under `parent`.
async fn ticket(
    conn: &mut PgConnection,
    project: Uuid,
    key: &str,
    number: i32,
    parent: Option<Uuid>,
) -> Uuid {
    sqlx::query_scalar(
        r#"
        INSERT INTO issue (id, tenant_id, project_id, key_number, key, type_id, status_id, summary, parent_id)
        VALUES ($1, app_current_tenant(), $2, $3, $4 || '-' || $3,
                (SELECT t.item_id FROM issue_type t JOIN project_config_version v ON v.id = t.version_id
                 AND v.state = 'published' WHERE t.key = 'task' LIMIT 1),
                (SELECT s.item_id FROM workflow_status s JOIN project_config_version v ON v.id = s.version_id
                 AND v.state = 'published' WHERE s.key = 'todo' LIMIT 1),
                'Ticket ' || $3, $5)
        RETURNING id
        "#,
    )
    .bind(new_id())
    .bind(project)
    .bind(number)
    .bind(key)
    .bind(parent)
    .fetch_one(conn)
    .await
    .unwrap()
}

async fn admin_of(db: &TestDb, tenant: &SeedTenant) -> Uuid {
    db.add_member(tenant, infra::accounts::TenantRole::TenantAdmin)
        .await
        .account_id
}

#[tokio::test]
async fn the_tickets_under_epics_are_found_at_any_depth_in_sight_and_in_their_tenant() {
    let db = TestDb::new().await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let by = admin_of(&db, a).await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let plat = project(&mut tx, "PLAT", by).await;
    let secret = project(&mut tx, "SECRET", by).await;
    let epic = ticket(&mut tx, plat, "PLAT", 1, None).await;
    let other = ticket(&mut tx, plat, "PLAT", 2, None).await;
    let story = ticket(&mut tx, plat, "PLAT", 3, Some(epic)).await;
    let deep = ticket(&mut tx, plat, "PLAT", 4, Some(story)).await;
    // Out of sight for some, leading to a ticket in sight.
    let hidden = ticket(&mut tx, secret, "SECRET", 1, Some(epic)).await;
    let under_hidden = ticket(&mut tx, plat, "PLAT", 5, Some(hidden)).await;
    let elsewhere = ticket(&mut tx, plat, "PLAT", 6, Some(other)).await;
    ticket(&mut tx, plat, "PLAT", 7, None).await;
    tx.commit().await.unwrap();

    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let under = |found: Vec<infra::epics::Descendant>, of: Uuid| {
        let mut ids: Vec<Uuid> = found
            .into_iter()
            .filter(|d| d.epic_id == of)
            .map(|d| d.issue_id)
            .collect();
        ids.sort();
        ids
    };
    let mut all = vec![story, deep, hidden, under_hidden];
    all.sort();
    let found = infra::epics::descendants(&mut tx, &[epic, other], None)
        .await
        .unwrap();
    assert_eq!(under(found.clone(), epic), all);
    assert_eq!(under(found, other), [elsewhere]);
    let mut seen = vec![story, deep, under_hidden];
    seen.sort();
    assert_eq!(
        under(
            infra::epics::descendants(&mut tx, &[epic], Some(&[plat]))
                .await
                .unwrap(),
            epic
        ),
        seen
    );
    assert!(
        infra::epics::descendants(&mut tx, &[deep], None)
            .await
            .unwrap()
            .is_empty()
    );
    tx.commit().await.unwrap();

    let mut tx = begin_tenant_tx(&db.app_pool, b.id).await.unwrap();
    assert!(
        infra::epics::descendants(&mut tx, &[epic], None)
            .await
            .unwrap()
            .is_empty()
    );
    tx.commit().await.unwrap();
}
