//! Integration tests on a real PostgreSQL: recurring series (L11-US01).
//! Stored with their resources in order and read back; the time zone the
//! table takes; kept in their tenant (row-level security); one ticket per
//! series and occurrence date, a detached one keeping its date.

#![allow(clippy::unwrap_used)]

use domain::hierarchy::NodeType;
use domain::resources::Kind;
use infra::accounts::TenantRole;
use infra::db::begin_tenant_tx;
use infra::id::new_id;
use infra::issues::{self, Issue, NewIssue};
use infra::nodes::{self, NewNode, NodeFields};
use infra::recurring_series::{self as repo, NewSeries};
use infra::resources::{self, ResourceInput};
use infra::sqlx::{self, PgConnection};
use infra::uuid::Uuid;
use serde_json::json;
use testkit::{SeedTenant, TestDb};
use time::macros::date;

/// A project `key` of `tenant` with one ticket per summary, made by a new admin.
async fn tickets(db: &TestDb, tenant: &SeedTenant, key: &str, summaries: &[&str]) -> (Vec<Issue>, Uuid) {
    let admin = db.add_member(tenant, TenantRole::TenantAdmin).await.account_id;
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let node = nodes::insert(
        &mut tx,
        &NewNode {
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
                health: domain::hierarchy::Health::OnTrack,
                owners: &[],
            },
            parent: None,
            created_by: admin,
        },
    )
    .await
    .unwrap()
    .unwrap();
    let fields = json!({});
    let mut issues = Vec::new();
    for summary in summaries {
        issues.push(
            issues::create(
                &mut tx,
                &NewIssue {
                    id: new_id(),
                    project_id: node.id,
                    project_key: key,
                    type_id: Uuid::from_u128(1),
                    status_id: Uuid::from_u128(2),
                    parent_id: None,
                    summary,
                    description: None,
                    priority: "medium",
                    reporter_id: Some(admin),
                    assignee_id: None,
                    start_date: None,
                    due_date: None,
                    fields: &fields,
                },
            )
            .await
            .unwrap(),
        );
    }
    tx.commit().await.unwrap();
    (issues, admin)
}

async fn resource(conn: &mut PgConnection, name: &str) -> Uuid {
    resources::insert(
        conn,
        new_id(),
        &ResourceInput {
            kind: Kind::Generic,
            display_name: Some(name),
            job_title: None,
            account_id: None,
            active: true,
            calendar_id: None,
        },
    )
    .await
    .unwrap()
    .unwrap()
    .id
}

fn new_series<'a>(project: Uuid, author: Uuid, time_zone: &'a str, resources: &'a [Uuid]) -> NewSeries<'a> {
    NewSeries {
        id: new_id(),
        project_id: project,
        summary: "Weekly on-call duty",
        type_id: Uuid::from_u128(1),
        priority: "medium",
        rrule: "FREQ=WEEKLY;BYDAY=MO,TH",
        starts_on: date!(2026 - 11 - 09),
        time_zone,
        exception_dates: &[],
        duration_minutes: 180,
        non_working_day: "next",
        created_by: author,
        resources,
    }
}

#[tokio::test]
async fn a_series_is_stored_with_its_resources_in_order() {
    let db = TestDb::new().await;
    let (issues, admin) = tickets(&db, &db.tenant_a, "RUN", &["Seed"]).await;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let second = resource(&mut tx, "Dominique Bernard").await;
    let first = resource(&mut tx, "Camille Martin").await;
    let exceptions = [date!(2026 - 11 - 19)];
    let resources = [first, second];
    let new = NewSeries {
        exception_dates: &exceptions,
        ..new_series(issues[0].project_id, admin, "Europe/Paris", &resources)
    };
    let series = repo::insert(&mut tx, &new).await.unwrap();
    assert_eq!(series.rrule, "FREQ=WEEKLY;BYDAY=MO,TH");
    assert_eq!(series.exception_dates, exceptions);
    assert_eq!((series.missed.as_str(), series.version), ("stay_open", 1));
    assert_eq!(
        repo::of_project(&mut tx, issues[0].project_id).await.unwrap(),
        std::slice::from_ref(&series)
    );
    let stored = repo::resources_of(&mut tx, &[series.id]).await.unwrap();
    assert_eq!(
        stored.iter().map(|r| r.display_name.as_str()).collect::<Vec<_>>(),
        ["Camille Martin", "Dominique Bernard"]
    );
    assert_eq!(
        repo::active_resources(&mut tx, &[first, Uuid::nil()])
            .await
            .unwrap(),
        [(first, None)]
    );
    assert!(repo::is_time_zone(&mut tx, "America/New_York").await.unwrap());
    assert!(!repo::is_time_zone(&mut tx, "Mars/Olympus").await.unwrap());
    tx.commit().await.unwrap();

    // The table refuses a time zone PostgreSQL does not know.
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    assert!(
        repo::insert(
            &mut tx,
            &new_series(issues[0].project_id, admin, "Mars/Olympus", &[])
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn one_ticket_per_series_and_date_a_detached_one_keeps_its_date() {
    let db = TestDb::new().await;
    let (issues, admin) = tickets(&db, &db.tenant_a, "RUN", &["Occurrence", "Same day", "Next week"]).await;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let series = repo::insert(
        &mut tx,
        &new_series(issues[0].project_id, admin, "Europe/Paris", &[]),
    )
    .await
    .unwrap();
    let attach = "UPDATE issue SET series_id = $2, occurrence_date = $3 WHERE id = $1";
    sqlx::query(attach)
        .bind(issues[0].id)
        .bind(series.id)
        .bind(date!(2026 - 11 - 09))
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(attach)
        .bind(issues[2].id)
        .bind(series.id)
        .bind(date!(2026 - 11 - 16))
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    // A second ticket for the same date is refused.
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let twice = sqlx::query(attach)
        .bind(issues[1].id)
        .bind(series.id)
        .bind(date!(2026 - 11 - 09))
        .execute(&mut *tx)
        .await;
    assert!(twice.is_err());
    drop(tx);
    // A series without its date is refused.
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let dateless = sqlx::query("UPDATE issue SET series_id = $2 WHERE id = $1")
        .bind(issues[1].id)
        .bind(series.id)
        .execute(&mut *tx)
        .await;
    assert!(dateless.is_err());
    drop(tx);

    // The series gone, its tickets stay, detached, with their dates.
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    sqlx::query("DELETE FROM recurring_series WHERE id = $1")
        .bind(series.id)
        .execute(&mut *tx)
        .await
        .unwrap();
    let left: (Option<Uuid>, Option<time::Date>) =
        sqlx::query_as("SELECT series_id, occurrence_date FROM issue WHERE id = $1")
            .bind(issues[0].id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(left, (None, Some(date!(2026 - 11 - 09))));
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn series_stay_in_their_tenant() {
    let db = TestDb::new().await;
    let (a_issues, a_admin) = tickets(&db, &db.tenant_a, "RUN", &["Seed"]).await;
    let (b_issues, _) = tickets(&db, &db.tenant_b, "OPS", &["Seed"]).await;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let a_resource = resource(&mut tx, "Camille Martin").await;
    let resources = [a_resource];
    let series = repo::insert(
        &mut tx,
        &new_series(a_issues[0].project_id, a_admin, "Europe/Paris", &resources),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_b.id).await.unwrap();
    assert_eq!(repo::find(&mut tx, series.id).await.unwrap(), None);
    assert!(
        repo::of_project(&mut tx, a_issues[0].project_id)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        repo::resources_of(&mut tx, &[series.id])
            .await
            .unwrap()
            .is_empty()
    );
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM series_assignment")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(rows, 0);
    // Nor written there: a series of tenant B on tenant A's project, or a
    // ticket of B attached to A's series.
    let author = db
        .add_member(&db.tenant_b, TenantRole::TenantAdmin)
        .await
        .account_id;
    assert!(
        repo::insert(
            &mut tx,
            &new_series(a_issues[0].project_id, author, "Europe/Paris", &[])
        )
        .await
        .is_err()
    );
    drop(tx);
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_b.id).await.unwrap();
    let attached = sqlx::query("UPDATE issue SET series_id = $2, occurrence_date = $3 WHERE id = $1")
        .bind(b_issues[0].id)
        .bind(series.id)
        .bind(date!(2026 - 11 - 09))
        .execute(&mut *tx)
        .await;
    assert!(attached.is_err());
}
