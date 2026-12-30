//! Integration tests on a real PostgreSQL: time entries (L10-US01). Logged
//! with the member's resource and origin; listed per ticket newest first
//! and per member over a period, page by page; totalled; a member's day
//! summed across tickets; today in the member's time zone; the table's
//! checks; kept in their tenant (row-level security); comments purged on
//! erasure.

#![allow(clippy::unwrap_used)]

use domain::audit::Origin;
use domain::hierarchy::NodeType;
use domain::resources::Kind;
use infra::accounts::TenantRole;
use infra::db::begin_tenant_tx;
use infra::erasure::{self, ErasedMember};
use infra::id::new_id;
use infra::issues::{self, Issue, NewIssue};
use infra::nodes::{self, NewNode, NodeFields};
use infra::resources::{self, ResourceInput};
use infra::sqlx::{self, PgConnection};
use infra::time_entries::{self as repo, Totals, Written};
use infra::uuid::Uuid;
use serde_json::json;
use testkit::{SeedTenant, TestDb};
use time::Date;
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

fn written(work_date: Date, minutes: i32, comment: Option<&str>, billable: bool) -> Written<'_> {
    Written {
        work_date,
        minutes,
        comment,
        billable,
    }
}

async fn log(conn: &mut PgConnection, issue: &Issue, account: Uuid, entry: &Written<'_>) -> repo::TimeEntry {
    repo::insert(conn, new_id(), issue.id, account, None, Origin::Interface, entry)
        .await
        .unwrap()
}

#[tokio::test]
async fn entries_are_logged_listed_totalled_changed_and_deleted() {
    let db = TestDb::new().await;
    let (issues, _) = tickets(&db, &db.tenant_a, "PLAT", &["OIDC", "Directory"]).await;
    let camille = db.add_member(&db.tenant_a, TenantRole::Member).await.account_id;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let resource = resources::insert(
        &mut tx,
        new_id(),
        &ResourceInput {
            kind: Kind::Person,
            display_name: None,
            job_title: None,
            account_id: Some(camille),
            active: true,
            calendar_id: None,
        },
    )
    .await
    .unwrap()
    .unwrap();

    let first = repo::insert(
        &mut tx,
        new_id(),
        issues[0].id,
        camille,
        Some(resource.id),
        Origin::Mcp,
        &written(date!(2026 - 11 - 06), 180, Some("OIDC client"), true),
    )
    .await
    .unwrap();
    assert_eq!(
        (
            first.issue_key.as_str(),
            first.issue_summary.as_str(),
            first.project_id,
            first.account_id,
            first.resource_id,
            first.minutes,
            first.comment.as_deref(),
            first.billable,
            first.origin,
            first.version
        ),
        (
            issues[0].key.as_str(),
            "OIDC",
            issues[0].project_id,
            Some(camille),
            Some(resource.id),
            180,
            Some("OIDC client"),
            true,
            Origin::Mcp,
            1
        )
    );
    assert!(first.author_name.is_some());
    let second = log(
        &mut tx,
        &issues[0],
        camille,
        &written(date!(2026 - 11 - 09), 90, None, false),
    )
    .await;
    let third = log(
        &mut tx,
        &issues[0],
        camille,
        &written(date!(2026 - 11 - 09), 30, None, true),
    )
    .await;
    let elsewhere = log(
        &mut tx,
        &issues[1],
        camille,
        &written(date!(2026 - 11 - 09), 60, None, false),
    )
    .await;

    // Per ticket: newest work date first, page by page.
    let page = repo::of_issue(&mut tx, issues[0].id, 2, None).await.unwrap();
    assert_eq!(
        page.items.iter().map(|e| e.id).collect::<Vec<_>>(),
        [third.id, second.id]
    );
    let rest = repo::of_issue(&mut tx, issues[0].id, 2, page.next).await.unwrap();
    assert_eq!(rest.items.iter().map(|e| e.id).collect::<Vec<_>>(), [first.id]);
    assert_eq!(rest.next, None);
    assert_eq!(
        repo::totals_of_issue(&mut tx, issues[0].id).await.unwrap(),
        Totals {
            minutes: 300,
            billable_minutes: 210
        }
    );
    assert_eq!(
        repo::totals_of_issue(&mut tx, new_id()).await.unwrap(),
        Totals::default()
    );

    // A member's day sums every ticket, the entry changed left out.
    let day = date!(2026 - 11 - 09);
    assert_eq!(
        repo::logged_on(&mut tx, camille, day, None, None).await.unwrap(),
        180
    );
    assert_eq!(
        repo::logged_on(&mut tx, camille, day, Some(second.id), None)
            .await
            .unwrap(),
        90
    );
    assert_eq!(
        repo::logged_on(&mut tx, camille, date!(2026 - 11 - 10), None, None)
            .await
            .unwrap(),
        0
    );
    repo::lock_day(&mut tx, camille, day).await.unwrap();

    // Per member over a period: oldest first, only the projects given.
    let all = repo::of_account(
        &mut tx,
        camille,
        date!(2026 - 11 - 02),
        date!(2026 - 11 - 08),
        None,
        50,
        None,
    )
    .await
    .unwrap();
    assert_eq!(all.items.iter().map(|e| e.id).collect::<Vec<_>>(), [first.id]);
    let week = repo::of_account(
        &mut tx,
        camille,
        date!(2026 - 11 - 06),
        date!(2026 - 11 - 09),
        None,
        3,
        None,
    )
    .await
    .unwrap();
    let mut expected = vec![second.id, third.id, elsewhere.id];
    expected.sort();
    assert_eq!(week.items[0].id, first.id);
    let mut rest: Vec<Uuid> = week.items[1..].iter().map(|e| e.id).collect();
    let next = repo::of_account(
        &mut tx,
        camille,
        date!(2026 - 11 - 06),
        date!(2026 - 11 - 09),
        None,
        3,
        week.next,
    )
    .await
    .unwrap();
    rest.extend(next.items.iter().map(|e| e.id));
    assert_eq!(rest, expected, "same day: by id");
    let hidden = repo::of_account(
        &mut tx,
        camille,
        date!(2026 - 11 - 06),
        date!(2026 - 11 - 09),
        Some(&[new_id()]),
        50,
        None,
    )
    .await
    .unwrap();
    assert!(hidden.items.is_empty());

    // Changed: its version bumps; deleted: gone.
    assert_eq!(repo::lock(&mut tx, second.id).await.unwrap(), Some(1));
    let changed = repo::update(
        &mut tx,
        second.id,
        &written(date!(2026 - 11 - 10), 120, Some("Mapping"), true),
    )
    .await
    .unwrap();
    assert_eq!(
        (
            changed.work_date,
            changed.minutes,
            changed.comment.as_deref(),
            changed.billable,
            changed.version
        ),
        (date!(2026 - 11 - 10), 120, Some("Mapping"), true, 2)
    );
    repo::delete(&mut tx, third.id).await.unwrap();
    assert_eq!(repo::find(&mut tx, third.id).await.unwrap(), None);
    assert_eq!(repo::lock(&mut tx, third.id).await.unwrap(), None);
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn today_is_the_members_in_their_time_zone_else_the_tenants() {
    let db = TestDb::new().await;
    let member = db.add_member(&db.tenant_a, TenantRole::Member).await.account_id;
    let far = db.add_member(&db.tenant_a, TenantRole::Member).await.account_id;
    sqlx::query("UPDATE account SET time_zone = 'Pacific/Kiritimati' WHERE id = $1")
        .bind(far)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    sqlx::query("UPDATE tenant SET time_zone = 'Pacific/Pago_Pago' WHERE id = $1")
        .bind(db.tenant_a.id)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let (tenant_day, far_day): (Date, Date) = sqlx::query_as(
        "SELECT (now() AT TIME ZONE 'Pacific/Pago_Pago')::date, (now() AT TIME ZONE 'Pacific/Kiritimati')::date",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    // UTC−11 and UTC+14, 25 hours apart: one day apart, two from 10:00 to
    // 11:00 UTC; never the same day.
    let apart = far_day - tenant_day;
    assert!(
        apart == time::Duration::days(1) || apart == time::Duration::days(2),
        "{apart}"
    );
    assert_eq!(repo::today_of(&mut tx, member).await.unwrap(), tenant_day);
    assert_eq!(repo::today_of(&mut tx, far).await.unwrap(), far_day);
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn the_table_refuses_what_the_rules_refuse() {
    let db = TestDb::new().await;
    let (issues, admin) = tickets(&db, &db.tenant_a, "PLAT", &["OIDC"]).await;
    for (minutes, comment) in [(0, None), (-5, None), (1441, None), (30, Some(""))] {
        let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
        let refused = repo::insert(
            &mut tx,
            new_id(),
            issues[0].id,
            admin,
            None,
            Origin::Interface,
            &written(date!(2026 - 11 - 06), minutes, comment, false),
        )
        .await;
        assert!(refused.is_err(), "{minutes} {comment:?}");
    }
}

#[tokio::test]
async fn entries_stay_in_their_tenant() {
    let db = TestDb::new().await;
    let (a_issues, a_admin) = tickets(&db, &db.tenant_a, "PLAT", &["OIDC"]).await;
    let (b_issues, b_admin) = tickets(&db, &db.tenant_b, "CRM", &["Forms"]).await;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let a_entry = log(
        &mut tx,
        &a_issues[0],
        a_admin,
        &written(date!(2026 - 11 - 06), 60, None, false),
    )
    .await;
    tx.commit().await.unwrap();
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_b.id).await.unwrap();
    let b_entry = log(
        &mut tx,
        &b_issues[0],
        b_admin,
        &written(date!(2026 - 11 - 06), 60, None, false),
    )
    .await;
    // Tenant B sees nothing of tenant A's.
    assert_eq!(repo::find(&mut tx, a_entry.id).await.unwrap(), None);
    assert!(
        repo::of_issue(&mut tx, a_issues[0].id, 50, None)
            .await
            .unwrap()
            .items
            .is_empty()
    );
    assert_eq!(
        repo::totals_of_issue(&mut tx, a_issues[0].id).await.unwrap(),
        Totals::default()
    );
    assert_eq!(
        repo::logged_on(&mut tx, a_admin, date!(2026 - 11 - 06), None, None)
            .await
            .unwrap(),
        0
    );
    let changed = sqlx::query("UPDATE time_entry SET minutes = 1 WHERE id = $1")
        .bind(a_entry.id)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(changed.rows_affected(), 0);
    // Nor can it log on tenant A's ticket.
    let foreign = repo::insert(
        &mut tx,
        new_id(),
        a_issues[0].id,
        b_admin,
        None,
        Origin::Interface,
        &written(date!(2026 - 11 - 06), 60, None, false),
    )
    .await;
    assert!(foreign.is_err());
    drop(tx);
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    assert_eq!(repo::find(&mut tx, b_entry.id).await.unwrap(), None);
    assert_eq!(
        repo::find(&mut tx, a_entry.id).await.unwrap().unwrap().minutes,
        60
    );
}

#[tokio::test]
async fn erasure_keeps_entries_and_purges_their_comments_on_request() {
    let db = TestDb::new().await;
    let (issues, _) = tickets(&db, &db.tenant_a, "PLAT", &["OIDC"]).await;
    let lucas = db.add_member(&db.tenant_a, TenantRole::Member).await.account_id;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let entry = log(
        &mut tx,
        &issues[0],
        lucas,
        &written(date!(2026 - 11 - 06), 60, Some("Call with the customer"), true),
    )
    .await;
    let steps: Vec<_> = erasure::steps()
        .into_iter()
        .filter(|step| step.name() == "time_entries")
        .collect();
    let kept = ErasedMember {
        account_id: lucas,
        pseudonym_number: 3,
        purge_comments: false,
    };
    assert_eq!(
        erasure::anonymize(&mut tx, &kept, &steps).await.unwrap(),
        [("time_entries", 0)]
    );
    let purged = ErasedMember {
        purge_comments: true,
        ..kept
    };
    for expected in [1, 0] {
        assert_eq!(
            erasure::anonymize(&mut tx, &purged, &steps).await.unwrap(),
            [("time_entries", expected)]
        );
    }
    let now = repo::find(&mut tx, entry.id).await.unwrap().unwrap();
    assert_eq!((now.comment, now.minutes, now.billable), (None, 60, true));
    tx.commit().await.unwrap();
}
