//! Integration tests on a real PostgreSQL: external accounts of the portal
//! (L13-US04) — invitations renewed, accepted and revoked, sign-up and
//! magic link tokens used once and only before their deadline, the rows
//! removed with the membership or the erased email, and tenant isolation.

#![allow(clippy::unwrap_used)]

use domain::hierarchy::NodeType;
use domain::members::InvitationStatus;
use domain::portals::{PortalInput, Visibility};
use infra::accounts::{AccountType, TenantRole};
use infra::db::begin_tenant_tx;
use infra::id::new_id;
use infra::nodes::{self, NewNode, NodeFields};
use infra::portal_accounts::{self as repo, InvitationConflict, NewPortalInvitation};
use infra::portals;
use infra::sqlx;
use infra::uuid::Uuid;
use testkit::{SeedTenant, TestDb};
use time::{Duration, OffsetDateTime};

/// A tenant admin and a portal of `tenant`.
async fn setup(db: &TestDb, tenant: &SeedTenant) -> (Uuid, Uuid) {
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
        visibility: Visibility::InvitationOnly,
        anonymous_enabled: false,
        self_signup_enabled: false,
    };
    let portal = portals::insert(&mut tx, new_id(), project, &input, admin)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
    (admin, portal.id)
}

fn later() -> OffsetDateTime {
    OffsetDateTime::now_utc() + Duration::days(7)
}

#[tokio::test]
async fn an_invitation_is_accepted_once_then_revoked_and_renewed() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let (admin, portal) = setup(&db, a).await;
    let invitee = db
        .add_member_with(a, TenantRole::Member, AccountType::External)
        .await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let new = NewPortalInvitation {
        portal_id: portal,
        email: &invitee.email,
        token_hash: b"first",
        expires_at: later(),
        invited_by: admin,
    };
    let invitation = repo::invite(&mut tx, &new).await.unwrap().unwrap();
    assert_eq!(
        invitation.status(OffsetDateTime::now_utc()),
        InvitationStatus::Pending
    );
    // One invitation per email and portal.
    let again = NewPortalInvitation {
        token_hash: b"second",
        ..new
    };
    assert_eq!(
        repo::invite(&mut tx, &again).await.unwrap(),
        Err(InvitationConflict::Pending)
    );

    let found = repo::find_by_token(&mut tx, b"first").await.unwrap().unwrap();
    assert_eq!(found.id, invitation.id);
    assert!(
        !repo::is_invited(&mut tx, portal, invitee.account_id)
            .await
            .unwrap()
    );
    assert!(
        repo::accept(&mut tx, invitation.id, invitee.account_id)
            .await
            .unwrap()
    );
    // Once.
    assert!(
        !repo::accept(&mut tx, invitation.id, invitee.account_id)
            .await
            .unwrap()
    );
    assert_eq!(repo::find_by_token(&mut tx, b"first").await.unwrap(), None);
    assert!(
        repo::is_invited(&mut tx, portal, invitee.account_id)
            .await
            .unwrap()
    );
    assert_eq!(
        repo::invite(&mut tx, &again).await.unwrap(),
        Err(InvitationConflict::Accepted)
    );
    // An accepted invitation is not sent again.
    assert_eq!(
        repo::renew(&mut tx, portal, invitation.id, None, b"x", later())
            .await
            .unwrap(),
        Err(InvitationConflict::Accepted)
    );
    let accepted = repo::find(&mut tx, portal, invitation.id).await.unwrap().unwrap();
    assert!(accepted.account_name.is_some());

    // Revoking takes the access back; inviting again renews the row.
    assert_eq!(
        repo::revoke(&mut tx, portal, invitation.id, Some(&[1]))
            .await
            .unwrap(),
        Err(InvitationConflict::VersionMismatch)
    );
    repo::revoke(&mut tx, portal, invitation.id, None)
        .await
        .unwrap()
        .unwrap();
    assert!(
        !repo::is_invited(&mut tx, portal, invitee.account_id)
            .await
            .unwrap()
    );
    assert_eq!(
        repo::revoke(&mut tx, portal, invitation.id, None).await.unwrap(),
        Err(InvitationConflict::Revoked)
    );
    let renewed = repo::invite(&mut tx, &again).await.unwrap().unwrap();
    assert_eq!(renewed.id, invitation.id);
    assert_eq!(
        renewed.status(OffsetDateTime::now_utc()),
        InvitationStatus::Pending
    );
    assert_eq!(renewed.account_name, None);
    assert!(repo::find_by_token(&mut tx, b"second").await.unwrap().is_some());
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn an_expired_invitation_is_renewed_and_its_link_stops_working() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let (admin, portal) = setup(&db, a).await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let past = OffsetDateTime::now_utc() - Duration::minutes(1);
    let new = NewPortalInvitation {
        portal_id: portal,
        email: "late@client.example",
        token_hash: b"late",
        expires_at: past,
        invited_by: admin,
    };
    let invitation = repo::invite(&mut tx, &new).await.unwrap().unwrap();
    assert_eq!(
        invitation.status(OffsetDateTime::now_utc()),
        InvitationStatus::Expired
    );
    assert_eq!(repo::find_by_token(&mut tx, b"late").await.unwrap(), None);
    let renewed = repo::renew(&mut tx, portal, invitation.id, None, b"fresh", later())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        renewed.status(OffsetDateTime::now_utc()),
        InvitationStatus::Pending
    );
    assert!(repo::find_by_token(&mut tx, b"fresh").await.unwrap().is_some());
    assert_eq!(repo::find_by_token(&mut tx, b"late").await.unwrap(), None);
    // Listed and searched.
    let page = repo::list(&mut tx, portal, Some("LATE@"), None, 10)
        .await
        .unwrap();
    assert_eq!(page.items.len(), 1);
    assert!(
        repo::list(&mut tx, portal, Some("nobody"), None, 10)
            .await
            .unwrap()
            .items
            .is_empty()
    );
}

#[tokio::test]
async fn sign_up_and_magic_links_work_once_and_in_time() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let (_, portal) = setup(&db, a).await;
    let member = db
        .add_member_with(a, TenantRole::Member, AccountType::External)
        .await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();

    repo::create_sign_up(&mut tx, portal, "new@client.example", b"s1", later())
        .await
        .unwrap();
    repo::create_sign_up(&mut tx, portal, "new@client.example", b"s2", later())
        .await
        .unwrap();
    let sign_up = repo::find_sign_up(&mut tx, b"s1").await.unwrap().unwrap();
    assert_eq!(sign_up.email, "new@client.example");
    assert!(repo::use_sign_up(&mut tx, sign_up.id).await.unwrap());
    assert!(!repo::use_sign_up(&mut tx, sign_up.id).await.unwrap(), "once");
    // The other link of the same email stops working too.
    assert_eq!(repo::find_sign_up(&mut tx, b"s2").await.unwrap(), None);
    repo::create_sign_up(
        &mut tx,
        portal,
        "late@client.example",
        b"s3",
        OffsetDateTime::now_utc() - Duration::seconds(1),
    )
    .await
    .unwrap();
    assert_eq!(repo::find_sign_up(&mut tx, b"s3").await.unwrap(), None);

    repo::create_magic_link(&mut tx, member.account_id, portal, b"m1", later())
        .await
        .unwrap();
    // Only on its portal.
    assert_eq!(
        repo::consume_magic_link(&mut tx, Uuid::now_v7(), b"m1")
            .await
            .unwrap(),
        None
    );
    let used = repo::consume_magic_link(&mut tx, portal, b"m1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(used.account_id, member.account_id);
    assert_eq!(
        repo::consume_magic_link(&mut tx, portal, b"m1").await.unwrap(),
        None
    );
    repo::create_magic_link(
        &mut tx,
        member.account_id,
        portal,
        b"m2",
        OffsetDateTime::now_utc() - Duration::seconds(1),
    )
    .await
    .unwrap();
    assert_eq!(
        repo::consume_magic_link(&mut tx, portal, b"m2").await.unwrap(),
        None
    );
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn rows_go_with_the_membership_and_stay_in_their_tenant() {
    let db = TestDb::new().await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let (admin, portal) = setup(&db, a).await;
    let member = db
        .add_member_with(a, TenantRole::Member, AccountType::External)
        .await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let invitation = repo::invite(
        &mut tx,
        &NewPortalInvitation {
            portal_id: portal,
            email: &member.email,
            token_hash: b"inv",
            expires_at: later(),
            invited_by: admin,
        },
    )
    .await
    .unwrap()
    .unwrap();
    repo::accept(&mut tx, invitation.id, member.account_id)
        .await
        .unwrap();
    repo::create_magic_link(&mut tx, member.account_id, portal, b"m", later())
        .await
        .unwrap();
    repo::create_sign_up(&mut tx, portal, "x@client.example", b"s", later())
        .await
        .unwrap();
    tx.commit().await.unwrap();

    // Another tenant sees none of them, nor can it use their tokens.
    let mut tx = begin_tenant_tx(&db.app_pool, b.id).await.unwrap();
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM portal_invitation), (SELECT count(*) FROM portal_sign_up), \
                (SELECT count(*) FROM magic_link)",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(counts, (0, 0, 0));
    assert_eq!(repo::find_by_token(&mut tx, b"inv").await.unwrap(), None);
    assert_eq!(repo::find_sign_up(&mut tx, b"s").await.unwrap(), None);
    assert_eq!(
        repo::consume_magic_link(&mut tx, portal, b"m").await.unwrap(),
        None
    );
    assert!(
        !repo::is_invited(&mut tx, portal, member.account_id)
            .await
            .unwrap()
    );
    drop(tx);

    // Removing the member removes their access and links.
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    sqlx::query("DELETE FROM membership WHERE account_id = $1")
        .bind(member.account_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(repo::find(&mut tx, portal, invitation.id).await.unwrap(), None);
    assert_eq!(
        repo::consume_magic_link(&mut tx, portal, b"m").await.unwrap(),
        None
    );
}

#[tokio::test]
async fn an_erased_account_leaves_no_portal_email_behind() {
    let db = TestDb::new().await;
    let a = &db.tenant_a;
    let (admin, portal) = setup(&db, a).await;
    let member = db
        .add_member_with(a, TenantRole::Member, AccountType::External)
        .await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    repo::invite(
        &mut tx,
        &NewPortalInvitation {
            portal_id: portal,
            email: &member.email,
            token_hash: b"inv",
            expires_at: later(),
            invited_by: admin,
        },
    )
    .await
    .unwrap()
    .unwrap();
    repo::create_sign_up(&mut tx, portal, &member.email, b"s", later())
        .await
        .unwrap();
    tx.commit().await.unwrap();

    sqlx::query("UPDATE account SET erased_at = now() WHERE id = $1")
        .bind(member.account_id)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    let counts: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM portal_invitation WHERE email = $1), \
                (SELECT count(*) FROM portal_sign_up WHERE email = $1)",
    )
    .bind(&member.email)
    .fetch_one(&db.owner_pool)
    .await
    .unwrap();
    assert_eq!(counts, (0, 0));
}
