//! Integration tests: the occurrences of recurring series as tickets
//! (L11-US02), made by the worker against PostgreSQL with row-level
//! security. A weekly series started in the past gets a ticket for each
//! occurrence from today to the tenant's window, with its fields, assignee,
//! assignments of the whole duration and history; reruns create nothing
//! twice, a wider window adds the new ones, two workers at once create each
//! occurrence once, an overloading assignment is provisional, and tenants
//! keep their series.

#![allow(clippy::unwrap_used)]

use domain::hierarchy::NodeType;
use domain::resources::Kind;
use infra::accounts::TenantRole;
use infra::assignments::{self, AssignmentInput, StoredSegment};
use infra::db::begin_tenant_tx;
use infra::email::Mailer;
use infra::id::new_id;
use infra::issues::{self, NewIssue};
use infra::nodes::{self, NewNode, NodeFields};
use infra::occurrences;
use infra::recurring_series::{self, NewSeries};
use infra::resources::{self, ResourceInput};
use infra::sqlx::{self, PgConnection};
use infra::uuid::Uuid;
use serde_json::json;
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
        for tenant in [&db.tenant_a, &db.tenant_b] {
            let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
            sqlx::query("UPDATE job SET run_at = now() WHERE run_at > now()")
                .execute(&mut *tx)
                .await
                .unwrap();
            tx.commit().await.unwrap();
        }
        while runner.next_batch(&jobs).await == Batch::Processed {}
    }
}

/// Today in the tenant's time zone (the series take the tenant's).
async fn today(db: &TestDb, t: &SeedTenant) -> Date {
    sqlx::query_scalar("SELECT (now() AT TIME ZONE time_zone)::date FROM tenant WHERE id = $1")
        .bind(t.id)
        .fetch_one(&db.owner_pool)
        .await
        .unwrap()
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

/// No public holiday in the tenant: every Wednesday is a working day.
async fn no_holidays(db: &TestDb, t: &SeedTenant) {
    sqlx::query("UPDATE calendar SET holiday_set = 'none' WHERE tenant_id = $1 AND kind = 'tenant'")
        .bind(t.id)
        .execute(&db.owner_pool)
        .await
        .unwrap();
}

async fn set_window(db: &TestDb, t: &SeedTenant, days: i32) {
    sqlx::query("UPDATE tenant SET occurrence_window_days = $2 WHERE id = $1")
        .bind(t.id)
        .bind(days)
        .execute(&db.owner_pool)
        .await
        .unwrap();
}

struct Setup {
    project: Uuid,
    series: Uuid,
    admin: Uuid,
    member: Uuid,
    person: Uuid,
    generic: Uuid,
    task: Uuid,
}

async fn resource(conn: &mut PgConnection, kind: Kind, name: Option<&str>, account: Option<Uuid>) -> Uuid {
    resources::insert(
        conn,
        new_id(),
        &ResourceInput {
            kind,
            display_name: name,
            job_title: None,
            account_id: account,
            active: true,
            calendar_id: None,
        },
    )
    .await
    .unwrap()
    .unwrap()
    .id
}

/// A project `key` of `t` with a weekly series on Wednesdays, started three
/// weeks ago, of two resources: a member's, then a generic one.
async fn setup(db: &TestDb, t: &SeedTenant, key: &str) -> Setup {
    no_holidays(db, t).await;
    let admin = db.add_member(t, TenantRole::TenantAdmin).await.account_id;
    let member = db.add_member(t, TenantRole::Member).await.account_id;
    let today = today(db, t).await;
    let wednesday =
        today - Duration::days(i64::from(today.weekday().number_days_from_monday())) + Duration::days(2);
    let mut tx = begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    let project = nodes::insert(
        &mut tx,
        &NewNode {
            id: new_id(),
            node_type: NodeType::Project,
            key,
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
    let person = resource(&mut tx, Kind::Person, None, Some(member)).await;
    let generic = resource(&mut tx, Kind::Generic, Some("On-call phone"), None).await;
    let resources = [person, generic];
    let series = recurring_series::insert(
        &mut tx,
        &NewSeries {
            id: new_id(),
            project_id: project,
            summary: "Weekly on-call duty",
            type_id: task,
            priority: "high",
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
    Setup {
        project,
        series,
        admin,
        member,
        person,
        generic,
        task,
    }
}

/// The occurrence tickets of `series`: (occurrence date, start, due, id).
async fn tickets(db: &TestDb, t: &SeedTenant, series: Uuid) -> Vec<(Date, Option<Date>, Option<Date>, Uuid)> {
    let mut tx = begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    let rows: Vec<(Date, Option<Date>, Option<Date>, Uuid)> = sqlx::query_as(
        "SELECT occurrence_date, start_date, due_date, id FROM issue WHERE series_id = $1 ORDER BY occurrence_date",
    )
    .bind(series)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    rows
}

async fn queue(db: &TestDb, t: &SeedTenant, series: Option<Uuid>) {
    let mut tx = begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    occurrences::queue(&mut tx, series).await.unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn occurrences_become_tickets_over_the_window_with_their_assignments() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let s = setup(&db, a, "RUN").await;
    let today = today(&db, a).await;
    queue(&db, a, Some(s.series)).await;
    drain(&db).await;

    // One ticket per Wednesday from today to 90 days ahead; none before.
    let made = tickets(&db, a, s.series).await;
    let expected = wednesdays(today, today + Duration::days(90));
    assert_eq!(made.iter().map(|t| t.0).collect::<Vec<_>>(), expected);
    assert!(
        made.iter()
            .all(|(date, start, due, _)| *start == Some(*date) && *due == Some(*date))
    );

    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let first = issues::find(&mut tx, made[0].3).await.unwrap().unwrap();
    assert_eq!(first.summary, "Weekly on-call duty");
    assert_eq!((first.type_id, first.priority.as_str()), (s.task, "high"));
    assert_eq!(first.project_id, s.project);
    // The member of the first resource; reported by the series' creator.
    assert_eq!(first.assignee_id, Some(s.member));
    assert_eq!(first.reporter_id, Some(s.admin));
    // Both resources, the whole duration each, not provisional.
    let assigned = assignments::of_issue(&mut tx, first.id).await.unwrap();
    let mut seen: Vec<(Uuid, u32, bool)> = assigned
        .iter()
        .map(|x| (x.resource.id, x.segments[0].value, x.provisional))
        .collect();
    seen.sort();
    let mut wanted = vec![(s.person, 180, false), (s.generic, 180, false)];
    wanted.sort();
    assert_eq!(seen, wanted);
    // Created by the system, in the history and the outbox.
    let origin: String =
        sqlx::query_scalar("SELECT origin FROM audit_log WHERE entity_id = $1 AND action = 'created'")
            .bind(first.id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(origin, "system");
    let events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_event WHERE kind = 'issue.created' AND payload ->> 'seriesId' = $1",
    )
    .bind(s.series.to_string())
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(usize::try_from(events).unwrap(), expected.len());
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn reruns_create_nothing_twice_and_a_wider_window_adds_the_new_ones() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let s = setup(&db, a, "RUN").await;
    let today = today(&db, a).await;
    set_window(&db, a, 30).await;
    queue(&db, a, None).await;
    drain(&db).await;
    let in_30 = wednesdays(today, today + Duration::days(30));
    assert_eq!(tickets(&db, a, s.series).await.len(), in_30.len());

    // Again: nothing new.
    queue(&db, a, None).await;
    queue(&db, a, Some(s.series)).await;
    drain(&db).await;
    assert_eq!(tickets(&db, a, s.series).await.len(), in_30.len());

    // 60 days: the Wednesdays entering it, each once.
    set_window(&db, a, 60).await;
    queue(&db, a, None).await;
    drain(&db).await;
    let made = tickets(&db, a, s.series).await;
    assert_eq!(
        made.iter().map(|t| t.0).collect::<Vec<_>>(),
        wednesdays(today, today + Duration::days(60))
    );
}

#[tokio::test]
async fn two_workers_at_once_create_each_occurrence_once() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let s = setup(&db, a, "RUN").await;
    let today = today(&db, a).await;
    let run = || {
        let pool = db.app_pool.clone();
        let tenant = a.id;
        let series = s.series;
        tokio::spawn(async move {
            let mut tx = begin_tenant_tx(&pool, tenant).await.unwrap();
            let done = occurrences::materialize(&mut tx, Some(series)).await.unwrap();
            tx.commit().await.unwrap();
            done.tickets
        })
    };
    let (first, second) = tokio::join!(run(), run());
    let expected = wednesdays(today, today + Duration::days(90)).len();
    // One run made them all, the other found them made.
    let mut counts = [first.unwrap(), second.unwrap()];
    counts.sort_unstable();
    assert_eq!(counts, [0, expected]);
    assert_eq!(tickets(&db, a, s.series).await.len(), expected);
}

#[tokio::test]
async fn an_assignment_that_would_overload_its_resource_is_provisional() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let s = setup(&db, a, "RUN").await;
    let today = today(&db, a).await;
    let busy = wednesdays(today, today + Duration::days(90))[1];
    // The generic resource's whole day taken on the second Wednesday.
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let fields = json!({});
    let other = issues::create(
        &mut tx,
        &NewIssue {
            id: new_id(),
            project_id: s.project,
            project_key: "RUN",
            type_id: s.task,
            status_id: Uuid::from_u128(2),
            parent_id: None,
            summary: "Migration weekend",
            description: None,
            priority: "medium",
            reporter_id: Some(s.admin),
            assignee_id: None,
            start_date: Some(busy),
            due_date: Some(busy),
            fields: &fields,
        },
    )
    .await
    .unwrap();
    assignments::insert(
        &mut tx,
        new_id(),
        other.id,
        s.generic,
        &AssignmentInput {
            provisional: false,
            segments: vec![StoredSegment {
                start: busy,
                end: busy,
                mode: domain::assignments::Mode::HoursPerDay,
                value: 420,
            }],
        },
        Some(s.admin),
    )
    .await
    .unwrap()
    .unwrap();
    let done = occurrences::materialize(&mut tx, Some(s.series)).await.unwrap();
    assert_eq!(done.provisional, 1);
    let ticket: Uuid =
        sqlx::query_scalar("SELECT id FROM issue WHERE series_id = $1 AND occurrence_date = $2")
            .bind(s.series)
            .bind(busy)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    let assigned = assignments::of_issue(&mut tx, ticket).await.unwrap();
    let flags: Vec<(Uuid, bool)> = assigned.iter().map(|x| (x.resource.id, x.provisional)).collect();
    assert!(flags.contains(&(s.generic, true)), "{flags:?}");
    assert!(flags.contains(&(s.person, false)), "{flags:?}");
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn each_tenant_materializes_its_own_series_and_the_daily_round_queues_them_once() {
    let db = TestDb::new().await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let in_a = setup(&db, a, "RUN").await;
    let in_b = setup(&db, b, "OPS").await;

    // The daily round: one job per tenant with series, not twice.
    let mut conn = db.app_pool.acquire().await.unwrap();
    assert_eq!(occurrences::queue_daily(&mut conn).await.unwrap(), 2);
    assert_eq!(occurrences::queue_daily(&mut conn).await.unwrap(), 0);
    drop(conn);

    // Tenant A's run sees none of B's series.
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let done = occurrences::materialize(&mut tx, Some(in_b.series))
        .await
        .unwrap();
    assert_eq!(done.tickets, 0);
    tx.commit().await.unwrap();
    assert!(tickets(&db, b, in_b.series).await.is_empty());

    drain(&db).await;
    assert!(!tickets(&db, a, in_a.series).await.is_empty());
    assert!(!tickets(&db, b, in_b.series).await.is_empty());
    // Each tenant's tickets in its own project.
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let foreign: i64 = sqlx::query_scalar("SELECT count(*) FROM issue WHERE series_id = $1")
        .bind(in_b.series)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(foreign, 0);
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn an_occurrence_moved_to_another_project_leaves_its_series_for_good() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let s = setup(&db, a, "RUN").await;
    set_window(&db, a, 30).await;
    queue(&db, a, Some(s.series)).await;
    drain(&db).await;
    let made = tickets(&db, a, s.series).await;
    let (date, _, _, moved) = made[1];

    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let other = nodes::insert(
        &mut tx,
        &NewNode {
            id: new_id(),
            node_type: NodeType::Project,
            key: "HR",
            fields: NodeFields {
                key: None,
                name: "Human resources",
                description: "",
                objectives: "",
                start_date: None,
                end_date: None,
                health: domain::hierarchy::Health::OnTrack,
                owners: &[],
            },
            parent: None,
            created_by: s.admin,
        },
    )
    .await
    .unwrap()
    .unwrap()
    .id;
    let issue = issues::find(&mut tx, moved).await.unwrap().unwrap();
    issues::move_to(
        &mut tx,
        &issues::Move {
            id: moved,
            project_id: other,
            project_key: "HR",
            type_id: issue.type_id,
            status_id: issue.status_id,
            parent_id: None,
            fields: &issue.fields,
        },
    )
    .await
    .unwrap();
    // The members of the series' project reach it through the series no more.
    assert_eq!(occurrences::series_of(&mut tx, moved).await.unwrap(), None);
    tx.commit().await.unwrap();
    let left = tickets(&db, a, s.series).await;
    assert!(left.iter().all(|t| t.3 != moved), "{left:?}");

    // Its date is not filled again.
    queue(&db, a, Some(s.series)).await;
    drain(&db).await;
    let after = tickets(&db, a, s.series).await;
    assert_eq!(after.len(), made.len() - 1);
    assert!(after.iter().all(|t| t.0 != date), "{after:?}");
}

#[tokio::test]
async fn occurrences_moved_before_the_upgrade_leave_their_series_too() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let s = setup(&db, a, "RUN").await;
    let other = setup(&db, a, "HR").await;
    set_window(&db, a, 30).await;
    queue(&db, a, Some(s.series)).await;
    drain(&db).await;
    let made = tickets(&db, a, s.series).await;
    let (date, _, _, moved) = made[1];
    // As a move left it: in the other project, still in the series.
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    sqlx::query("UPDATE issue SET project_id = $2, key = 'HR-900', key_number = 900 WHERE id = $1")
        .bind(moved)
        .bind(other.project)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    sqlx::raw_sql(include_str!(
        "../../../migrations/20270119000003_moved_occurrences.sql"
    ))
    .execute(&db.owner_pool)
    .await
    .unwrap();
    let left = tickets(&db, a, s.series).await;
    assert_eq!(left.len(), made.len() - 1);
    assert!(left.iter().all(|t| t.3 != moved));
    queue(&db, a, Some(s.series)).await;
    drain(&db).await;
    assert!(tickets(&db, a, s.series).await.iter().all(|t| t.0 != date));
}
