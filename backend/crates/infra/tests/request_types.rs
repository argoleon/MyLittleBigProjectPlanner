//! Integration tests on a real PostgreSQL: request types of portals and
//! public status labels (L13-US02) — order, the issue type checked by the
//! database against the portal project's configuration, the project of a
//! portal with request types locked, the limit per portal, and tenant
//! isolation.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use domain::hierarchy::NodeType;
use domain::portals::{PortalInput, Visibility};
use domain::request_types::{Builtin, FieldRef, Item, MAX_REQUEST_TYPES};
use infra::accounts::TenantRole;
use infra::db::begin_tenant_tx;
use infra::id::new_id;
use infra::nodes::{self, NewNode, NodeFields};
use infra::portals::{self, Portal};
use infra::request_types::{self as repo, RequestType, RequestTypeFields, WriteConflict};
use infra::sqlx::{self, PgConnection};
use infra::tickets::Content;
use infra::uuid::Uuid;
use testkit::{SeedTenant, TestDb};

type Labels = BTreeMap<String, String>;

fn labels(pairs: &[(&str, &str)]) -> Labels {
    pairs
        .iter()
        .map(|(l, t)| ((*l).to_owned(), (*t).to_owned()))
        .collect()
}

async fn project(conn: &mut PgConnection, admin: Uuid, key: &str) -> Uuid {
    nodes::insert(
        conn,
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
    .unwrap()
    .id
}

struct Setup {
    admin: Uuid,
    project: Uuid,
    portal: Portal,
    /// Item ids of the default types of the project's configuration, by key.
    types: BTreeMap<String, Uuid>,
}

impl Setup {
    fn type_id(&self, key: &str) -> Uuid {
        self.types[key]
    }
}

/// A tenant admin, a project and a portal on it, in `tenant`.
async fn setup(db: &TestDb, tenant: &SeedTenant) -> Setup {
    let admin = db.add_member(tenant, TenantRole::TenantAdmin).await.account_id;
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let project = project(&mut tx, admin, "SUP").await;
    let input = PortalInput {
        name: "IT support".to_owned(),
        slug: "it-support".to_owned(),
        visibility: Visibility::Internal,
        anonymous_enabled: false,
        self_signup_enabled: false,
    };
    let portal = portals::insert(&mut tx, new_id(), project, &input, admin)
        .await
        .unwrap()
        .unwrap();
    let types = Content::of(&mut tx, project)
        .await
        .unwrap()
        .types
        .into_iter()
        .map(|t| (t.key, t.item_id))
        .collect();
    tx.commit().await.unwrap();
    Setup {
        admin,
        project,
        portal,
        types,
    }
}

fn items() -> Vec<Item> {
    vec![
        Item {
            field: FieldRef::Builtin(Builtin::Summary),
            label: labels(&[("en", " Subject ")]),
            help: Labels::new(),
            required: true,
        },
        Item {
            field: FieldRef::Builtin(Builtin::Description),
            label: Labels::new(),
            help: labels(&[("fr", "Que s’est-il passé ?"), ("en", " ")]),
            required: false,
        },
    ]
}

async fn add(
    conn: &mut PgConnection,
    setup: &Setup,
    name: &str,
    issue_type: Uuid,
) -> Result<RequestType, WriteConflict> {
    let name = labels(&[("en", name)]);
    let description = labels(&[("en", "What it is for")]);
    let items = items();
    let fields = RequestTypeFields {
        issue_type_id: issue_type,
        name_translations: &name,
        description_translations: &description,
        icon: "report",
        items: &items,
    };
    repo::insert(conn, setup.portal.id, new_id(), &fields, setup.admin)
        .await
        .unwrap()
}

#[tokio::test]
async fn request_types_are_kept_in_their_order() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let s = setup(&db, a).await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let incident = add(&mut tx, &s, "Report an incident", s.type_id("bug"))
        .await
        .unwrap();
    let access = add(&mut tx, &s, "Ask for access", s.type_id("task"))
        .await
        .unwrap();
    assert_eq!((incident.position, access.position), (0, 1));
    assert_eq!(incident.portal_id, s.portal.id);
    assert_eq!(incident.issue_type_id, s.type_id("bug"));
    assert_eq!(incident.icon, "report");
    assert_eq!(incident.version, 1);
    // Stored trimmed, blank translations dropped.
    assert_eq!(incident.items[0].label, labels(&[("en", "Subject")]));
    assert_eq!(incident.items[1].help, labels(&[("fr", "Que s’est-il passé ?")]));
    assert_eq!(incident.items[0].field, FieldRef::Builtin(Builtin::Summary));
    assert!(incident.items[0].required);

    let listed = repo::list(&mut tx, s.portal.id).await.unwrap();
    assert_eq!(listed, vec![incident.clone(), access.clone()]);

    repo::reorder(&mut tx, s.portal.id, &[access.id, incident.id])
        .await
        .unwrap();
    let listed = repo::list(&mut tx, s.portal.id).await.unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|r| (r.id, r.position, r.version))
            .collect::<Vec<_>>(),
        vec![(access.id, 0, 2), (incident.id, 1, 2)]
    );

    // A change keeps its place; a stale version is refused.
    let name = labels(&[("fr", "Signaler un incident"), ("en", "Report an incident")]);
    let empty = Labels::new();
    let one_item = vec![items()[0].clone()];
    let fields = RequestTypeFields {
        issue_type_id: s.type_id("story"),
        name_translations: &name,
        description_translations: &empty,
        icon: "bug_report",
        items: &one_item,
    };
    let stale = repo::update(&mut tx, s.portal.id, incident.id, Some(&[1]), &fields)
        .await
        .unwrap();
    assert_eq!(stale, Err(WriteConflict::VersionMismatch));
    let changed = repo::update(&mut tx, s.portal.id, incident.id, Some(&[2]), &fields)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(changed.position, 1);
    assert_eq!(changed.version, 3);
    assert_eq!(changed.issue_type_id, s.type_id("story"));
    assert_eq!(changed.name_translations, name);
    assert_eq!(changed.items.len(), 1);

    assert_eq!(
        repo::delete(&mut tx, s.portal.id, access.id, Some(&[1]))
            .await
            .unwrap(),
        Err(WriteConflict::VersionMismatch)
    );
    repo::delete(&mut tx, s.portal.id, access.id, None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(repo::find(&mut tx, s.portal.id, access.id).await.unwrap(), None);
    assert_eq!(
        repo::delete(&mut tx, s.portal.id, access.id, None).await.unwrap(),
        Err(WriteConflict::NotFound)
    );
    // Another portal's id finds nothing.
    assert_eq!(repo::find(&mut tx, new_id(), incident.id).await.unwrap(), None);
}

#[tokio::test]
async fn the_database_refuses_issue_types_outside_the_portal_configuration() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let s = setup(&db, a).await;

    for refused in ["subtask", "milestone"] {
        let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
        let result = add(&mut tx, &s, "Refused", s.type_id(refused)).await;
        assert_eq!(result, Err(WriteConflict::IssueTypeNotAllowed), "{refused}");
    }

    // A type of another configuration of the tenant, which the project does
    // not use.
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let other = infra::configs::insert(&mut tx, new_id(), &labels(&[("en", "Software")]), Some(s.admin))
        .await
        .unwrap()
        .unwrap();
    let other_task = infra::tickets::Content::of_config(&mut tx, other.id)
        .await
        .unwrap()
        .types
        .into_iter()
        .find(|t| t.key == "task")
        .unwrap()
        .item_id;
    assert_ne!(other_task, s.type_id("task"));
    tx.commit().await.unwrap();

    for refused in [other_task, new_id()] {
        let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
        assert_eq!(
            add(&mut tx, &s, "Refused", refused).await,
            Err(WriteConflict::IssueTypeNotAllowed)
        );
    }

    // An update to such a type is refused too, and raw SQL as well.
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let kept = add(&mut tx, &s, "Kept", s.type_id("task")).await.unwrap();
    tx.commit().await.unwrap();
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let raw = sqlx::query("UPDATE request_type SET issue_type_id = $1 WHERE id = $2")
        .bind(s.type_id("subtask"))
        .bind(kept.id)
        .execute(&mut *tx)
        .await
        .unwrap_err();
    assert!(
        raw.to_string().contains("request_type.issue_type_not_allowed"),
        "{raw}"
    );
}

#[tokio::test]
async fn the_project_of_a_portal_with_request_types_stays() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let s = setup(&db, a).await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let other = project(&mut tx, s.admin, "OPS").await;
    let request_type = add(&mut tx, &s, "Report an incident", s.type_id("bug"))
        .await
        .unwrap();
    let portal = portals::find(&mut tx, s.portal.id).await.unwrap().unwrap();
    assert_eq!(portal.request_type_count, 1);
    let input = PortalInput {
        name: "IT support".to_owned(),
        slug: "it-support".to_owned(),
        visibility: Visibility::Internal,
        anonymous_enabled: false,
        self_signup_enabled: false,
    };
    assert_eq!(
        portals::update(&mut tx, s.portal.id, None, other, &input)
            .await
            .unwrap(),
        Err(portals::WriteConflict::ProjectLocked)
    );
    // The same project, other settings: fine.
    portals::update(&mut tx, s.portal.id, None, s.project, &input)
        .await
        .unwrap()
        .unwrap();
    repo::delete(&mut tx, s.portal.id, request_type.id, None)
        .await
        .unwrap()
        .unwrap();
    let moved = portals::update(&mut tx, s.portal.id, None, other, &input)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(moved.project.id, other);
    assert_eq!(moved.request_type_count, 0);
}

#[tokio::test]
async fn a_portal_has_a_limited_number_of_request_types() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let s = setup(&db, a).await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    for i in 0..MAX_REQUEST_TYPES {
        add(&mut tx, &s, &format!("Type {i}"), s.type_id("task"))
            .await
            .unwrap();
    }
    assert_eq!(
        add(&mut tx, &s, "One too many", s.type_id("task")).await,
        Err(WriteConflict::TooMany)
    );
    // Of a portal that does not exist: not found.
    let missing = Setup {
        portal: Portal {
            id: new_id(),
            ..s.portal.clone()
        },
        ..s
    };
    assert_eq!(
        add(&mut tx, &missing, "Nowhere", missing.type_id("task")).await,
        Err(WriteConflict::NotFound)
    );
}

#[tokio::test]
async fn status_labels_are_replaced_as_a_whole() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let s = setup(&db, a).await;
    let (todo, done) = (new_id(), new_id());
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    assert!(
        repo::set_status_labels(
            &mut tx,
            s.portal.id,
            &[
                (todo, labels(&[("fr", " Reçue "), ("en", "")])),
                (done, labels(&[("en", "Solved")]))
            ]
        )
        .await
        .unwrap()
    );
    let stored = repo::status_labels(&mut tx, s.portal.id).await.unwrap();
    assert_eq!(stored.len(), 2);
    assert_eq!(stored[&todo], labels(&[("fr", "Reçue")]));

    // Left out or blank: gone.
    repo::set_status_labels(&mut tx, s.portal.id, &[(todo, labels(&[("en", "  ")]))])
        .await
        .unwrap();
    assert!(
        repo::status_labels(&mut tx, s.portal.id)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(!repo::set_status_labels(&mut tx, new_id(), &[]).await.unwrap());
}

#[tokio::test]
async fn request_types_and_labels_stay_in_their_tenant() {
    let db = TestDb::new().await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let s = setup(&db, a).await;
    let status = new_id();
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let request_type = add(&mut tx, &s, "Report an incident", s.type_id("bug"))
        .await
        .unwrap();
    repo::set_status_labels(&mut tx, s.portal.id, &[(status, labels(&[("en", "Received")]))])
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let mut tx = begin_tenant_tx(&db.app_pool, b.id).await.unwrap();
    assert!(repo::list(&mut tx, s.portal.id).await.unwrap().is_empty());
    assert_eq!(
        repo::find(&mut tx, s.portal.id, request_type.id).await.unwrap(),
        None
    );
    assert!(
        repo::status_labels(&mut tx, s.portal.id)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        repo::delete(&mut tx, s.portal.id, request_type.id, None)
            .await
            .unwrap(),
        Err(WriteConflict::NotFound)
    );
    // Tenant B cannot add one to tenant A's portal, nor set its labels.
    assert_eq!(
        add(&mut tx, &s, "Intruder", s.type_id("bug")).await,
        Err(WriteConflict::NotFound)
    );
    assert!(!repo::set_status_labels(&mut tx, s.portal.id, &[]).await.unwrap());
    let raw = sqlx::query(
        "INSERT INTO request_type (id, tenant_id, portal_id, issue_type_id, name, icon, position) \
         VALUES ($1, $2, $3, $4, '{\"en\": \"x\"}', 'help', 0)",
    )
    .bind(new_id())
    .bind(a.id)
    .bind(s.portal.id)
    .bind(s.type_id("bug"))
    .execute(&mut *tx)
    .await;
    assert!(raw.is_err(), "row-level security refuses another tenant's rows");
    drop(tx);

    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    assert_eq!(repo::list(&mut tx, s.portal.id).await.unwrap().len(), 1);
    assert_eq!(repo::status_labels(&mut tx, s.portal.id).await.unwrap().len(), 1);
}
