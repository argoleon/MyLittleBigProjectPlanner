//! Integration tests on a real PostgreSQL: requests without an account
//! (L13-US05) — one requester per email and tenant, tracking links found by
//! their hash on their portal only, tickets and comments attached to the
//! account of the email, erasure by email or with the account, and tenant
//! isolation under row-level security.

#![allow(clippy::unwrap_used)]

use domain::hierarchy::NodeType;
use domain::portals::{PortalInput, Visibility};
use infra::accounts::{AccountType, TenantRole};
use infra::anonymous_requests as repo;
use infra::db::begin_tenant_tx;
use infra::id::new_id;
use infra::issues::{self, Issue, NewIssue};
use infra::nodes::{self, NewNode, NodeFields};
use infra::portals;
use infra::sqlx;
use infra::uuid::Uuid;
use serde_json::json;
use testkit::{SeedTenant, TestDb};

/// A public portal with anonymous access on the project SUP of `tenant`,
/// and a ticket of SUP without reporter.
async fn setup(db: &TestDb, tenant: &SeedTenant) -> (Uuid, Issue) {
    let admin = db.add_member(tenant, TenantRole::TenantAdmin).await.account_id;
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let project = nodes::insert(
        &mut tx,
        &NewNode {
            id: new_id(),
            node_type: NodeType::Project,
            key: "SUP",
            fields: NodeFields {
                key: None,
                name: "SUP",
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
    let input = PortalInput {
        name: "Support".to_owned(),
        slug: "support".to_owned(),
        visibility: Visibility::Public,
        anonymous_enabled: true,
        self_signup_enabled: false,
    };
    let portal = portals::insert(&mut tx, new_id(), project, &input, admin)
        .await
        .unwrap()
        .unwrap();
    let fields = json!({});
    let issue = issues::create(
        &mut tx,
        &NewIssue {
            id: new_id(),
            project_id: project,
            project_key: "SUP",
            type_id: Uuid::from_u128(1),
            status_id: Uuid::from_u128(2),
            parent_id: None,
            summary: "Mailbox",
            description: None,
            priority: "medium",
            reporter_id: None,
            assignee_id: None,
            start_date: None,
            due_date: None,
            fields: &fields,
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    (portal.id, issue)
}

#[tokio::test]
async fn one_requester_per_email_and_links_found_on_their_portal_and_tenant_only() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let (portal, issue) = setup(&db, a).await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let requester = repo::requester_of(&mut tx, "m.roche@client.example")
        .await
        .unwrap();
    assert_eq!(
        repo::requester_of(&mut tx, "m.roche@client.example")
            .await
            .unwrap()
            .id,
        requester.id,
        "one requester per email"
    );
    repo::set_requester(&mut tx, issue.id, requester.id)
        .await
        .unwrap();
    repo::create_link(&mut tx, issue.id, requester.id, portal, b"token-hash")
        .await
        .unwrap();
    let found = repo::of_issue(&mut tx, issue.id).await.unwrap().unwrap();
    assert_eq!(found.email.as_deref(), Some("m.roche@client.example"));
    let ticket = issues::find(&mut tx, issue.id).await.unwrap().unwrap();
    assert_eq!(ticket.anonymous_requester_id, Some(requester.id));
    assert_eq!(
        ticket.anonymous_requester_email.as_deref(),
        Some("m.roche@client.example")
    );
    let link = repo::find_link(&mut tx, portal, b"token-hash")
        .await
        .unwrap()
        .unwrap();
    assert_eq!((link.issue_id, link.requester_id), (issue.id, requester.id));
    assert!(
        repo::find_link(&mut tx, portal, b"other")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        repo::find_link(&mut tx, Uuid::now_v7(), b"token-hash")
            .await
            .unwrap()
            .is_none(),
        "on its own portal only"
    );
    repo::opened(&mut tx, &link).await.unwrap();
    tx.commit().await.unwrap();

    // Another tenant sees neither the requester nor the link.
    let mut other = begin_tenant_tx(&db.app_pool, db.tenant_b.id).await.unwrap();
    assert!(
        repo::find_link(&mut other, portal, b"token-hash")
            .await
            .unwrap()
            .is_none()
    );
    let seen: i64 = sqlx::query_scalar("SELECT count(*) FROM anonymous_requester")
        .fetch_one(&mut *other)
        .await
        .unwrap();
    assert_eq!(seen, 0);
    assert!(!repo::erase(&mut other, "m.roche@client.example").await.unwrap());
    let other_requester = repo::requester_of(&mut other, "m.roche@client.example")
        .await
        .unwrap();
    assert_ne!(other_requester.id, requester.id, "one requester per tenant");
    other.commit().await.unwrap();

    let verified: bool =
        sqlx::query_scalar("SELECT verified_at IS NOT NULL FROM anonymous_requester WHERE id = $1")
            .bind(requester.id)
            .fetch_one(&db.owner_pool)
            .await
            .unwrap();
    assert!(verified, "opening the link proves the email");

    // Erased: no email, no link; the ticket stays; the email starts afresh.
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    assert!(repo::erase(&mut tx, "m.roche@client.example").await.unwrap());
    assert!(
        repo::find_link(&mut tx, portal, b"token-hash")
            .await
            .unwrap()
            .is_none()
    );
    let erased = repo::of_issue(&mut tx, issue.id).await.unwrap().unwrap();
    assert_eq!((erased.id, erased.email), (requester.id, None));
    let again = repo::requester_of(&mut tx, "m.roche@client.example")
        .await
        .unwrap();
    assert_ne!(again.id, requester.id);
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn attaching_gives_the_tickets_and_comments_to_the_account_once() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let (_, issue) = setup(&db, a).await;
    let member = db
        .add_member_with(a, TenantRole::Member, AccountType::External)
        .await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let requester = repo::requester_of(&mut tx, &member.email).await.unwrap();
    repo::set_requester(&mut tx, issue.id, requester.id)
        .await
        .unwrap();
    let doc = infra::rich_text::parse(
        &json!({"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "Any news?"}]}]}),
    )
    .unwrap();
    let comment = infra::tickets::comments::write_by_requester(&mut tx, requester.id, &issue, &doc)
        .await
        .unwrap();
    assert_eq!(comment.author_id, None);
    assert_eq!(comment.anonymous_requester_id, Some(requester.id));
    assert_eq!(
        comment.anonymous_requester_email.as_deref(),
        Some(member.email.as_str())
    );

    let attached = repo::attach(&mut tx, &member.email, member.account_id)
        .await
        .unwrap();
    assert_eq!(attached, vec![issue.id]);
    let ticket = issues::find(&mut tx, issue.id).await.unwrap().unwrap();
    assert_eq!(ticket.reporter_id, Some(member.account_id));
    assert_eq!(ticket.anonymous_requester_id, Some(requester.id), "still known");
    let comment = infra::comments::find(&mut tx, comment.id).await.unwrap().unwrap();
    assert_eq!(comment.author_id, Some(member.account_id));
    let watching: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM issue_watcher WHERE issue_id = $1 AND account_id = $2)",
    )
    .bind(issue.id)
    .bind(member.account_id)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert!(watching);
    // Nothing left to attach; an unknown email has nothing.
    assert!(
        repo::attach(&mut tx, &member.email, member.account_id)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        repo::attach(&mut tx, "nobody@client.example", member.account_id)
            .await
            .unwrap()
            .is_empty()
    );
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn an_erased_account_erases_the_requester_of_its_email() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let (portal, issue) = setup(&db, a).await;
    let member = db
        .add_member_with(a, TenantRole::Member, AccountType::External)
        .await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let requester = repo::requester_of(&mut tx, &member.email).await.unwrap();
    repo::set_requester(&mut tx, issue.id, requester.id)
        .await
        .unwrap();
    repo::create_link(&mut tx, issue.id, requester.id, portal, b"hash")
        .await
        .unwrap();
    tx.commit().await.unwrap();

    sqlx::query("UPDATE account SET erased_at = now() WHERE id = $1")
        .bind(member.account_id)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    let counts: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM anonymous_requester WHERE email = $1), \
                (SELECT count(*) FROM tracking_link WHERE anonymous_requester_id = $2)",
    )
    .bind(&member.email)
    .bind(requester.id)
    .fetch_one(&db.owner_pool)
    .await
    .unwrap();
    assert_eq!(counts, (0, 0));
    let erased: bool =
        sqlx::query_scalar("SELECT erased_at IS NOT NULL FROM anonymous_requester WHERE id = $1")
            .bind(requester.id)
            .fetch_one(&db.owner_pool)
            .await
            .unwrap();
    assert!(erased);
}
