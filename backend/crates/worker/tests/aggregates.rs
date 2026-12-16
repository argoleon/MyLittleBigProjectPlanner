//! Integration tests: the late tickets of the hierarchy's aggregates,
//! counted by the worker when the day changes, against PostgreSQL with
//! row-level security.

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use domain::aggregates::Figures;
use domain::hierarchy::{Health, NodeType};
use infra::accounts::TenantRole;
use infra::aggregates;
use infra::db::begin_tenant_tx;
use infra::id::new_id;
use infra::issues::{self, NewIssue};
use infra::nodes::{self, NewNode, NodeFields};
use infra::sqlx;
use infra::uuid::Uuid;
use testkit::{SeedTenant, TestDb};
use time::Date;
use tokio_util::sync::CancellationToken;

/// A project of `tenant` with one ticket to do for each of `due`.
async fn project(db: &TestDb, tenant: &SeedTenant, due: &[Option<Date>]) -> Uuid {
    let creator = db.add_member(tenant, TenantRole::TenantAdmin).await.account_id;
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let id = new_id();
    let new = NewNode {
        id,
        node_type: NodeType::Project,
        key: "PLAT",
        fields: NodeFields {
            key: None,
            name: "Platform",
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
    nodes::insert(&mut tx, &new).await.unwrap().unwrap();
    let (type_id, status_id): (Uuid, Uuid) = sqlx::query_as(
        "SELECT t.item_id, s.item_id
         FROM node n
         JOIN project_config_version v ON v.config_id = n.config_id AND v.state = 'published'
         JOIN issue_type t ON t.version_id = v.id AND t.key = 'story'
         JOIN workflow_status s ON s.version_id = v.id AND s.is_initial AND s.workflow_id = t.workflow_id
         WHERE n.id = $1",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    for due_date in due {
        let new = NewIssue {
            id: new_id(),
            project_id: id,
            project_key: "PLAT",
            type_id,
            status_id,
            parent_id: None,
            summary: "Work",
            description: None,
            priority: "medium",
            reporter_id: None,
            assignee_id: None,
            start_date: None,
            due_date: *due_date,
            fields: &serde_json::json!({}),
        };
        issues::create(&mut tx, &new).await.unwrap();
    }
    tx.commit().await.unwrap();
    id
}

/// The figures of `project`, once what was marked is computed.
async fn figures(db: &TestDb, tenant: &SeedTenant, project: Uuid) -> Figures {
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    aggregates::recompute(&mut tx).await.unwrap();
    let found = aggregates::find(&mut tx, &[project]).await.unwrap();
    tx.commit().await.unwrap();
    found.get(&project).map(|a| a.figures).unwrap_or_default()
}

/// The day it is in `tenant`, `days` later.
async fn day(db: &TestDb, tenant: &SeedTenant, days: i32) -> Date {
    sqlx::query_scalar("SELECT (now() AT TIME ZONE time_zone)::date + $2 FROM tenant WHERE id = $1")
        .bind(tenant.id)
        .bind(days)
        .fetch_one(&db.owner_pool)
        .await
        .unwrap()
}

/// As if `days` had passed since the figures were computed and the last
/// round done: no late ticket is known yet.
async fn days_pass(db: &TestDb, days: i32) {
    for tenant in [&db.tenant_a, &db.tenant_b] {
        let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
        for table in ["project_figure", "node_aggregate"] {
            let forget = format!("UPDATE {table} SET tickets_late = 0");
            sqlx::query(sqlx::AssertSqlSafe(forget))
                .execute(&mut *tx)
                .await
                .unwrap();
        }
        tx.commit().await.unwrap();
    }
    db.exec_as_owner(&format!("UPDATE late_ticket_round SET day = day - {days}"))
        .await;
    db.exec_as_owner("DELETE FROM job").await;
}

async fn queued(db: &TestDb) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM job WHERE kind = 'node.aggregates' AND status = 'queued'")
        .fetch_one(&db.owner_pool)
        .await
        .unwrap()
}

fn late(todo: u64, late: u64) -> Figures {
    Figures {
        todo,
        late,
        ..Figures::default()
    }
}

#[tokio::test]
async fn a_ticket_becomes_late_when_the_day_changes_in_its_tenant() {
    let db = TestDb::new().await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    // In A: due yesterday, today, and without a date. In B: due last week.
    let (yesterday, today) = (day(&db, a, -1).await, day(&db, a, 0).await);
    let in_a = project(&db, a, &[Some(yesterday), Some(today), None]).await;
    let in_b = project(&db, b, &[Some(day(&db, b, -7).await)]).await;
    assert_eq!(figures(&db, a, in_a).await, late(3, 1), "due today is not late");
    assert_eq!(figures(&db, b, in_b).await, late(1, 1));

    // The first round looks at everything, once a day.
    let mut conn = db.app_pool.acquire().await.unwrap();
    assert_eq!(aggregates::queue_late(&mut conn).await.unwrap(), 2);
    assert_eq!(aggregates::queue_late(&mut conn).await.unwrap(), 0);
    figures(&db, a, in_a).await;
    figures(&db, b, in_b).await;

    // The day after, only what was due in between is counted again.
    days_pass(&db, 1).await;
    assert_eq!(aggregates::queue_late(&mut conn).await.unwrap(), 1);
    assert_eq!(queued(&db).await, 1);
    assert_eq!(figures(&db, a, in_a).await, late(3, 1));
    assert_eq!(figures(&db, b, in_b).await, late(1, 0), "B was not looked at");

    // A worker stopped for a week catches up.
    days_pass(&db, 7).await;
    assert_eq!(aggregates::queue_late(&mut conn).await.unwrap(), 2);
    assert_eq!(figures(&db, a, in_a).await, late(3, 1));
    assert_eq!(figures(&db, b, in_b).await, late(1, 1));
}

#[tokio::test]
async fn the_worker_looks_for_late_tickets_by_itself() {
    let db = TestDb::new().await;
    let yesterday = day(&db, &db.tenant_a, -1).await;
    project(&db, &db.tenant_a, &[Some(yesterday)]).await;
    db.exec_as_owner("DELETE FROM job").await;

    let token = CancellationToken::new();
    let round = tokio::spawn(worker::count_late_tickets(
        db.app_pool.clone(),
        token.clone(),
        Duration::from_secs(3600),
    ));
    tokio::time::timeout(Duration::from_secs(10), async {
        while queued(&db).await == 0 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    token.cancel();
    round.await.unwrap();
}

/// Two people changing tickets of the same project, in transactions open
/// together: neither waits for the other.
#[tokio::test]
async fn changes_to_the_same_project_never_wait_for_each_other() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let one = project(&db, a, &[None]).await;
    let mut first = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let mut second = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        aggregates::mark_tickets_stale(&mut first, &[one]).await.unwrap();
        aggregates::mark_tickets_stale(&mut second, &[one]).await.unwrap();
    })
    .await
    .expect("no lock between them");
    first.commit().await.unwrap();
    second.commit().await.unwrap();
    assert_eq!(figures(&db, a, one).await.todo, 1);
}

/// The end of the migration, on projects whose tickets nothing had counted.
#[tokio::test]
async fn the_migration_has_the_tickets_already_there_counted() {
    let db = TestDb::new().await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let in_a = project(&db, a, &[None, None]).await;
    let in_b = project(&db, b, &[None]).await;
    for table in ["job", "project_ticket_stale", "node_aggregate_stale"] {
        db.exec_as_owner(&format!("DELETE FROM {table}")).await;
    }
    assert_eq!(figures(&db, a, in_a).await, late(0, 0), "as before the migration");

    let migration = include_str!("../../../migrations/20270115000001_hierarchy_ticket_counts.sql");
    let (_, backfill) = migration
        .split_once("-- The tickets created before this migration")
        .unwrap();
    db.exec_as_owner(&format!("-- {backfill}")).await;
    assert_eq!(queued(&db).await, 2, "one job per tenant");
    assert_eq!(figures(&db, a, in_a).await, late(2, 0));
    assert_eq!(figures(&db, b, in_b).await, late(1, 0));
}
