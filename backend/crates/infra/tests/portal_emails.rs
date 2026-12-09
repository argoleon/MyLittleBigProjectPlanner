//! Integration tests on a real PostgreSQL: emails to requesters (L13-US06)
//! — templates written, read back, reset and kept per tenant under
//! row-level security; the event-to-email decision of the worker for a
//! request sent through a portal: published portals only, public comments
//! of the team only, a new tracking link in each email to a requester
//! without an account, in their language, nothing once they are erased.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use domain::hierarchy::NodeType;
use domain::portal_emails::{Bodies, Notice, Template, default_template};
use domain::portals::{PortalInput, Visibility};
use domain::rich_text::{Block, Doc, Inline};
use infra::accounts::TenantRole;
use infra::anonymous_requests as requesters;
use infra::db::begin_tenant_tx;
use infra::id::new_id;
use infra::issues::{self, Issue, NewIssue};
use infra::nodes::{self, NewNode, NodeFields};
use infra::portal_emails as repo;
use infra::portals;
use infra::sqlx;
use infra::uuid::Uuid;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

struct Setup {
    admin: Uuid,
    portal: Uuid,
    issue: Issue,
    /// The requester without an account who sent it.
    requester: Uuid,
}

/// A public portal on the project SUP of `tenant`, published if
/// `published`, and a ticket of SUP sent through it without an account by
/// `email`, who reads English.
async fn setup(db: &TestDb, tenant: &SeedTenant, email: &str, published: bool) -> Setup {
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
        .unwrap()
        .id;
    if published {
        portals::set_published(&mut tx, portal, None, true)
            .await
            .unwrap()
            .unwrap();
    }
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
            summary: "Mailbox <locked>",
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
    let requester = requesters::requester_of(&mut tx, email).await.unwrap();
    requesters::set_requester(&mut tx, issue.id, requester.id)
        .await
        .unwrap();
    repo::set_requester_locale(&mut tx, requester.id, "en")
        .await
        .unwrap();
    repo::set_portal(&mut tx, issue.id, portal).await.unwrap();
    tx.commit().await.unwrap();
    Setup {
        admin,
        portal,
        issue,
        requester: requester.id,
    }
}

/// Runs the worker's decision for an event `kind` of the ticket, by
/// `actor`, with links when `linked`: the number of emails queued.
async fn notify(
    db: &TestDb,
    tenant: &SeedTenant,
    s: &Setup,
    kind: &str,
    payload: Value,
    actor: Option<Uuid>,
    linked: bool,
) -> usize {
    let link = |slug: &str, path: &str| linked.then(|| format!("https://{slug}.example.test/{path}"));
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let queued = repo::notify(&mut tx, kind, s.issue.id, &payload, actor, &link)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    queued
}

/// The emails queued to `to`, oldest first: their `message`.
async fn emails(db: &TestDb, to: &str) -> Vec<Value> {
    let payloads: Vec<Value> = sqlx::query_scalar(
        "SELECT payload FROM job WHERE kind = 'email.send' AND payload ->> 'to' = $1 ORDER BY created_at, id",
    )
    .bind(to)
    .fetch_all(&db.owner_pool)
    .await
    .unwrap();
    payloads.into_iter().map(|p| p["message"].clone()).collect()
}

async fn links(db: &TestDb, issue: Uuid) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM tracking_link WHERE issue_id = $1")
        .bind(issue)
        .fetch_one(&db.owner_pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn templates_are_written_read_back_reset_and_kept_per_tenant() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let s = setup(&db, a, "m.roche@client.example", true).await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    assert!(repo::list(&mut tx, s.portal).await.unwrap().is_empty());
    assert_eq!(
        repo::template_of(&mut tx, s.portal, Notice::Commented)
            .await
            .unwrap(),
        default_template(Notice::Commented),
        "the default until the portal writes its own"
    );
    let doc = Doc(vec![Block::Paragraph(vec![Inline::Text {
        text: "{{comment}}".to_owned(),
        marks: Vec::new(),
    }])]);
    let rich = Template {
        subject: BTreeMap::from([
            ("fr".to_owned(), "Réponse".to_owned()),
            ("en".to_owned(), "Reply".to_owned()),
        ]),
        body: Bodies::Rich(BTreeMap::from([
            ("fr".to_owned(), doc.clone()),
            ("en".to_owned(), doc),
        ])),
    };
    let saved = repo::save(&mut tx, s.portal, Notice::Commented, &rich, s.admin)
        .await
        .unwrap();
    assert_eq!(saved.template, rich);
    assert_eq!(saved.version, 1);
    // Written again: replaced, not added.
    let saved = repo::save(&mut tx, s.portal, Notice::Commented, &rich, s.admin)
        .await
        .unwrap();
    assert_eq!(saved.version, 2);
    let listed = repo::list(&mut tx, s.portal).await.unwrap();
    assert_eq!(
        listed.keys().copied().collect::<Vec<_>>(),
        vec![Notice::Commented]
    );
    assert_eq!(
        repo::template_of(&mut tx, s.portal, Notice::Commented)
            .await
            .unwrap(),
        rich
    );
    tx.commit().await.unwrap();

    // Another tenant sees none of it, and cannot reset it.
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_b.id).await.unwrap();
    assert!(repo::list(&mut tx, s.portal).await.unwrap().is_empty());
    assert!(!repo::reset(&mut tx, s.portal, Notice::Commented).await.unwrap());
    tx.commit().await.unwrap();

    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    assert!(repo::reset(&mut tx, s.portal, Notice::Commented).await.unwrap());
    assert!(!repo::reset(&mut tx, s.portal, Notice::Commented).await.unwrap());
    assert!(repo::list(&mut tx, s.portal).await.unwrap().is_empty());
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn a_requester_without_an_account_gets_a_new_link_in_each_email_of_their_language() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let to = "p.durand@client.example";
    let s = setup(&db, a, to, true).await;

    // Received: the default template in English, with a tracking link.
    assert_eq!(
        notify(&db, a, &s, "issue.created", json!({}), None, true).await,
        1
    );
    let sent = emails(&db, to).await;
    assert_eq!(sent[0]["type"], "portal_notice");
    assert_eq!(sent[0]["subject"], "Request SUP-1 received · Support");
    let text = sent[0]["text"].as_str().unwrap();
    assert!(text.contains("“Mailbox <locked>”"), "{text}");
    assert!(
        text.contains(&format!(
            "https://{}.example.test/portal/support/track?token=",
            a.slug
        )),
        "{text}"
    );
    assert!(text.contains("works without an account"), "{text}");
    assert!(
        sent[0]["html"]
            .as_str()
            .unwrap()
            .contains("Mailbox &lt;locked&gt;")
    );
    assert_eq!(links(&db, s.issue.id).await, 1);

    // An internal note, the requester's own comment, a change of status
    // whose public label stays: nothing.
    let internal = json!({"visibility": "internal", "text": "Proxy"});
    assert_eq!(
        notify(&db, a, &s, "comment.created", internal, Some(s.admin), true).await,
        0
    );
    let own = json!({"visibility": "public", "text": "Any news?", "anonymousRequesterId": s.requester});
    assert_eq!(notify(&db, a, &s, "comment.created", own, None, true).await, 0);
    // No configuration: both statuses read as their category's label.
    let same = json!({"fromStatusId": Uuid::from_u128(2), "toStatusId": Uuid::from_u128(3)});
    assert_eq!(
        notify(&db, a, &s, "issue.transitioned", same, Some(s.admin), true).await,
        0
    );
    assert_eq!(
        notify(&db, a, &s, "issue.updated", json!({}), Some(s.admin), true).await,
        0
    );

    // A public answer of the team: another email, another link.
    let public = json!({"visibility": "public", "text": "We are on it."});
    assert_eq!(
        notify(&db, a, &s, "comment.created", public.clone(), Some(s.admin), true).await,
        1
    );
    let sent = emails(&db, to).await;
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1]["subject"], "New reply on SUP-1 · Support");
    assert!(sent[1]["text"].as_str().unwrap().contains("We are on it."));
    assert_eq!(links(&db, s.issue.id).await, 2);

    // Without the public address, no email and no link.
    assert_eq!(
        notify(
            &db,
            a,
            &s,
            "comment.created",
            public.clone(),
            Some(s.admin),
            false
        )
        .await,
        0
    );
    assert_eq!(links(&db, s.issue.id).await, 2);

    // Erased: nothing more.
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    assert!(requesters::erase(&mut tx, to).await.unwrap());
    tx.commit().await.unwrap();
    assert_eq!(
        notify(&db, a, &s, "comment.created", public, Some(s.admin), true).await,
        0
    );
    assert_eq!(emails(&db, to).await.len(), 2);
}

#[tokio::test]
async fn only_requests_sent_through_a_published_portal_email_their_requester() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let to = "j.martin@client.example";
    let s = setup(&db, a, to, false).await;
    // A draft portal: nothing.
    assert_eq!(
        notify(&db, a, &s, "issue.created", json!({}), None, true).await,
        0
    );
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    portals::set_published(&mut tx, s.portal, None, true)
        .await
        .unwrap()
        .unwrap();
    // The requester's language unknown: the tenant's.
    sqlx::query("UPDATE anonymous_requester SET locale = NULL")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        notify(&db, a, &s, "issue.created", json!({}), None, true).await,
        1
    );
    let sent = emails(&db, to).await;
    let default_locale: String = sqlx::query_scalar("SELECT default_locale FROM tenant WHERE id = $1")
        .bind(a.id)
        .fetch_one(&db.owner_pool)
        .await
        .unwrap();
    let expected = if default_locale == "en" {
        "Request SUP-1 received · Support"
    } else {
        "Demande SUP-1 reçue · Support"
    };
    assert_eq!(sent[0]["subject"], expected);

    // Its portal gone, the ticket no longer emails.
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    sqlx::query("UPDATE issue SET portal_id = NULL WHERE id = $1")
        .bind(s.issue.id)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let public = json!({"visibility": "public", "text": "Done."});
    assert_eq!(
        notify(&db, a, &s, "comment.created", public, Some(s.admin), true).await,
        0
    );
    assert_eq!(emails(&db, to).await.len(), 1);
}
