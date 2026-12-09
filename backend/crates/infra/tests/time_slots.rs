//! Integration tests on a real PostgreSQL: fixed time slots (L11-US06) —
//! the exclusion constraint refusing two overlapping slots of a resource,
//! also when two transactions book them at once; a slot going with its
//! assignment; local times read in the series' time zone across daylight
//! saving changes; slots kept in their tenant.

#![allow(clippy::unwrap_used)]

use domain::assignments::Mode;
use domain::dates::Date as LocalDate;
use domain::hierarchy::NodeType;
use domain::resources::Kind;
use domain::time_slot::{Period, Slot};
use infra::accounts::TenantRole;
use infra::assignments::{self, AssignmentInput, StoredSegment};
use infra::db::begin_tenant_tx;
use infra::id::new_id;
use infra::issues::{self, NewIssue};
use infra::nodes::{self, NewNode, NodeFields};
use infra::resources::{self, ResourceInput};
use infra::sqlx::{self, PgConnection};
use infra::time_slots;
use infra::uuid::Uuid;
use serde_json::json;
use testkit::{SeedTenant, TestDb};
use time::Date;
use time::macros::date;

/// 2026-11-19 9:00 UTC, seconds since the epoch.
const NINE: i64 = 1_795_078_800;
const HOUR: i64 = 3600;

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

/// A project `key` of `tenant` with one ticket per summary.
async fn tickets(db: &TestDb, tenant: &SeedTenant, key: &str, summaries: &[&str]) -> Vec<Uuid> {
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
    let mut ids = Vec::new();
    for summary in summaries {
        let issue = issues::create(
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
        .unwrap();
        ids.push(issue.id);
    }
    tx.commit().await.unwrap();
    ids
}

fn on(day: Date, minutes: u32) -> AssignmentInput {
    AssignmentInput {
        provisional: false,
        segments: vec![StoredSegment {
            start: day,
            end: day,
            mode: Mode::HoursPerDay,
            value: minutes,
        }],
    }
}

/// Assigns `resource` to `issue` on 19 November.
async fn assign(conn: &mut PgConnection, issue: Uuid, resource: Uuid) -> Uuid {
    assignments::insert(
        conn,
        new_id(),
        issue,
        resource,
        &on(date!(2026 - 11 - 19), 60),
        None,
    )
    .await
    .unwrap()
    .unwrap()
    .id
}

fn hours(from: i64, to: i64) -> Period {
    Period {
        start: NINE + from * HOUR,
        end: NINE + to * HOUR,
    }
}

async fn slot_count(conn: &mut PgConnection) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM time_slot")
        .fetch_one(conn)
        .await
        .unwrap()
}

#[tokio::test]
async fn overlapping_slots_of_a_resource_are_refused() {
    let db = TestDb::new().await;
    let ids = tickets(
        &db,
        &db.tenant_a,
        "RUN",
        &["Review", "Duty", "Back to back", "Other"],
    )
    .await;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let camille = resource(&mut tx, "Camille Martin").await;
    let dominique = resource(&mut tx, "Dominique Bernard").await;
    let mut assigned = Vec::new();
    for issue in &ids {
        assigned.push(assign(&mut tx, *issue, camille).await);
    }
    // 14:00–15:00 booked; 14:00–18:00 overlaps it and is not.
    assert!(
        time_slots::book(&mut tx, ids[0], camille, assigned[0], hours(5, 6))
            .await
            .unwrap()
    );
    assert!(
        !time_slots::book(&mut tx, ids[1], camille, assigned[1], hours(5, 9))
            .await
            .unwrap()
    );
    // Ending as the other starts: no overlap.
    assert!(
        time_slots::book(&mut tx, ids[2], camille, assigned[2], hours(6, 9))
            .await
            .unwrap()
    );
    // Another resource at the same time: booked.
    let other = assign(&mut tx, ids[3], dominique).await;
    assert!(
        time_slots::book(&mut tx, ids[3], dominique, other, hours(5, 6))
            .await
            .unwrap()
    );
    // One slot per ticket and resource.
    assert!(
        !time_slots::book(&mut tx, ids[0], camille, assigned[0], hours(-4, -3))
            .await
            .unwrap()
    );
    assert_eq!(
        time_slots::of_issue(&mut tx, ids[0]).await.unwrap(),
        [(camille, hours(5, 6))]
    );
    let booked = time_slots::booked(&mut tx, &[camille], hours(4, 7))
        .await
        .unwrap();
    assert_eq!(
        booked
            .iter()
            .map(|b| (b.issue_id, b.summary.as_str(), b.period))
            .collect::<Vec<_>>(),
        [
            (Some(ids[0]), "Review", hours(5, 6)),
            (Some(ids[2]), "Back to back", hours(6, 9))
        ]
    );
    assert_eq!(booked[0].issue_key.as_deref(), Some("RUN-1"));
    tx.commit().await.unwrap();

    // Written without the repository, the database refuses it on its own
    // (exclusion_violation).
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let raw = sqlx::query(
        "INSERT INTO time_slot (id, tenant_id, resource_id, issue_id, assignment_id, period)
         VALUES ($1, app_current_tenant(), $2, $3, $4,
                 tstzrange(to_timestamp($5::double precision), to_timestamp($6::double precision), '[)'))",
    )
    .bind(new_id())
    .bind(camille)
    .bind(ids[1])
    .bind(assigned[1])
    .bind((NINE + 5 * HOUR + 1800) as f64)
    .bind((NINE + 7 * HOUR) as f64)
    .execute(&mut *tx)
    .await
    .unwrap_err();
    assert_eq!(
        raw.as_database_error()
            .and_then(sqlx::error::DatabaseError::code)
            .as_deref(),
        Some("23P01")
    );
}

#[tokio::test]
async fn of_two_concurrent_overlapping_bookings_only_one_is_kept() {
    let db = TestDb::new().await;
    let ids = tickets(&db, &db.tenant_a, "RUN", &["Review", "Duty"]).await;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let camille = resource(&mut tx, "Camille Martin").await;
    let first_assignment = assign(&mut tx, ids[0], camille).await;
    let second_assignment = assign(&mut tx, ids[1], camille).await;
    tx.commit().await.unwrap();

    // The first books 14:00–15:00 and holds its transaction open; the
    // second, booking 14:00–18:00, waits for it, then finds the overlap.
    let mut first = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    assert!(
        time_slots::book(&mut first, ids[0], camille, first_assignment, hours(5, 6))
            .await
            .unwrap()
    );
    let pool = db.app_pool.clone();
    let tenant = db.tenant_a.id;
    let duty = ids[1];
    let second = tokio::spawn(async move {
        let mut tx = begin_tenant_tx(&pool, tenant).await.unwrap();
        let booked = time_slots::book(&mut tx, duty, camille, second_assignment, hours(5, 9))
            .await
            .unwrap();
        tx.commit().await.unwrap();
        booked
    });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(!second.is_finished(), "the second booking waits for the first");
    first.commit().await.unwrap();
    assert!(!second.await.unwrap(), "the overlapping booking is refused");

    // Both committed: one slot only, the first.
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    assert_eq!(slot_count(&mut tx).await, 1);
    assert_eq!(
        time_slots::of_issue(&mut tx, ids[0]).await.unwrap(),
        [(camille, hours(5, 6))]
    );
    assert!(time_slots::of_issue(&mut tx, ids[1]).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_slot_goes_with_its_assignment() {
    let db = TestDb::new().await;
    let ids = tickets(&db, &db.tenant_a, "RUN", &["Review", "Duty"]).await;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let camille = resource(&mut tx, "Camille Martin").await;
    let review = assign(&mut tx, ids[0], camille).await;
    let duty = assign(&mut tx, ids[1], camille).await;
    assert!(
        time_slots::book(&mut tx, ids[0], camille, review, hours(5, 6))
            .await
            .unwrap()
    );
    assert!(
        time_slots::book(&mut tx, ids[1], camille, duty, hours(0, 3))
            .await
            .unwrap()
    );

    // The provisional flag changed alone: the slot stays.
    let mut kept = on(date!(2026 - 11 - 19), 60);
    kept.provisional = true;
    assignments::update(&mut tx, review, None, &kept, None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(time_slots::of_issue(&mut tx, ids[0]).await.unwrap().len(), 1);
    // Its period changed: the slot no longer holds.
    assignments::update(&mut tx, review, None, &on(date!(2026 - 11 - 20), 60), None)
        .await
        .unwrap()
        .unwrap();
    assert!(time_slots::of_issue(&mut tx, ids[0]).await.unwrap().is_empty());
    // Deleted, its slot goes with it.
    assignments::delete(&mut tx, duty, None, None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(slot_count(&mut tx).await, 0);

    // Released by ticket or by assignment.
    assert!(
        time_slots::book(&mut tx, ids[0], camille, review, hours(5, 6))
            .await
            .unwrap()
    );
    assert_eq!(time_slots::release_assignment(&mut tx, review).await.unwrap(), 1);
    assert!(
        time_slots::book(&mut tx, ids[0], camille, review, hours(5, 6))
            .await
            .unwrap()
    );
    assert_eq!(time_slots::release(&mut tx, ids[0]).await.unwrap(), 1);
    assert_eq!(slot_count(&mut tx).await, 0);
}

fn day(y: i32, m: u32, d: u32) -> LocalDate {
    LocalDate::from_ymd(y, m, d).unwrap()
}

fn slot(start: u32, end: u32) -> Slot {
    Slot { start, end }
}

/// An instant as `YYYY-MM-DDTHH:MM` UTC.
fn utc(instant: i64) -> String {
    let at = time::OffsetDateTime::from_unix_timestamp(instant).unwrap();
    format!("{}T{:02}:{:02}", at.date(), at.hour(), at.minute())
}

#[tokio::test]
async fn local_times_are_read_in_the_time_zone_across_daylight_saving_changes() {
    let db = TestDb::new().await;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let wanted = [
        // Monday 9:00–12:00 before and after Paris goes to summer time.
        (day(2027, 3, 22), slot(540, 720)),
        (day(2027, 3, 29), slot(540, 720)),
        // The night clocks jump from 2:00 to 3:00: 2:00–4:00 lasts 1 h.
        (day(2027, 3, 28), slot(120, 240)),
        // The night clocks go back from 3:00 to 2:00: 1:00–4:00 lasts 4 h,
        // 2:30 is the first one.
        (day(2027, 10, 31), slot(60, 240)),
        (day(2027, 10, 31), slot(150, 240)),
    ];
    let periods = time_slots::periods(&mut tx, "Europe/Paris", &wanted)
        .await
        .unwrap();
    let read: Vec<(String, String)> = periods.iter().map(|p| (utc(p.start), utc(p.end))).collect();
    assert_eq!(
        read,
        [
            ("2027-03-22T08:00".to_owned(), "2027-03-22T11:00".to_owned()),
            ("2027-03-29T07:00".to_owned(), "2027-03-29T10:00".to_owned()),
            ("2027-03-28T01:00".to_owned(), "2027-03-28T02:00".to_owned()),
            ("2027-10-30T23:00".to_owned(), "2027-10-31T03:00".to_owned()),
            ("2027-10-31T00:30".to_owned(), "2027-10-31T03:00".to_owned()),
        ]
    );
    // West of UTC, in New York's winter: 9:00 is 14:00 UTC.
    let east_coast = time_slots::periods(
        &mut tx,
        "America/New_York",
        &[(day(2026, 11, 19), slot(540, 600))],
    )
    .await
    .unwrap();
    assert_eq!(utc(east_coast[0].start), "2026-11-19T14:00");
    assert!(
        time_slots::periods(&mut tx, "Europe/Paris", &[])
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn slots_stay_in_their_tenant() {
    let db = TestDb::new().await;
    let a_ids = tickets(&db, &db.tenant_a, "RUN", &["Review"]).await;
    let b_ids = tickets(&db, &db.tenant_b, "OPS", &["Duty"]).await;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let camille = resource(&mut tx, "Camille Martin").await;
    let review = assign(&mut tx, a_ids[0], camille).await;
    assert!(
        time_slots::book(&mut tx, a_ids[0], camille, review, hours(5, 6))
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();

    // Tenant B sees none of them…
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_b.id).await.unwrap();
    assert_eq!(slot_count(&mut tx).await, 0);
    assert!(
        time_slots::booked(&mut tx, &[camille], hours(0, 24))
            .await
            .unwrap()
            .is_empty()
    );
    assert!(time_slots::of_issue(&mut tx, a_ids[0]).await.unwrap().is_empty());
    assert_eq!(time_slots::release(&mut tx, a_ids[0]).await.unwrap(), 0);
    // …and books none on A's resource or assignment.
    let booked = time_slots::book(&mut tx, b_ids[0], camille, review, hours(10, 11)).await;
    assert!(booked.is_err());
    drop(tx);

    // A's slot is still there; B's own resource is booked apart from it.
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_b.id).await.unwrap();
    let dominique = resource(&mut tx, "Dominique Bernard").await;
    let duty = assign(&mut tx, b_ids[0], dominique).await;
    assert!(
        time_slots::book(&mut tx, b_ids[0], dominique, duty, hours(5, 6))
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    assert_eq!(
        time_slots::of_issue(&mut tx, a_ids[0]).await.unwrap(),
        [(camille, hours(5, 6))]
    );
    assert_eq!(slot_count(&mut tx).await, 1);
}
