//! Integration tests on a real PostgreSQL: dashboards and their gadgets
//! (L14-US01) — row-level security, the owner's sight, gadgets in order
//! through layouts and removals, versions, the cascade to gadgets, and the
//! cleanup when a member leaves; shares (L14-US04) through a team's active
//! resources, the strongest role, and shared dashboards kept after their
//! owner leaves.

#![allow(clippy::unwrap_used)]

use infra::accounts::TenantRole;
use infra::dashboards::{self, GadgetInput, Placement, WriteConflict};
use infra::db::begin_tenant_tx;
use infra::id::new_id;
use infra::sqlx::{self, PgConnection};
use infra::uuid::Uuid;
use serde_json::json;
use testkit::TestDb;

fn my_tickets(settings: &serde_json::Value) -> GadgetInput<'_> {
    GadgetInput {
        kind: "my_tickets",
        title: None,
        width: 2,
        height: 2,
        settings,
    }
}

/// The gadgets of `dashboard` as `(id, width, height)`, in order.
async fn layout(conn: &mut PgConnection, owner: Uuid, dashboard: Uuid) -> Vec<(Uuid, i16, i16)> {
    dashboards::find(conn, owner, dashboard)
        .await
        .unwrap()
        .unwrap()
        .gadgets
        .into_iter()
        .map(|g| (g.id, g.width, g.height))
        .collect()
}

async fn version(conn: &mut PgConnection, owner: Uuid, dashboard: Uuid) -> i64 {
    dashboards::find(conn, owner, dashboard)
        .await
        .unwrap()
        .unwrap()
        .summary
        .version
}

#[tokio::test]
async fn gadgets_keep_their_order_through_layouts_and_removals() {
    let db = TestDb::new().await;
    let owner = db.add_member(&db.tenant_a, TenantRole::Member).await.account_id;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let board = new_id();
    dashboards::insert(&mut tx, board, owner, "  Platform ")
        .await
        .unwrap();
    let settings = json!({});
    let gadgets: Vec<Uuid> = (0..3).map(|_| new_id()).collect();
    for (i, gadget) in gadgets.iter().enumerate() {
        dashboards::add_gadget(
            &mut tx,
            board,
            Some(&[1 + i64::try_from(i).unwrap()]),
            *gadget,
            &my_tickets(&settings),
        )
        .await
        .unwrap()
        .unwrap();
    }
    let found = dashboards::find(&mut tx, owner, board).await.unwrap().unwrap();
    assert_eq!(found.summary.name, "Platform", "trimmed");
    assert_eq!(found.summary.version, 4, "one bump per gadget");
    assert_eq!(found.gadgets.iter().map(|g| g.id).collect::<Vec<_>>(), gadgets);

    // Last first, resized: positions swap within one transaction.
    let new_layout = [
        Placement {
            gadget: gadgets[2],
            width: 4,
            height: 1,
        },
        Placement {
            gadget: gadgets[0],
            width: 1,
            height: 3,
        },
        Placement {
            gadget: gadgets[1],
            width: 2,
            height: 2,
        },
    ];
    dashboards::update(&mut tx, board, Some(&[4]), "Ops", &new_layout)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        layout(&mut tx, owner, board).await,
        [(gadgets[2], 4, 1), (gadgets[0], 1, 3), (gadgets[1], 2, 2)]
    );
    // A stale version changes nothing.
    assert_eq!(
        dashboards::update(&mut tx, board, Some(&[4]), "Stale", &new_layout)
            .await
            .unwrap(),
        Err(WriteConflict::VersionMismatch)
    );

    // Removing the first moves the others up; a new one goes last.
    dashboards::remove_gadget(&mut tx, board, Some(&[5]), gadgets[2])
        .await
        .unwrap()
        .unwrap();
    let added = new_id();
    dashboards::add_gadget(&mut tx, board, None, added, &my_tickets(&settings))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        layout(&mut tx, owner, board).await,
        [(gadgets[0], 1, 3), (gadgets[1], 2, 2), (added, 2, 2)]
    );
    let positions: Vec<i32> = sqlx::query_scalar("SELECT position FROM gadget ORDER BY position")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    assert_eq!(positions, [0, 1, 2], "no gaps");
    assert_eq!(version(&mut tx, owner, board).await, 7);

    // A gadget of another dashboard is not found, and changes nothing.
    let other = new_id();
    dashboards::insert(&mut tx, other, owner, "Other").await.unwrap();
    assert_eq!(
        dashboards::remove_gadget(&mut tx, other, None, added)
            .await
            .unwrap(),
        Err(WriteConflict::NotFound)
    );
    let titled = GadgetInput {
        title: Some(" Mine "),
        width: 3,
        ..my_tickets(&settings)
    };
    assert_eq!(
        dashboards::update_gadget(&mut tx, other, None, added, &titled)
            .await
            .unwrap(),
        Err(WriteConflict::NotFound)
    );
    dashboards::update_gadget(&mut tx, board, None, added, &titled)
        .await
        .unwrap()
        .unwrap();
    let gadget = dashboards::find(&mut tx, owner, board)
        .await
        .unwrap()
        .unwrap()
        .gadgets
        .pop()
        .unwrap();
    assert_eq!((gadget.title.as_deref(), gadget.width), (Some("Mine"), 3));
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn deleting_a_dashboard_takes_its_gadgets_and_the_last_viewed_record() {
    let db = TestDb::new().await;
    let owner = db.add_member(&db.tenant_a, TenantRole::Member).await.account_id;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let board = new_id();
    dashboards::insert(&mut tx, board, owner, "Platform")
        .await
        .unwrap();
    let settings = json!({});
    dashboards::add_gadget(&mut tx, board, None, new_id(), &my_tickets(&settings))
        .await
        .unwrap()
        .unwrap();
    dashboards::set_last_viewed(&mut tx, owner, board).await.unwrap();
    assert_eq!(
        dashboards::last_viewed(&mut tx, owner).await.unwrap(),
        Some(board)
    );

    assert_eq!(
        dashboards::delete(&mut tx, board, Some(&[1])).await.unwrap(),
        Err(WriteConflict::VersionMismatch)
    );
    dashboards::delete(&mut tx, board, Some(&[2]))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        dashboards::delete(&mut tx, board, None).await.unwrap(),
        Err(WriteConflict::NotFound)
    );
    let gadgets: i64 = sqlx::query_scalar("SELECT count(*) FROM gadget")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(gadgets, 0, "cascaded");
    assert_eq!(dashboards::last_viewed(&mut tx, owner).await.unwrap(), None);
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn members_see_their_own_dashboards_and_tenants_stay_apart() {
    let db = TestDb::new().await;
    let lucas = db.add_member(&db.tenant_a, TenantRole::Member).await.account_id;
    let ines = db
        .add_member(&db.tenant_a, TenantRole::TenantAdmin)
        .await
        .account_id;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let (first, second, hers) = (new_id(), new_id(), new_id());
    dashboards::insert(&mut tx, second, lucas, "zeta").await.unwrap();
    dashboards::insert(&mut tx, first, lucas, "Alpha").await.unwrap();
    dashboards::insert(&mut tx, hers, ines, "Admin").await.unwrap();
    let names: Vec<String> = dashboards::list(&mut tx, lucas)
        .await
        .unwrap()
        .into_iter()
        .map(|d| d.name)
        .collect();
    assert_eq!(names, ["Alpha", "zeta"], "theirs, by name whatever the case");
    assert_eq!(dashboards::count_owned(&mut tx, lucas).await.unwrap(), 2);
    assert!(
        dashboards::find(&mut tx, ines, first).await.unwrap().is_none(),
        "even a tenant admin does not see another's dashboard"
    );
    tx.commit().await.unwrap();

    // Row-level security: another tenant sees none of it.
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_b.id).await.unwrap();
    let seen: i64 = sqlx::query_scalar("SELECT count(*) FROM dashboard")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(seen, 0);
    assert_eq!(
        dashboards::delete(&mut tx, first, None).await.unwrap(),
        Err(WriteConflict::NotFound)
    );
    let planted =
        sqlx::query("INSERT INTO dashboard (id, tenant_id, owner_id, name) VALUES ($1, $2, $3, 'Planted')")
            .bind(new_id())
            .bind(db.tenant_a.id)
            .bind(lucas)
            .execute(&mut *tx)
            .await;
    assert!(planted.is_err(), "no row for another tenant");
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn a_member_leaving_the_tenant_takes_their_dashboards() {
    let db = TestDb::new().await;
    let lucas = db.add_member(&db.tenant_a, TenantRole::Member).await.account_id;
    let ines = db.add_member(&db.tenant_a, TenantRole::Member).await.account_id;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let (his, hers) = (new_id(), new_id());
    dashboards::insert(&mut tx, his, lucas, "His").await.unwrap();
    dashboards::insert(&mut tx, hers, ines, "Hers").await.unwrap();
    dashboards::set_last_viewed(&mut tx, lucas, his).await.unwrap();
    infra::members::remove(&mut tx, lucas, None)
        .await
        .unwrap()
        .unwrap();
    let left: Vec<String> = sqlx::query_scalar("SELECT name FROM dashboard ORDER BY name")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    assert_eq!(left, ["Hers"]);
    let records: i64 = sqlx::query_scalar("SELECT count(*) FROM dashboard_last_viewed")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(records, 0);
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn a_team_shares_with_its_active_resources_members_and_the_strongest_role_wins() {
    let db = TestDb::new().await;
    let lucas = db.add_member(&db.tenant_a, TenantRole::Member).await.account_id;
    let nathan = db.add_member(&db.tenant_a, TenantRole::Member).await.account_id;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let (board, team, resource) = (new_id(), new_id(), new_id());
    dashboards::insert(&mut tx, board, lucas, "Cockpit")
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO team (id, tenant_id, name) VALUES ($1, app_current_tenant(), '{\"en\": \"Platform\"}')",
    )
    .bind(team)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO resource (id, tenant_id, kind, display_name, account_id) \
         VALUES ($1, app_current_tenant(), 'person', 'Nathan', $2)",
    )
    .bind(resource)
    .bind(nathan)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("INSERT INTO team_member (id, tenant_id, team_id, resource_id) VALUES ($1, app_current_tenant(), $2, $3)")
        .bind(new_id())
        .bind(team)
        .bind(resource)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert!(dashboards::find(&mut tx, nathan, board).await.unwrap().is_none());
    assert!(
        dashboards::add_share(&mut tx, board, None, new_id(), "team", Some(team), "viewer")
            .await
            .unwrap()
            .unwrap()
    );
    let seen = dashboards::find(&mut tx, nathan, board).await.unwrap().unwrap();
    assert_eq!(
        (seen.summary.role.as_deref(), seen.summary.shared),
        (Some("viewer"), true)
    );
    // Shared again with him directly, as editor: the strongest role.
    assert!(
        dashboards::add_share(&mut tx, board, None, new_id(), "member", Some(nathan), "editor")
            .await
            .unwrap()
            .unwrap()
    );
    assert!(
        !dashboards::add_share(&mut tx, board, None, new_id(), "team", Some(team), "editor")
            .await
            .unwrap()
            .unwrap(),
        "already shared with the team"
    );
    let seen = dashboards::find(&mut tx, nathan, board).await.unwrap().unwrap();
    assert_eq!(seen.summary.role.as_deref(), Some("editor"));
    let shares = dashboards::shares(&mut tx, board).await.unwrap();
    assert_eq!(
        shares
            .iter()
            .map(|s| (s.target.as_str(), s.role.as_str()))
            .collect::<Vec<_>>(),
        [("team", "viewer"), ("member", "editor")]
    );
    assert_eq!(shares[0].team_name.as_ref().unwrap()["en"], "Platform");
    let direct = shares[1].id;
    dashboards::remove_share(&mut tx, board, None, direct)
        .await
        .unwrap()
        .unwrap();
    // His resource deactivated: the team no longer gives it to him.
    sqlx::query("UPDATE resource SET active = false WHERE id = $1")
        .bind(resource)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert!(dashboards::find(&mut tx, nathan, board).await.unwrap().is_none());
    assert_eq!(
        dashboards::list(&mut tx, lucas).await.unwrap()[0].role,
        None,
        "his own"
    );
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn a_member_leaving_keeps_their_shared_dashboards_and_loses_the_shares_naming_them() {
    let db = TestDb::new().await;
    let lucas = db.add_member(&db.tenant_a, TenantRole::Member).await.account_id;
    let ines = db.add_member(&db.tenant_a, TenantRole::Member).await.account_id;
    let mut tx = begin_tenant_tx(&db.app_pool, db.tenant_a.id).await.unwrap();
    let (private, shared, hers) = (new_id(), new_id(), new_id());
    dashboards::insert(&mut tx, private, lucas, "Private")
        .await
        .unwrap();
    dashboards::insert(&mut tx, shared, lucas, "Shared")
        .await
        .unwrap();
    dashboards::insert(&mut tx, hers, ines, "Hers").await.unwrap();
    dashboards::add_share(&mut tx, shared, None, new_id(), "organization", None, "viewer")
        .await
        .unwrap()
        .unwrap();
    dashboards::add_share(&mut tx, hers, None, new_id(), "member", Some(lucas), "editor")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dashboards::delete_private_of(&mut tx, lucas).await.unwrap(), 1);
    let left: Vec<String> = sqlx::query_scalar("SELECT name FROM dashboard ORDER BY name")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    assert_eq!(left, ["Hers", "Shared"]);
    assert!(
        dashboards::shares(&mut tx, hers).await.unwrap().is_empty(),
        "the share naming him went"
    );
    tx.commit().await.unwrap();
}
