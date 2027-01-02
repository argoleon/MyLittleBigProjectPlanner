//! Integration tests: missed occurrences of recurring series (L11-US05),
//! against PostgreSQL with row-level security. The daily round marks the
//! open occurrences whose day passed late and notifies their assignee once;
//! a series closing its missed occurrences closes them, as not done, when
//! the next occurrence's day comes; a done occurrence is no longer late;
//! tenants keep their own.

#![allow(clippy::unwrap_used)]

use domain::hierarchy::NodeType;
use domain::resources::Kind;
use infra::accounts::TenantRole;
use infra::db::begin_tenant_tx;
use infra::email::Mailer;
use infra::id::new_id;
use infra::nodes::{self, NewNode, NodeFields};
use infra::recurring_series::{self, NewSeries};
use infra::resources::{self, ResourceInput};
use infra::sqlx;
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

/// The worker's round: every series of `t`, then the missed ones.
async fn round(db: &TestDb, t: &SeedTenant) {
    let mut tx = begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    infra::occurrences::queue(&mut tx, None).await.unwrap();
    tx.commit().await.unwrap();
    drain(db).await;
}

/// A tenant transaction of `t`: row-level security applies to everyone.
async fn tx_of(db: &TestDb, t: &SeedTenant) -> infra::sqlx::Transaction<'static, infra::sqlx::Postgres> {
    begin_tenant_tx(&db.app_pool, t.id).await.unwrap()
}

async fn today(db: &TestDb) -> Date {
    sqlx::query_scalar("SELECT (now() AT TIME ZONE 'Europe/Paris')::date")
        .fetch_one(&db.owner_pool)
        .await
        .unwrap()
}

struct Setup {
    series: Uuid,
    member: Uuid,
    /// Two occurrences moved two weeks and one week back: missed.
    old: Uuid,
    recent: Uuid,
}

/// A weekly series of `t` on tomorrow's weekday, its first resource a
/// member's; its occurrences made, the first two moved into the past.
async fn setup(db: &TestDb, t: &SeedTenant, key: &str) -> Setup {
    let mut tx = tx_of(db, t).await;
    sqlx::query("UPDATE calendar SET holiday_set = 'none' WHERE kind = 'tenant'")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let admin = db.add_member(t, TenantRole::TenantAdmin).await.account_id;
    let member = db.add_member(t, TenantRole::Member).await.account_id;
    let tomorrow = today(db).await + Duration::days(1);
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
    // The default configuration, whose rules say whom to notify; the
    // member sees the project.
    let config = infra::configs::default_id(&mut tx).await.unwrap().unwrap();
    assert!(infra::configs::assign(&mut tx, project, config).await.unwrap());
    let role: Uuid = sqlx::query_scalar("SELECT id FROM role WHERE label ->> 'en' = 'Contributor'")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    infra::grants::insert(
        &mut tx,
        &infra::grants::NewGrant {
            id: new_id(),
            node: project,
            role,
            grantee: infra::grants::Grantee::Member(member),
            created_by: admin,
        },
    )
    .await
    .unwrap()
    .unwrap();
    let content = infra::tickets::Content::of(&mut tx, project).await.unwrap();
    let task = content.types.iter().find(|t| t.key == "task").unwrap().item_id;
    let person = resources::insert(
        &mut tx,
        new_id(),
        &ResourceInput {
            kind: Kind::Person,
            display_name: None,
            job_title: None,
            account_id: Some(member),
            active: true,
            calendar_id: None,
        },
    )
    .await
    .unwrap()
    .unwrap()
    .id;
    let series = recurring_series::insert(
        &mut tx,
        &NewSeries {
            id: new_id(),
            project_id: project,
            summary: "Weekly backup check",
            type_id: task,
            priority: "medium",
            rrule: "FREQ=WEEKLY",
            starts_on: tomorrow,
            time_zone: "Europe/Paris",
            exception_dates: &[],
            duration_minutes: 60,
            non_working_day: "next",
            created_by: admin,
            resources: &[person],
        },
    )
    .await
    .unwrap()
    .id;
    tx.commit().await.unwrap();
    round(db, t).await;
    // The first two occurrences, as if made weeks ago and missed.
    let mut tx = tx_of(db, t).await;
    let ids: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM issue WHERE series_id = $1 ORDER BY occurrence_date LIMIT 2")
            .bind(series)
            .fetch_all(&mut *tx)
            .await
            .unwrap();
    for (id, weeks) in ids.iter().zip([2, 1]) {
        let day = tomorrow - Duration::weeks(weeks);
        sqlx::query("UPDATE issue SET start_date = $2, due_date = $2, occurrence_date = $2 WHERE id = $1")
            .bind(id)
            .bind(day)
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    Setup {
        series,
        member,
        old: ids[0],
        recent: ids[1],
    }
}

/// `(late since, not done, done)` of the ticket `id` of `t`.
async fn state(db: &TestDb, t: &SeedTenant, id: Uuid) -> (Option<Date>, bool, bool) {
    let mut tx = tx_of(db, t).await;
    let found = sqlx::query_as(
        "SELECT i.late_since, i.not_done, EXISTS (
             SELECT 1 FROM workflow_status ws JOIN project_config_version v ON v.id = ws.version_id AND v.state = 'published'
             WHERE ws.item_id = i.status_id AND ws.category = 'done')
         FROM issue i WHERE i.id = $1",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    found
}

/// A count of `t` from `sql`, given `id`.
async fn count(db: &TestDb, t: &SeedTenant, sql: &'static str, id: Uuid) -> i64 {
    let mut tx = tx_of(db, t).await;
    let found = sqlx::query_scalar(sql)
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    found
}

async fn notified(db: &TestDb, t: &SeedTenant, account: Uuid) -> i64 {
    count(
        db,
        t,
        "SELECT count(*) FROM notification WHERE account_id = $1 AND event = 'occurrence_late'",
        account,
    )
    .await
}

async fn day_of(db: &TestDb, t: &SeedTenant, id: Uuid) -> Date {
    let mut tx = tx_of(db, t).await;
    let day = sqlx::query_scalar("SELECT occurrence_date FROM issue WHERE id = $1")
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    day
}

#[tokio::test]
async fn missed_occurrences_are_marked_late_once_and_their_assignee_alerted() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let s = setup(&db, a, "RUN").await;
    let today = today(&db).await;
    round(&db, a).await;

    // Both missed: late from the day after their day, the member alerted
    // for each; the occurrences to come are not.
    let (old_day, recent_day) = (day_of(&db, a, s.old).await, day_of(&db, a, s.recent).await);
    assert!(recent_day < today);
    assert_eq!(
        state(&db, a, s.old).await,
        (Some(old_day + Duration::days(1)), false, false)
    );
    assert_eq!(
        state(&db, a, s.recent).await,
        (Some(recent_day + Duration::days(1)), false, false)
    );
    let late = count(
        &db,
        a,
        "SELECT count(*) FROM issue WHERE series_id = $1 AND late_since IS NOT NULL",
        s.series,
    )
    .await;
    assert_eq!(late, 2);
    assert_eq!(notified(&db, a, s.member).await, 2);

    // Again: nothing new.
    round(&db, a).await;
    assert_eq!(notified(&db, a, s.member).await, 2);
    let events = count(
        &db,
        a,
        "SELECT count(*) FROM outbox_event WHERE kind = 'occurrence.late' AND payload ->> 'seriesId' = $1::text",
        s.series,
    )
    .await;
    assert_eq!(events, 2);

    // Done: no longer late.
    let mut tx = tx_of(&db, a).await;
    sqlx::query(
        "UPDATE issue i SET status_id = (
             SELECT ws.item_id FROM workflow_status ws
             JOIN project_config_version v ON v.id = ws.version_id AND v.state = 'published'
             WHERE ws.category = 'done' AND ws.workflow_id = (
                 SELECT w.workflow_id FROM workflow_status w
                 JOIN project_config_version wv ON wv.id = w.version_id AND wv.state = 'published'
                 WHERE w.item_id = i.status_id LIMIT 1)
             LIMIT 1)
         WHERE i.id = $1",
    )
    .bind(s.recent)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert!(state(&db, a, s.recent).await.2, "done");
    round(&db, a).await;
    assert_eq!(state(&db, a, s.recent).await, (None, false, true));

    // The other tenant has none of it.
    let other = count(
        &db,
        &db.tenant_b,
        "SELECT count(*) FROM issue WHERE late_since IS NOT NULL OR id = $1",
        s.old,
    )
    .await;
    assert_eq!(other, 0);
}

#[tokio::test]
async fn a_series_closing_its_missed_occurrences_closes_them_when_the_next_comes() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let s = setup(&db, a, "OPS").await;
    let mut tx = tx_of(&db, a).await;
    sqlx::query("UPDATE recurring_series SET missed = 'close' WHERE id = $1")
        .bind(s.series)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    round(&db, a).await;

    // The older one: its next occurrence's day came, closed as not done.
    assert_eq!(state(&db, a, s.old).await, (None, true, true));
    // The recent one: the next is tomorrow, it stays open and late.
    let (late, not_done, done) = state(&db, a, s.recent).await;
    assert!(late.is_some());
    assert_eq!((not_done, done), (false, false));
    // Its history says so, as the system's.
    let mut tx = tx_of(&db, a).await;
    let actions: Vec<(String, String)> = sqlx::query_as(
        "SELECT action, origin FROM audit_log WHERE entity_id = $1 AND action IN ('closed_not_done', 'updated') ORDER BY action",
    )
    .bind(s.old)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert!(
        actions.contains(&("closed_not_done".to_owned(), "system".to_owned())),
        "{actions:?}"
    );
    assert!(
        actions.iter().any(|(action, _)| action == "updated"),
        "{actions:?}"
    );

    // Again: nothing more.
    round(&db, a).await;
    let closed = count(
        &db,
        a,
        "SELECT count(*) FROM audit_log WHERE entity_id = $1 AND action = 'closed_not_done'",
        s.old,
    )
    .await;
    assert_eq!(closed, 1);
}
