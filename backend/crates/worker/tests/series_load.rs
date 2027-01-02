//! Integration tests: the future load of recurring series (L11-US03) in
//! `resource_day_load`, against PostgreSQL with row-level security. Beyond
//! the window, the occurrences not yet tickets load each resource of the
//! series up to 12 months ahead; as the window widens, tickets take their
//! occurrences over and every day keeps the same load, never counted twice;
//! a calendar change moves the future load with the occurrences.

#![allow(clippy::unwrap_used)]

use domain::hierarchy::NodeType;
use domain::resources::Kind;
use infra::accounts::TenantRole;
use infra::day_load::{Recompute, Scope};
use infra::db::begin_tenant_tx;
use infra::email::Mailer;
use infra::id::new_id;
use infra::nodes::{self, NewNode, NodeFields};
use infra::recurring_series::{self, NewSeries};
use infra::resources::{self, ResourceInput};
use infra::sqlx::{self, PgConnection};
use infra::uuid::Uuid;
use testkit::{SeedTenant, TestDb};
use time::{Date, Duration};
use worker::Batch;
use worker::jobs::{JobRunner, Jobs};

async fn drain(db: &TestDb) {
    let smtp = infra::config::Secret::new(testkit::smtp_url());
    let (valkey, prefix) = testkit::valkey().await;
    let jobs = Jobs {
        mailer: Mailer::new(&smtp, "Planner <noreply@example.org>").unwrap(),
        exports: infra::exports::ExportStore::new(valkey, prefix),
        storage: None,
        clamav: None,
        public_url: None,
        events: None,
        automation_runs_per_hour: domain::automation::DEFAULT_RUNS_PER_HOUR,
    };
    let runner = JobRunner::new(db.app_pool.clone());
    for _ in 0..3 {
        let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
        sqlx::query("UPDATE job SET run_at = now() WHERE run_at > now()")
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        while runner.next_batch(&jobs).await == Batch::Processed {}
    }
}

/// Today in Europe/Paris, the series' time zone.
async fn today(db: &TestDb) -> Date {
    sqlx::query_scalar("SELECT (now() AT TIME ZONE 'Europe/Paris')::date")
        .fetch_one(&db.owner_pool)
        .await
        .unwrap()
}

async fn set_window(db: &TestDb, t: &SeedTenant, days: i32) {
    sqlx::query("UPDATE tenant SET occurrence_window_days = $2 WHERE id = $1")
        .bind(t.id)
        .bind(days)
        .execute(&db.owner_pool)
        .await
        .unwrap();
}

async fn queue(db: &TestDb, t: &SeedTenant) {
    let mut tx = begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    infra::occurrences::queue(&mut tx, None).await.unwrap();
    tx.commit().await.unwrap();
}

async fn resource(conn: &mut PgConnection, kind: Kind, name: &str) -> Uuid {
    resources::insert(
        conn,
        new_id(),
        &ResourceInput {
            kind,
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

struct Setup {
    series: Uuid,
    resources: [Uuid; 2],
}

/// A weekly series on Wednesdays of 3 h, started three weeks ago, endless,
/// of two resources; no public holiday in the tenant.
async fn setup(db: &TestDb, t: &SeedTenant) -> Setup {
    sqlx::query("UPDATE calendar SET holiday_set = 'none' WHERE tenant_id = $1 AND kind = 'tenant'")
        .bind(t.id)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    let admin = db.add_member(t, TenantRole::TenantAdmin).await.account_id;
    let today = today(db).await;
    let wednesday =
        today - Duration::days(i64::from(today.weekday().number_days_from_monday())) + Duration::days(2);
    let mut tx = begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    let project = nodes::insert(
        &mut tx,
        &NewNode {
            id: new_id(),
            node_type: NodeType::Project,
            key: "RUN",
            fields: NodeFields {
                key: None,
                name: "Operations",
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
    .id;
    let content = infra::tickets::Content::of(&mut tx, project).await.unwrap();
    let task = content.types.iter().find(|t| t.key == "task").unwrap().item_id;
    let resources = [
        resource(&mut tx, Kind::Generic, "On-call phone").await,
        resource(&mut tx, Kind::Generic, "Backup operator").await,
    ];
    let series = recurring_series::insert(
        &mut tx,
        &NewSeries {
            id: new_id(),
            project_id: project,
            summary: "Weekly on-call duty",
            type_id: task,
            priority: "medium",
            rrule: "FREQ=WEEKLY",
            starts_on: wednesday - Duration::weeks(3),
            time_zone: "Europe/Paris",
            exception_dates: &[],
            duration_minutes: 180,
            non_working_day: "next",
            created_by: admin,
            resources: &resources,
        },
    )
    .await
    .unwrap()
    .id;
    tx.commit().await.unwrap();
    Setup { series, resources }
}

/// The load rows of `resource`: (day, minutes, of the series).
async fn rows(db: &TestDb, t: &SeedTenant, resource: Uuid) -> Vec<(Date, i32, bool)> {
    let mut tx = begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    let rows: Vec<(Date, i32, bool)> = sqlx::query_as(
        "SELECT day, minutes, series_id IS NOT NULL FROM resource_day_load WHERE resource_id = $1 ORDER BY day, series_id NULLS FIRST",
    )
    .bind(resource)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    rows
}

/// The Wednesdays from `from` to `to`, included.
fn wednesdays(from: Date, to: Date) -> Vec<Date> {
    let mut day = from;
    let mut found = Vec::new();
    while day <= to {
        if day.weekday() == time::Weekday::Wednesday {
            found.push(day);
        }
        day += Duration::days(1);
    }
    found
}

/// The day before the same day a year after `date`.
fn horizon(date: Date) -> Date {
    let year_on = Date::from_calendar_date(date.year() + 1, date.month(), date.day())
        .unwrap_or_else(|_| Date::from_calendar_date(date.year() + 1, date.month(), 28).unwrap());
    year_on - Duration::days(1)
}

/// Each Wednesday from today to the horizon loads `resource` 3 h once:
/// through its ticket's assignment up to `window` days, through the series
/// beyond.
async fn handed_over(db: &TestDb, t: &SeedTenant, resource: Uuid, window: i64) {
    let today = today(db).await;
    let found = rows(db, t, resource).await;
    let expected: Vec<(Date, i32, bool)> = wednesdays(today, horizon(today))
        .into_iter()
        .map(|d| (d, 180, d > today + Duration::days(window)))
        .collect();
    assert_eq!(found, expected, "window of {window} days");
}

#[tokio::test]
async fn future_load_counts_up_to_a_year_and_hands_over_to_tickets_as_the_window_widens() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let s = setup(&db, a).await;
    set_window(&db, a, 30).await;
    queue(&db, a).await;
    drain(&db).await;
    for resource in s.resources {
        handed_over(&db, a, resource, 30).await;
    }

    // Wider: the tickets take their occurrences over, nothing twice.
    set_window(&db, a, 60).await;
    queue(&db, a).await;
    drain(&db).await;
    for resource in s.resources {
        handed_over(&db, a, resource, 60).await;
    }
    // A rerun changes nothing.
    queue(&db, a).await;
    drain(&db).await;
    handed_over(&db, a, s.resources[0], 60).await;

    // The series' load is in the month aggregates five months ahead.
    let today = today(&db).await;
    let month = Date::from_calendar_date(today.year(), today.month(), 1).unwrap() + Duration::days(155);
    let first = Date::from_calendar_date(month.year(), month.month(), 1).unwrap();
    let last =
        Date::from_calendar_date(month.year(), month.month(), month.month().length(month.year())).unwrap();
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let sums = infra::load_aggregates::compute(
        &mut tx,
        &[(s.resources[0], None)],
        &[domain::workload::Period {
            start: infra::capacity::local_date(first).unwrap(),
            end: infra::capacity::local_date(last).unwrap(),
        }],
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let expected = u32::try_from(wednesdays(first, last).len()).unwrap() * 180;
    assert_eq!(sums[&s.resources[0]][0].load, expected);
}

#[tokio::test]
async fn a_calendar_change_moves_the_future_load_with_its_occurrences() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let s = setup(&db, a).await;
    queue(&db, a).await;
    drain(&db).await;
    let today = today(&db).await;
    let closed = wednesdays(today + Duration::days(150), today + Duration::days(160))[0];

    // A closure that Wednesday: the occurrence moves to Thursday.
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    sqlx::query(
        "INSERT INTO calendar_exception (id, tenant_id, calendar_id, day, kind, label)
         SELECT $1, $2, id, $3, 'non_working', 'Closure' FROM calendar WHERE tenant_id = $2 AND kind = 'tenant'",
    )
    .bind(new_id())
    .bind(a.id)
    .bind(closed)
    .execute(&mut *tx)
    .await
    .unwrap();
    infra::day_load::run(
        &mut tx,
        &Recompute {
            scope: Scope::All,
            from: None,
            until: None,
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    for resource in s.resources {
        let found = rows(&db, a, resource).await;
        let around: Vec<(Date, i32, bool)> = found
            .into_iter()
            .filter(|(d, _, _)| *d >= closed - Duration::days(1) && *d <= closed + Duration::days(2))
            .collect();
        assert_eq!(around, [(closed + Duration::days(1), 180, true)]);
    }
    // Its series is gone: so is its load.
    sqlx::query("DELETE FROM recurring_series WHERE id = $1")
        .bind(s.series)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    let left = rows(&db, a, s.resources[0]).await;
    assert!(left.iter().all(|(_, _, series)| !series));
}
