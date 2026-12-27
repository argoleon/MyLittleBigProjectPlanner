//! The volume dataset generator (L17-US01-T01) on a real PostgreSQL with
//! row-level security: what it says it wrote is there, each tenant sees
//! only its own, and the same seed writes the same data.

// Test helpers sit outside `#[test]` functions; a panic there is a test failure.
#![allow(clippy::unwrap_used)]

use loadtest::manifest::Manifest;
use loadtest::seed::{Options, Scale, TenantPlan, generate};
use testkit::TestDb;
use uuid::Uuid;

fn plan(slug: &str, portfolios: u32, tickets: u32) -> TenantPlan {
    TenantPlan {
        slug: slug.to_owned(),
        prefix: 'T',
        members: 6,
        portfolios,
        programs_per_portfolio: 1,
        projects_per_program: 2,
        tickets_per_project: tickets,
        resources: 5,
        teams: 2,
        assignment_percent: 50,
        series: 1,
    }
}

fn scale() -> Scale {
    Scale {
        name: "test".to_owned(),
        tenants: vec![plan("gen-a", 2, 25), plan("gen-b", 1, 10)],
    }
}

fn options(seed: u64) -> Options {
    Options {
        seed,
        today: time::macros::date!(2027 - 01 - 11),
        parallel: 3,
    }
}

async fn generated(seed: u64) -> (TestDb, Manifest) {
    let db = TestDb::new().await;
    let manifest = generate(&db.owner_pool, &db.app_pool, &scale(), &options(seed))
        .await
        .unwrap();
    (db, manifest)
}

/// `sql` (one count) in the row-level security context of `tenant`.
async fn count(db: &TestDb, tenant: Uuid, sql: &str) -> i64 {
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, tenant).await.unwrap();
    let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    count
}

/// The tickets of `tenant`, as their keys, summaries and dates, in order.
async fn tickets(
    db: &TestDb,
    tenant: Uuid,
) -> Vec<(String, String, String, Option<time::Date>, Option<time::Date>)> {
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, tenant).await.unwrap();
    let rows = sqlx::query_as(
        "SELECT key, summary, priority, start_date, due_date FROM issue ORDER BY project_id, key_number",
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    tx.rollback().await.unwrap();
    rows
}

#[tokio::test]
async fn the_dataset_is_written_as_planned_each_tenant_seeing_only_its_own() {
    let (db, manifest) = generated(42).await;
    let [a, b] = manifest.tenants.as_slice() else {
        panic!("two tenants: {manifest:?}");
    };
    assert_eq!((a.slug.as_str(), b.slug.as_str()), ("gen-a", "gen-b"));
    assert_eq!((a.projects.len(), b.projects.len()), (4, 2));
    assert_eq!((a.tickets, b.tickets), (100, 20));
    assert_eq!(a.users.len(), 6);
    assert!(a.users.iter().all(|u| u.token.starts_with("mlbpp_pat_")));
    assert!(a.assignments > 0 && a.comments > 0 && a.time_entries > 0, "{a:?}");
    assert_eq!(a.series, 1);
    assert_eq!(a.projects[0].key, "T0001");
    assert!(a.projects.iter().all(|p| !p.board.is_nil()));
    let quota: Option<i32> = sqlx::query_scalar("SELECT api_rate_limit_per_minute FROM tenant WHERE id = $1")
        .bind(a.id)
        .fetch_one(&db.owner_pool)
        .await
        .unwrap();
    assert_eq!(
        quota,
        Some(loadtest::seed::API_QUOTA_PER_MINUTE),
        "a thousand members fit in the quota"
    );

    for tenant in [a, b] {
        let id = tenant.id;
        let other = if id == a.id { b.id } else { a.id };
        // Series add their occurrences to the generated tickets.
        let tickets = count(&db, id, "SELECT count(*) FROM issue").await;
        assert!(
            tickets >= i64::try_from(tenant.tickets).unwrap(),
            "{}",
            tenant.slug
        );
        let series_tickets = count(&db, id, "SELECT count(*) FROM issue WHERE series_id IS NOT NULL").await;
        assert_eq!(tickets - series_tickets, i64::try_from(tenant.tickets).unwrap());
        for (table, expected) in [
            ("comment", tenant.comments),
            ("time_entry", tenant.time_entries),
            ("resource", tenant.resources.len() as u64),
            ("team", tenant.teams.len() as u64),
            ("board", tenant.projects.len() as u64),
            ("recurring_series", tenant.series),
            ("api_token", tenant.users.len() as u64),
        ] {
            let found = count(&db, id, &format!("SELECT count(*) FROM {table}")).await;
            assert_eq!(found, i64::try_from(expected).unwrap(), "{} {table}", tenant.slug);
        }
        let projects = count(&db, id, "SELECT count(*) FROM node WHERE node_type = 'project'").await;
        assert_eq!(projects, i64::try_from(tenant.projects.len()).unwrap());
        // Row-level security: nothing of the other tenant, by any column.
        for table in [
            "issue",
            "comment",
            "time_entry",
            "assignment",
            "resource",
            "node",
            "api_token",
            "board",
        ] {
            let sql = format!("SELECT count(*) FROM {table} WHERE tenant_id = '{other}'");
            assert_eq!(
                count(&db, id, &sql).await,
                0,
                "{} sees {table} of the other",
                tenant.slug
            );
        }
        // The figures of the hierarchy were computed.
        let counted = count(
            &db,
            id,
            "SELECT count(*) FROM project_figure WHERE tickets_todo + tickets_in_progress + tickets_done > 0",
        )
        .await;
        assert_eq!(
            counted,
            i64::try_from(tenant.projects.len()).unwrap(),
            "{}",
            tenant.slug
        );
    }
    // Generated twice into the same tenant: refused, nothing more written.
    let error = generate(&db.owner_pool, &db.app_pool, &scale(), &options(42))
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("already holds a generated dataset"),
        "{error}"
    );
    // Another scale (its own prefix) lives beside it: keys, emails and team
    // names apart.
    let mut other = scale();
    for tenant in &mut other.tenants {
        tenant.prefix = 'U';
    }
    let beside = generate(&db.owner_pool, &db.app_pool, &other, &options(42))
        .await
        .unwrap();
    assert_eq!(beside.tenants[0].id, a.id);
    assert_eq!(beside.tenants[0].projects[0].key, "U0001");
    assert!(
        beside.tenants[0].users[0].email.starts_with("u0000@gen-a."),
        "{:?}",
        beside.tenants[0].users[0]
    );
}

#[tokio::test]
async fn the_same_seed_writes_the_same_data() {
    let (first, one) = generated(7).await;
    let (second, two) = generated(7).await;
    let (third, other) = generated(8).await;
    let shape = |m: &Manifest| {
        m.tenants
            .iter()
            .map(|t| {
                (
                    t.slug.clone(),
                    t.tickets,
                    t.comments,
                    t.time_entries,
                    t.assignments,
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(shape(&one), shape(&two));
    assert_eq!(
        tickets(&first, one.tenants[0].id).await,
        tickets(&second, two.tenants[0].id).await
    );
    assert_ne!(
        tickets(&first, one.tenants[0].id).await,
        tickets(&third, other.tenants[0].id).await
    );
}
