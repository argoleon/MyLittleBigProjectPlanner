//! Integration tests of dashboards (L14-US01) on real PostgreSQL and
//! Valkey: creating and listing them, the dashboard opened first, gadgets
//! added, laid out, changed and removed, versions and stale writes, limits,
//! invalid input, the owner's privacy and tenant isolation; the gadgets fed
//! by a query (L14-US02), their settings checked and the saved filter they
//! follow; the burndown and workload mini-heatmap gadgets (L14-US03), the
//! board or team they name, what the reader may see of them, and busy time
//! for confidential load; shares (L14-US04) with members, groups, teams and
//! the whole organization, viewers and editors, the strongest role, the
//! reader's own rights on gadgets, revocation, real-time signals, and
//! shared dashboards outliving their owner's departure; and the one each
//! member chose as their home page (L18-US03).

#![allow(clippy::unwrap_used)]

mod common;

use common::{TestApi, json, multi};
use infra::accounts::TenantRole;
use infra::uuid::Uuid;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
    json(request.send().await.unwrap()).await
}

/// A session opened for `account` in `tenant`: its cookie and CSRF token.
async fn session_of(api: &TestApi, tenant: &SeedTenant, account: Uuid) -> (String, String) {
    let settings = common::session_settings();
    let opened = infra::sessions::SessionStore::new(
        api.valkey.clone(),
        api.key_prefix.clone(),
        infra::sessions::SessionLifetime {
            idle: settings.idle,
            max_age: settings.max_age,
        },
    )
    .create(account, tenant.id)
    .await
    .unwrap();
    (opened.token, opened.session.csrf_token)
}

/// A request by the member of `session`.
fn by(
    api: &TestApi,
    tenant: &SeedTenant,
    session: &(String, String),
    method: Method,
    path: &str,
) -> reqwest::RequestBuilder {
    api.anonymous(method, tenant, path)
        .header("cookie", format!("mlbpp_session={}", session.0))
        .header("x-csrf-token", &session.1)
}

/// A member of `tenant`, and their session.
async fn member(db: &TestDb, api: &TestApi, tenant: &SeedTenant) -> (Uuid, (String, String)) {
    let account = db.add_member(tenant, TenantRole::Member).await.account_id;
    (account, session_of(api, tenant, account).await)
}

/// The dashboard `name`, created by `session`.
async fn create(api: &TestApi, tenant: &SeedTenant, session: &(String, String), name: &str) -> Value {
    let (status, dashboard) =
        send(by(api, tenant, session, Method::POST, "/api/v1/dashboards").json(&json!({"name": name}))).await;
    assert_eq!(status, 201, "{dashboard}");
    dashboard
}

fn id_of(value: &Value) -> &str {
    value["id"].as_str().unwrap()
}

fn etag_of(dashboard: &Value) -> String {
    format!("\"{}\"", dashboard["version"])
}

/// `body` sent to `path` by `session` with `If-Match` the ETag of `dashboard`.
async fn write(
    api: &TestApi,
    tenant: &SeedTenant,
    session: &(String, String),
    method: Method,
    path: &str,
    dashboard: &Value,
    body: Option<Value>,
) -> (u16, Value) {
    let request = by(api, tenant, session, method, path).header("if-match", etag_of(dashboard));
    send(match body {
        Some(body) => request.json(&body),
        None => request,
    })
    .await
}

/// The ids of the gadgets of `dashboard`, in order.
fn gadget_ids(dashboard: &Value) -> Vec<&str> {
    dashboard["gadgets"]
        .as_array()
        .unwrap()
        .iter()
        .map(id_of)
        .collect()
}

#[tokio::test]
async fn a_member_creates_dashboards_and_opens_the_last_viewed_one_first() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let (me, mine) = member(&db, &api, a).await;

    let (status, empty) = send(by(&api, a, &mine, Method::GET, "/api/v1/dashboards")).await;
    assert_eq!(status, 200);
    assert_eq!(empty, json!({"items": [], "openingId": null, "homeId": null}));

    let res = by(&api, a, &mine, Method::POST, "/api/v1/dashboards")
        .header("idempotency-key", "first-dashboard")
        .json(&json!({"name": "  Platform steering "}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 201);
    assert_eq!(res.headers()["etag"], "\"1\"");
    let location = res.headers()["location"].to_str().unwrap().to_owned();
    let (_, platform) = json(res).await;
    assert_eq!(location, format!("/api/v1/dashboards/{}", id_of(&platform)));
    let display_name = platform["owner"]["displayName"].clone();
    assert!(display_name.is_string(), "{platform}");
    assert_eq!(
        platform,
        json!({
            "id": id_of(&platform),
            "name": "Platform steering",
            "owner": {"accountId": me, "displayName": display_name},
            "mine": true,
            "access": "owner",
            "canEdit": true,
            "canShare": true,
            "canDelete": true,
            "shares": [],
            "gadgets": [],
            "version": 1
        })
    );
    // The same key replays the creation.
    let (status, again) = send(
        by(&api, a, &mine, Method::POST, "/api/v1/dashboards")
            .header("idempotency-key", "first-dashboard")
            .json(&json!({"name": "  Platform steering "})),
    )
    .await;
    assert_eq!((status, id_of(&again)), (201, id_of(&platform)));

    let alpha = create(&api, a, &mine, "alpha").await;
    let (_, list) = send(by(&api, a, &mine, Method::GET, "/api/v1/dashboards")).await;
    let names: Vec<&str> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["alpha", "Platform steering"],
        "by name, whatever the case"
    );
    assert_eq!(list["openingId"], id_of(&alpha), "none viewed yet: the first");

    let (status, _) = send(
        by(&api, a, &mine, Method::PUT, "/api/v1/dashboards/last-viewed")
            .json(&json!({"dashboardId": id_of(&platform)})),
    )
    .await;
    assert_eq!(status, 204);
    let (_, list) = send(by(&api, a, &mine, Method::GET, "/api/v1/dashboards")).await;
    assert_eq!(list["openingId"], id_of(&platform));

    // Once it is deleted, the first one opens again.
    let (status, _) = write(
        &api,
        a,
        &mine,
        Method::DELETE,
        &format!("/api/v1/dashboards/{}", id_of(&platform)),
        &platform,
        None,
    )
    .await;
    assert_eq!(status, 204);
    let (_, list) = send(by(&api, a, &mine, Method::GET, "/api/v1/dashboards")).await;
    assert_eq!(list["openingId"], id_of(&alpha));
    let (status, _) = send(by(
        &api,
        a,
        &mine,
        Method::GET,
        &format!("/api/v1/dashboards/{}", id_of(&platform)),
    ))
    .await;
    assert_eq!(status, 404);

    // Read with its ETag: 304 while current.
    let res = by(
        &api,
        a,
        &mine,
        Method::GET,
        &format!("/api/v1/dashboards/{}", id_of(&alpha)),
    )
    .header("if-none-match", "\"1\"")
    .send()
    .await
    .unwrap();
    assert_eq!(res.status(), 304);
}

#[tokio::test]
async fn gadgets_are_added_laid_out_changed_and_removed_with_the_dashboards_version() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let (_, mine) = member(&db, &api, a).await;
    let board = create(&api, a, &mine, "Platform").await;
    let gadgets = format!("/api/v1/dashboards/{}/gadgets", id_of(&board));

    let res = by(&api, a, &mine, Method::POST, &gadgets)
        .header("if-match", etag_of(&board))
        .json(&json!({"kind": "my_tickets"}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 201);
    assert_eq!(res.headers()["etag"], "\"2\"");
    let (_, board) = json(res).await;
    let first = &board["gadgets"][0];
    assert_eq!(
        first,
        &json!({
            "id": id_of(first),
            "kind": "my_tickets",
            "title": null,
            "width": 2,
            "height": 2,
            "settings": {},
            "query": "assignee = currentUser() AND statusCategory != done ORDER BY priority DESC, updated DESC",
            "filter": null,
            "filterUnavailable": false,
            "board": null,
            "boardUnavailable": false,
            "team": null,
            "teamUnavailable": false
        })
    );
    // Its query runs as it is.
    let (status, page) =
        send(by(&api, a, &mine, Method::POST, "/api/v1/search").json(&json!({"query": first["query"]})))
            .await;
    assert_eq!(status, 200, "{page}");

    let (status, board) = write(
        &api,
        a,
        &mine,
        Method::POST,
        &gadgets,
        &board,
        Some(json!({"kind": "my_tickets", "title": " Urgent ", "width": 4, "height": 1})),
    )
    .await;
    assert_eq!(status, 201, "{board}");
    let ids: Vec<String> = gadget_ids(&board).into_iter().map(str::to_owned).collect();
    assert_eq!(board["gadgets"][1]["title"], "Urgent");

    // A stale tab is told, and changes nothing.
    let stale = json!({"version": 2});
    let (status, problem) = write(
        &api,
        a,
        &mine,
        Method::POST,
        &gadgets,
        &stale,
        Some(json!({"kind": "my_tickets"})),
    )
    .await;
    assert_eq!(status, 412, "{problem}");
    // So is a write without If-Match.
    let (status, _) =
        send(by(&api, a, &mine, Method::POST, &gadgets).json(&json!({"kind": "my_tickets"}))).await;
    assert_eq!(status, 428);

    // Moved and resized: the second first, both renamed with the dashboard.
    let path = format!("/api/v1/dashboards/{}", id_of(&board));
    let layout = json!({
        "name": "Ops",
        "gadgets": [
            {"id": ids[1], "width": 2, "height": 3},
            {"id": ids[0], "width": 1, "height": 1}
        ]
    });
    let (status, laid_out) = write(&api, a, &mine, Method::PUT, &path, &board, Some(layout.clone())).await;
    assert_eq!(status, 200, "{laid_out}");
    assert_eq!(laid_out["name"], "Ops");
    assert_eq!(gadget_ids(&laid_out), [ids[1].as_str(), ids[0].as_str()]);
    assert_eq!(
        (
            laid_out["gadgets"][0]["height"].clone(),
            laid_out["gadgets"][1]["width"].clone()
        ),
        (json!(3), json!(1))
    );
    let (status, problem) = write(&api, a, &mine, Method::PUT, &path, &board, Some(layout)).await;
    assert_eq!(status, 412, "the layout of an older version: {problem}");

    // Changed: its title, size and settings.
    let one = format!("{gadgets}/{}", ids[0]);
    let (status, changed) = write(
        &api,
        a,
        &mine,
        Method::PUT,
        &one,
        &laid_out,
        Some(json!({"title": "", "width": 3, "height": 2, "settings": {}})),
    )
    .await;
    assert_eq!(status, 200, "{changed}");
    let gadget = &changed["gadgets"][1];
    assert_eq!(
        (gadget["title"].clone(), gadget["width"].clone()),
        (Value::Null, json!(3))
    );

    // Removed: the other stays alone.
    let (status, removed) = write(&api, a, &mine, Method::DELETE, &one, &changed, None).await;
    assert_eq!(status, 200, "{removed}");
    assert_eq!(gadget_ids(&removed), [ids[1].as_str()]);
    assert_eq!(removed["version"], 6);
    let (status, _) = write(&api, a, &mine, Method::DELETE, &one, &removed, None).await;
    assert_eq!(status, 404, "already removed");
}

#[tokio::test]
async fn invalid_gadgets_layouts_and_names_are_refused_with_their_fields() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let (_, mine) = member(&db, &api, a).await;

    let (status, problem) =
        send(by(&api, a, &mine, Method::POST, "/api/v1/dashboards").json(&json!({"name": "  "}))).await;
    assert_eq!(status, 400);
    assert_eq!(problem["errors"], json!([{"field": "name", "code": "required"}]));

    let board = create(&api, a, &mine, "Platform").await;
    let gadgets = format!("/api/v1/dashboards/{}/gadgets", id_of(&board));
    for (body, field, code) in [
        (json!({"kind": "velocity"}), "kind", "not_allowed"),
        (
            json!({"kind": "my_tickets", "settings": {"query": "x"}}),
            "settings",
            "invalid",
        ),
        (
            json!({"kind": "my_tickets", "settings": []}),
            "settings",
            "invalid",
        ),
        (json!({"kind": "my_tickets", "width": 5}), "width", "out_of_range"),
        (
            json!({"kind": "my_tickets", "height": 0}),
            "height",
            "out_of_range",
        ),
        (
            json!({"kind": "my_tickets", "title": "x".repeat(101)}),
            "title",
            "too_long",
        ),
    ] {
        let (status, problem) =
            write(&api, a, &mine, Method::POST, &gadgets, &board, Some(body.clone())).await;
        assert_eq!(status, 400, "{body}: {problem}");
        assert_eq!(problem["code"], "validation_failed", "{body}");
        assert_eq!(
            problem["errors"],
            json!([{"field": field, "code": code}]),
            "{body}"
        );
    }

    let (_, board) = write(
        &api,
        a,
        &mine,
        Method::POST,
        &gadgets,
        &board,
        Some(json!({"kind": "my_tickets"})),
    )
    .await;
    let gadget = gadget_ids(&board)[0].to_owned();
    let path = format!("/api/v1/dashboards/{}", id_of(&board));
    for (layout, errors) in [
        (json!([]), json!([{"field": "gadgets", "code": "mismatch"}])),
        (
            json!([{"id": gadget, "width": 1, "height": 1}, {"id": gadget, "width": 1, "height": 1}]),
            json!([{"field": "gadgets", "code": "mismatch"}]),
        ),
        (
            json!([{"id": gadget, "width": 0, "height": 4}]),
            json!([
                {"field": "gadgets[0].width", "code": "out_of_range"},
                {"field": "gadgets[0].height", "code": "out_of_range"}
            ]),
        ),
    ] {
        let (status, problem) = write(
            &api,
            a,
            &mine,
            Method::PUT,
            &path,
            &board,
            Some(json!({"name": "Platform", "gadgets": layout})),
        )
        .await;
        assert_eq!(status, 400, "{problem}");
        assert_eq!(problem["errors"], errors);
    }
    let (status, _) = write(
        &api,
        a,
        &mine,
        Method::PUT,
        &format!("{gadgets}/{}", Uuid::nil()),
        &board,
        Some(json!({"width": 1, "height": 1})),
    )
    .await;
    assert_eq!(status, 404, "no such gadget");
}

#[tokio::test]
async fn a_member_owns_fifty_dashboards_and_a_dashboard_thirty_gadgets_at_most() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let (me, mine) = member(&db, &api, a).await;
    let board = create(&api, a, &mine, "Full").await;
    let board_id: Uuid = id_of(&board).parse().unwrap();
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    for n in 1..50 {
        infra::dashboards::insert(&mut tx, infra::id::new_id(), me, &format!("Board {n}"))
            .await
            .unwrap();
    }
    let settings = json!({});
    for _ in 0..30 {
        let input = infra::dashboards::GadgetInput {
            kind: "my_tickets",
            title: None,
            width: 1,
            height: 1,
            settings: &settings,
        };
        infra::dashboards::add_gadget(&mut tx, board_id, None, infra::id::new_id(), &input)
            .await
            .unwrap()
            .unwrap();
    }
    tx.commit().await.unwrap();

    let (status, problem) =
        send(by(&api, a, &mine, Method::POST, "/api/v1/dashboards").json(&json!({"name": "One more"}))).await;
    assert_eq!((status, problem["code"].as_str()), (409, Some("dashboard.limit")));

    let (_, board) = send(by(
        &api,
        a,
        &mine,
        Method::GET,
        &format!("/api/v1/dashboards/{board_id}"),
    ))
    .await;
    let (status, problem) = write(
        &api,
        a,
        &mine,
        Method::POST,
        &format!("/api/v1/dashboards/{board_id}/gadgets"),
        &board,
        Some(json!({"kind": "my_tickets"})),
    )
    .await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (409, Some("dashboard.gadget_limit"))
    );
}

/// Makes `dashboard` (`null`: none) the home page of `session`.
async fn choose_home(
    api: &TestApi,
    tenant: &SeedTenant,
    session: &(String, String),
    dashboard: &Value,
) -> (u16, Value) {
    send(
        by(api, tenant, session, Method::PUT, "/api/v1/dashboards/home")
            .json(&json!({"dashboardId": dashboard})),
    )
    .await
}

async fn home_of(api: &TestApi, tenant: &SeedTenant, session: &(String, String)) -> Value {
    let (status, list) = send(by(api, tenant, session, Method::GET, "/api/v1/dashboards")).await;
    assert_eq!(status, 200, "{list}");
    list["homeId"].clone()
}

#[tokio::test]
async fn each_member_chooses_a_dashboard_they_see_as_their_home_page() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let (_, lucas) = member(&db, &api, a).await;
    let (camille_id, camille) = member(&db, &api, a).await;
    let (_, beta) = member(&db, &api, b).await;
    let first = create(&api, a, &lucas, "First").await;
    let second = create(&api, a, &lucas, "Second").await;
    assert_eq!(
        home_of(&api, a, &lucas).await,
        Value::Null,
        "none until one is chosen"
    );

    // Chosen, changed, then none.
    for chosen in [&first["id"], &second["id"], &Value::Null, &second["id"]] {
        assert_eq!(choose_home(&api, a, &lucas, chosen).await.0, 204);
        assert_eq!(home_of(&api, a, &lucas).await, *chosen);
    }

    // Not one that is not shared with them, in the tenant or out of it.
    for (tenant, session) in [(a, &camille), (b, &beta)] {
        let (status, problem) = choose_home(&api, tenant, session, &second["id"]).await;
        assert_eq!((status, &problem["code"]), (404, &json!("not_found")));
        assert_eq!(home_of(&api, tenant, session).await, Value::Null);
    }

    // Shared with Camille, who chooses it: each has their own.
    let path = format!("/api/v1/dashboards/{}", id_of(&second));
    let viewer = json!({"target": "member", "targetId": camille_id, "role": "viewer"});
    let shares = format!("{path}/shares");
    let again = Some(viewer.clone());
    let (status, shared) = write(&api, a, &lucas, Method::POST, &shares, &second, Some(viewer)).await;
    assert_eq!(status, 201, "{shared}");
    assert_eq!(choose_home(&api, a, &camille, &second["id"]).await.0, 204);
    assert_eq!(choose_home(&api, a, &lucas, &first["id"]).await.0, 204);
    assert_eq!(home_of(&api, a, &camille).await, second["id"]);

    // No longer shared: none, until it is again.
    let share = format!("{shares}/{}", shared["shares"][0]["id"].as_str().unwrap());
    let (status, revoked) = write(&api, a, &lucas, Method::DELETE, &share, &shared, None).await;
    assert_eq!(status, 200, "{revoked}");
    assert_eq!(home_of(&api, a, &camille).await, Value::Null);
    let (_, shared) = write(&api, a, &lucas, Method::POST, &shares, &revoked, again).await;
    assert_eq!(home_of(&api, a, &camille).await, second["id"]);

    // Deleted: none.
    let (status, _) = write(&api, a, &lucas, Method::DELETE, &path, &shared, None).await;
    assert_eq!(status, 204);
    assert_eq!(home_of(&api, a, &camille).await, Value::Null);
    assert_eq!(home_of(&api, a, &lucas).await, first["id"]);
}

#[tokio::test]
async fn another_members_or_tenants_dashboard_is_not_found() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let (_, mine) = member(&db, &api, a).await;
    let (_, theirs) = member(&db, &api, a).await;
    let board = create(&api, a, &mine, "Private").await;
    let path = format!("/api/v1/dashboards/{}", id_of(&board));
    let gadgets = format!("{path}/gadgets");
    let (_, board) = write(
        &api,
        a,
        &mine,
        Method::POST,
        &gadgets,
        &board,
        Some(json!({"kind": "my_tickets"})),
    )
    .await;
    let gadget = format!("{gadgets}/{}", gadget_ids(&board)[0]);

    let (_, list) = send(by(&api, a, &theirs, Method::GET, "/api/v1/dashboards")).await;
    assert_eq!(list["items"], json!([]));
    let attempts = [
        (Method::GET, path.clone(), None),
        (
            Method::PUT,
            path.clone(),
            Some(json!({"name": "Mine now", "gadgets": []})),
        ),
        (Method::DELETE, path.clone(), None),
        (Method::POST, gadgets.clone(), Some(json!({"kind": "my_tickets"}))),
        (
            Method::PUT,
            gadget.clone(),
            Some(json!({"width": 1, "height": 1})),
        ),
        (Method::DELETE, gadget.clone(), None),
    ];
    for (method, target, body) in &attempts {
        let (status, problem) = write(&api, a, &theirs, method.clone(), target, &board, body.clone()).await;
        assert_eq!(status, 404, "{method} {target}: {problem}");
    }
    let (status, _) = send(
        by(&api, a, &theirs, Method::PUT, "/api/v1/dashboards/last-viewed")
            .json(&json!({"dashboardId": id_of(&board)})),
    )
    .await;
    assert_eq!(status, 404);

    // Another tenant's admin neither.
    for (method, target, body) in attempts {
        let request = api.request(method.clone(), b, &target).header("if-match", "*");
        let (status, _) = send(match body {
            Some(body) => request.json(&body),
            None => request,
        })
        .await;
        assert_eq!(status, 404, "{method} {target} from tenant B");
    }
    // Still there, untouched.
    let (status, kept) = send(by(&api, a, &mine, Method::GET, &path)).await;
    assert_eq!((status, kept["version"].clone()), (200, json!(2)));
}

/// The gadget `body` added to `dashboard` by `session`: the dashboard.
async fn add(
    api: &TestApi,
    tenant: &SeedTenant,
    session: &(String, String),
    dashboard: &Value,
    body: Value,
) -> (u16, Value) {
    let path = format!("/api/v1/dashboards/{}/gadgets", id_of(dashboard));
    write(api, tenant, session, Method::POST, &path, dashboard, Some(body)).await
}

#[tokio::test]
async fn query_gadgets_store_checked_settings_with_their_defaults() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let (_, mine) = member(&db, &api, a).await;
    let mut board = create(&api, a, &mine, "Platform").await;

    let (status, added) = add(
        &api,
        a,
        &mine,
        &board,
        json!({"kind": "filter_results", "settings": {"query": "project = PLAT"}}),
    )
    .await;
    assert_eq!(status, 201, "{added}");
    let list = &added["gadgets"][0];
    assert_eq!(
        (
            &list["settings"],
            &list["query"],
            &list["width"],
            &list["filter"],
            &list["filterUnavailable"]
        ),
        (
            &json!({"query": "project = PLAT", "columns": ["key", "summary", "status", "assignee"], "pageSize": 10}),
            &json!("project = PLAT"),
            &json!(2),
            &Value::Null,
            &json!(false)
        )
    );
    board = added;

    let (status, added) = add(
        &api,
        a,
        &mine,
        &board,
        json!({"kind": "counter", "settings": {"query": "statusCategory != done"}}),
    )
    .await;
    assert_eq!(status, 201, "{added}");
    assert_eq!(
        (&added["gadgets"][1]["width"], &added["gadgets"][1]["height"]),
        (&json!(1), &json!(1))
    );
    board = added;

    let (status, added) = add(
        &api,
        a,
        &mine,
        &board,
        json!({"kind": "chart", "title": "Load by week", "settings": {
            "query": "", "chart": "pie", "groupBy": {"field": "Due", "period": "week"}, "limit": 5}}),
    )
    .await;
    assert_eq!(status, 201, "{added}");
    assert_eq!(
        added["gadgets"][2]["settings"],
        json!({"query": "", "chart": "pie", "groupBy": {"field": "due", "period": "week"}, "limit": 5})
    );
    board = added;

    // Changed: other columns, a page of 20.
    let gadget = format!(
        "/api/v1/dashboards/{}/gadgets/{}",
        id_of(&board),
        board["gadgets"][0]["id"].as_str().unwrap()
    );
    let (status, changed) = write(
        &api,
        a,
        &mine,
        Method::PUT,
        &gadget,
        &board,
        Some(json!({"width": 4, "height": 2, "settings": {"query": "project = PLAT ORDER BY due", "columns": ["key", "dueDate"], "pageSize": 20}})),
    )
    .await;
    assert_eq!(status, 200, "{changed}");
    assert_eq!(
        changed["gadgets"][0]["settings"]["columns"],
        json!(["key", "dueDate"])
    );
    assert_eq!(changed["gadgets"][0]["query"], "project = PLAT ORDER BY due");
    board = changed;

    // Refused, nothing saved: a query that does not run, with its position.
    let (status, problem) = add(
        &api,
        a,
        &mine,
        &board,
        json!({"kind": "counter", "settings": {"query": "status = "}}),
    )
    .await;
    assert_eq!(status, 400, "{problem}");
    assert_eq!(
        (&problem["code"], &problem["query"]["position"]),
        (&json!("query.invalid"), &json!(9))
    );
    let (status, problem) = add(
        &api,
        a,
        &mine,
        &board,
        json!({"kind": "counter", "settings": {"query": "nosuchfield = 3"}}),
    )
    .await;
    assert_eq!(status, 400, "{problem}");
    assert_eq!(problem["code"], "query.invalid", "an unknown custom field");
    for (body, field, code) in [
        (
            json!({"kind": "counter", "settings": {}}),
            "settings.query",
            "required",
        ),
        (
            json!({"kind": "counter", "settings": {"query": "", "filterId": Uuid::nil()}}),
            "settings.filterId",
            "not_allowed",
        ),
        (
            json!({"kind": "counter", "settings": {"filterId": Uuid::nil()}}),
            "settings.filterId",
            "not_found",
        ),
        (
            json!({"kind": "counter", "settings": {"query": "", "columns": ["key"]}}),
            "settings",
            "invalid",
        ),
        (
            json!({"kind": "counter", "settings": {"query": "", "colour": "red"}}),
            "settings",
            "invalid",
        ),
        (
            json!({"kind": "filter_results", "settings": {"query": "", "columns": ["key", "colour"]}}),
            "settings.columns[1]",
            "not_allowed",
        ),
        (
            json!({"kind": "filter_results", "settings": {"query": "", "columns": []}}),
            "settings.columns",
            "required",
        ),
        (
            json!({"kind": "filter_results", "settings": {"query": "", "pageSize": 7}}),
            "settings.pageSize",
            "not_allowed",
        ),
        (
            json!({"kind": "chart", "settings": {"query": ""}}),
            "settings.groupBy",
            "required",
        ),
        (
            json!({"kind": "chart", "settings": {"query": "", "chart": "line", "groupBy": {"field": "status"}}}),
            "settings.chart",
            "not_allowed",
        ),
        (
            json!({"kind": "chart", "settings": {"query": "", "groupBy": {"field": "summary"}}}),
            "settings.groupBy.field",
            "not_groupable",
        ),
        (
            json!({"kind": "chart", "settings": {"query": "", "groupBy": {"field": "created"}}}),
            "settings.groupBy.period",
            "required",
        ),
        (
            json!({"kind": "chart", "settings": {"query": "", "groupBy": {"field": "nosuchfield"}}}),
            "settings.groupBy.field",
            "unknown_field",
        ),
        (
            json!({"kind": "chart", "settings": {"query": "", "groupBy": {"field": "status"}, "limit": 25}}),
            "settings.limit",
            "out_of_range",
        ),
    ] {
        let (status, problem) = add(&api, a, &mine, &board, body.clone()).await;
        assert_eq!(status, 400, "{body}: {problem}");
        assert_eq!(problem["errors"][0]["field"], field, "{body}: {problem}");
        assert_eq!(problem["errors"][0]["code"], code, "{body}: {problem}");
    }
    let (status, unchanged) = send(by(
        &api,
        a,
        &mine,
        Method::GET,
        &format!("/api/v1/dashboards/{}", id_of(&board)),
    ))
    .await;
    assert_eq!(status, 200);
    assert_eq!(gadget_ids(&unchanged).len(), 3, "nothing saved");
}

#[tokio::test]
async fn a_gadget_follows_its_saved_filter_until_it_is_no_longer_seen() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let (_, mine) = member(&db, &api, a).await;
    let (_, colleague) = member(&db, &api, a).await;
    let (status, filter) = send(
        by(&api, a, &mine, Method::POST, "/api/v1/saved-filters")
            .json(&json!({"name": "Open incidents", "icon": "bug_report", "query": "type = bug"})),
    )
    .await;
    assert_eq!(status, 201, "{filter}");
    let filter_path = format!("/api/v1/saved-filters/{}", id_of(&filter));
    let board = create(&api, a, &mine, "Support").await;
    let (status, added) = add(
        &api,
        a,
        &mine,
        &board,
        json!({"kind": "counter", "settings": {"filterId": filter["id"]}}),
    )
    .await;
    assert_eq!(status, 201, "{added}");
    let gadget = &added["gadgets"][0];
    assert_eq!(
        (
            &gadget["settings"],
            &gadget["query"],
            &gadget["filter"],
            &gadget["filterUnavailable"]
        ),
        (
            &json!({"filterId": filter["id"]}),
            &json!("type = bug"),
            &json!({"id": filter["id"], "name": "Open incidents"}),
            &json!(false)
        )
    );
    let board_path = format!("/api/v1/dashboards/{}", id_of(&board));

    // Edited: the gadget follows.
    let (status, edited) = send(
        by(&api, a, &mine, Method::PUT, &filter_path)
            .header("if-match", "*")
            .json(&json!({"name": "Open bugs", "icon": "bug_report", "query": "type = bug AND statusCategory != done"})),
    )
    .await;
    assert_eq!(status, 200, "{edited}");
    let (_, read) = send(by(&api, a, &mine, Method::GET, &board_path)).await;
    assert_eq!(
        read["gadgets"][0]["query"],
        "type = bug AND statusCategory != done"
    );
    assert_eq!(read["gadgets"][0]["filter"]["name"], "Open bugs");

    // Someone else's private filter cannot be followed.
    let (status, theirs) = send(
        by(&api, a, &colleague, Method::POST, "/api/v1/saved-filters")
            .json(&json!({"name": "Mine only", "icon": "bug_report", "query": "priority = highest"})),
    )
    .await;
    assert_eq!(status, 201, "{theirs}");
    let (status, problem) = add(
        &api,
        a,
        &mine,
        &read,
        json!({"kind": "counter", "settings": {"filterId": theirs["id"]}}),
    )
    .await;
    assert_eq!(status, 400, "{problem}");
    assert_eq!(
        problem["errors"],
        json!([{"field": "settings.filterId", "code": "not_found"}])
    );

    // Deleted: the gadget stays and says so.
    let (status, _) = send(by(&api, a, &mine, Method::DELETE, &filter_path).header("if-match", "*")).await;
    assert_eq!(status, 204);
    let (_, read) = send(by(&api, a, &mine, Method::GET, &board_path)).await;
    let gadget = &read["gadgets"][0];
    assert_eq!(
        (&gadget["query"], &gadget["filter"], &gadget["filterUnavailable"]),
        (&Value::Null, &Value::Null, &json!(true))
    );
}

/// A request by a tenant admin of `tenant`, in English.
fn admin(api: &TestApi, tenant: &SeedTenant, method: Method, path: &str) -> reqwest::RequestBuilder {
    api.request(method, tenant, path).header("accept-language", "en")
}

/// What a tenant admin created at `path`.
async fn created(api: &TestApi, tenant: &SeedTenant, path: &str, body: Value) -> Value {
    let (status, created) = send(admin(api, tenant, Method::POST, path).json(&body)).await;
    assert!(status == 201 || status == 200, "{path}: {status} {created}");
    created
}

/// The node `body`, created by a tenant admin: its id.
async fn node(api: &TestApi, tenant: &SeedTenant, body: Value) -> String {
    created(api, tenant, "/api/v1/nodes", body).await["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A board of `kind` on `node`: its id.
async fn agile_board(api: &TestApi, tenant: &SeedTenant, node: &str, name: &str, kind: &str) -> String {
    created(
        api,
        tenant,
        "/api/v1/boards",
        json!({
            "nodeId": node,
            "name": name,
            "kind": kind,
            "filter": "project = PLAT ORDER BY key",
            "columns": [
                {"name": "To do", "statuses": ["todo"]},
                {"name": "Done", "statuses": ["done"]}
            ],
            "quickFilters": []
        }),
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The team "Platform" ("Plateforme" in French): its id.
async fn platform_team(api: &TestApi, tenant: &SeedTenant) -> String {
    created(
        api,
        tenant,
        "/api/v1/teams",
        json!({"nameTranslations": {"fr": "Plateforme", "en": "Platform"}}),
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The Reader role granted to `account` on `node`: the grant's id.
async fn grant_reader(api: &TestApi, tenant: &SeedTenant, node: &str, account: Uuid) -> String {
    let (status, roles) = send(admin(api, tenant, Method::GET, "/api/v1/tenant/roles")).await;
    assert_eq!(status, 200, "{roles}");
    let reader = roles["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["labelTranslations"]["en"] == "Reader")
        .unwrap()["id"]
        .clone();
    created(
        api,
        tenant,
        &format!("/api/v1/nodes/{node}/grants"),
        json!({"roleId": reader, "accountId": account}),
    )
    .await["grantId"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn settings_errors(problem: &Value) -> &Value {
    &problem["errors"]
}

#[tokio::test]
async fn agile_and_workload_gadgets_name_a_scrum_board_or_a_team_the_member_sees() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let plat = node(
        &api,
        a,
        json!({"type": "project", "name": "Identity platform", "key": "PLAT"}),
    )
    .await;
    let ops = node(
        &api,
        a,
        json!({"type": "project", "name": "Operations", "key": "OPS"}),
    )
    .await;
    let sprints = agile_board(&api, a, &plat, "Platform sprints", "scrum").await;
    let flow = agile_board(&api, a, &plat, "Platform flow", "kanban").await;
    let elsewhere = agile_board(&api, a, &ops, "Operations sprints", "scrum").await;
    let team = platform_team(&api, a).await;
    let theirs_node = node(
        &api,
        b,
        json!({"type": "project", "name": "Theirs", "key": "THR"}),
    )
    .await;
    let their_board = agile_board(&api, b, &theirs_node, "Their sprints", "scrum").await;
    let their_team = platform_team(&api, b).await;
    let (account, mine) = member(&db, &api, a).await;
    let grant = grant_reader(&api, a, &plat, account).await;
    let dashboard = create(&api, a, &mine, "Delivery").await;

    // A burndown names a Scrum board the member sees.
    let (status, added) = add(
        &api,
        a,
        &mine,
        &dashboard,
        json!({"kind": "burndown", "settings": {"boardId": sprints}}),
    )
    .await;
    assert_eq!(status, 201, "{added}");
    let burndown = &added["gadgets"][0];
    assert_eq!(
        (
            &burndown["settings"],
            &burndown["query"],
            &burndown["width"],
            &burndown["board"],
            &burndown["boardUnavailable"],
            &burndown["team"],
        ),
        (
            &json!({"boardId": sprints}),
            &Value::Null,
            &json!(2),
            &json!({"id": sprints, "name": "Platform sprints", "estimation": "points"}),
            &json!(false),
            &Value::Null,
        )
    );

    // A mini-heatmap names a team, over four weeks unless told.
    let (status, added) = add(
        &api,
        a,
        &mine,
        &added,
        json!({"kind": "workload_heatmap", "settings": {"teamId": team}}),
    )
    .await;
    assert_eq!(status, 201, "{added}");
    let heatmap = &added["gadgets"][1];
    assert_eq!(
        (
            &heatmap["settings"],
            &heatmap["team"],
            &heatmap["teamUnavailable"],
            &heatmap["board"]
        ),
        (
            &json!({"teamId": team, "weeks": 4}),
            &json!({"id": team, "name": "Plateforme"}),
            &json!(false),
            &Value::Null
        ),
        "in the tenant's language unless asked"
    );
    let path = format!("/api/v1/dashboards/{}", id_of(&added));
    let (status, english) =
        send(by(&api, a, &mine, Method::GET, &path).header("accept-language", "en")).await;
    assert_eq!(status, 200, "{english}");
    assert_eq!(english["gadgets"][1]["team"]["name"], "Platform");
    let gadget_path = format!("{path}/gadgets/{}", heatmap["id"].as_str().unwrap());
    let (status, changed) = write(
        &api,
        a,
        &mine,
        Method::PUT,
        &gadget_path,
        &added,
        Some(json!({"width": 4, "height": 1, "settings": {"teamId": team, "weeks": 12}})),
    )
    .await;
    assert_eq!(status, 200, "{changed}");
    assert_eq!(
        changed["gadgets"][1]["settings"],
        json!({"teamId": team, "weeks": 12})
    );

    // Refused: what is missing, of another kind, out of range, not Scrum,
    // not seen, or of another tenant.
    let refused = [
        (
            json!({"kind": "burndown"}),
            json!([{"field": "settings.boardId", "code": "required"}]),
        ),
        (
            json!({"kind": "burndown", "settings": {"boardId": sprints, "weeks": 4}}),
            json!([{"field": "settings", "code": "invalid"}]),
        ),
        (
            json!({"kind": "burndown", "settings": {"boardId": flow}}),
            json!([{"field": "settings.boardId", "code": "not_scrum"}]),
        ),
        (
            json!({"kind": "burndown", "settings": {"boardId": elsewhere}}),
            json!([{"field": "settings.boardId", "code": "not_found"}]),
        ),
        (
            json!({"kind": "burndown", "settings": {"boardId": their_board}}),
            json!([{"field": "settings.boardId", "code": "not_found"}]),
        ),
        (
            json!({"kind": "workload_heatmap", "settings": {"weeks": 4}}),
            json!([{"field": "settings.teamId", "code": "required"}]),
        ),
        (
            json!({"kind": "workload_heatmap", "settings": {"teamId": team, "weeks": 13}}),
            json!([{"field": "settings.weeks", "code": "out_of_range"}]),
        ),
        (
            json!({"kind": "workload_heatmap", "settings": {"teamId": team, "weeks": 1}}),
            json!([{"field": "settings.weeks", "code": "out_of_range"}]),
        ),
        (
            json!({"kind": "workload_heatmap", "settings": {"teamId": their_team}}),
            json!([{"field": "settings.teamId", "code": "not_found"}]),
        ),
        (
            json!({"kind": "workload_heatmap", "settings": {"teamId": Uuid::now_v7()}}),
            json!([{"field": "settings.teamId", "code": "not_found"}]),
        ),
    ];
    for (body, errors) in refused {
        let (status, problem) = add(&api, a, &mine, &changed, body.clone()).await;
        assert_eq!(status, 400, "{body}: {problem}");
        assert_eq!(settings_errors(&problem), &errors, "{body}");
    }

    // The member no longer sees the board, and the team is deleted: the
    // gadgets stay and say so.
    let (status, _) = send(admin(
        &api,
        a,
        Method::DELETE,
        &format!("/api/v1/nodes/{plat}/grants/{grant}"),
    ))
    .await;
    assert_eq!(status, 204);
    let (status, _) =
        send(admin(&api, a, Method::DELETE, &format!("/api/v1/teams/{team}")).header("if-match", "*")).await;
    assert_eq!(status, 204);
    let (status, read) = send(by(&api, a, &mine, Method::GET, &path)).await;
    assert_eq!(status, 200, "{read}");
    assert_eq!(
        (
            &read["gadgets"][0]["board"],
            &read["gadgets"][0]["boardUnavailable"],
            &read["gadgets"][1]["team"],
            &read["gadgets"][1]["teamUnavailable"],
        ),
        (&Value::Null, &json!(true), &Value::Null, &json!(true))
    );
    // Nor can its sprints be read any more.
    let (status, _) = send(by(
        &api,
        a,
        &mine,
        Method::GET,
        &format!("/api/v1/boards/{sprints}/sprints?state=open"),
    ))
    .await;
    assert_eq!(status, 404);
}

/// A story `KEY-1` in the project `key`, written by a tenant admin.
async fn story(api: &TestApi, tenant: &SeedTenant, key: &str) {
    let (status, form) = send(admin(
        api,
        tenant,
        Method::GET,
        &format!("/api/v1/projects/{key}/issue-form"),
    ))
    .await;
    assert_eq!(status, 200, "{form}");
    let story = form["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["key"] == "story")
        .unwrap()["id"]
        .clone();
    created(
        api,
        tenant,
        &format!("/api/v1/projects/{key}/issues"),
        json!({"typeId": story, "summary": format!("Work on {key}")}),
    )
    .await;
}

#[tokio::test]
async fn the_mini_heatmap_shows_confidential_load_as_busy_time_without_detail() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    // The program MOD holds PLAT and the confidential SEC; Camille, of the
    // team Platform, works 3 h a day on each the week of 16 November 2026.
    let program = node(
        &api,
        a,
        json!({"type": "program", "name": "Modernization", "key": "MOD"}),
    )
    .await;
    node(
        &api,
        a,
        json!({"type": "project", "name": "Identity platform", "key": "PLAT", "parentId": program}),
    )
    .await;
    let sec = node(
        &api,
        a,
        json!({"type": "project", "name": "Security audit", "key": "SEC", "parentId": program}),
    )
    .await;
    let (status, made) = send(
        admin(
            &api,
            a,
            Method::PUT,
            &format!("/api/v1/nodes/{sec}/confidentiality"),
        )
        .header("if-match", "*")
        .json(&json!({"confidential": true})),
    )
    .await;
    assert_eq!(status, 200, "{made}");
    story(&api, a, "PLAT").await;
    story(&api, a, "SEC").await;
    let camille = created(
        &api,
        a,
        "/api/v1/resources",
        json!({"kind": "generic", "displayName": "Camille Martin"}),
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let team = platform_team(&api, a).await;
    let (status, _) = send(admin(
        &api,
        a,
        Method::PUT,
        &format!("/api/v1/teams/{team}/members/{camille}"),
    ))
    .await;
    assert!(status < 300, "{status}");
    for key in ["PLAT-1", "SEC-1"] {
        created(
            &api,
            a,
            &format!("/api/v1/issues/{key}/assignments"),
            json!({"resourceId": camille, "segments": [
                {"start": "2026-11-16", "end": "2026-11-20", "mode": "hours_per_day", "value": 180}
            ]}),
        )
        .await;
    }

    // A reader of the program, whose grant SEC does not inherit, shows the
    // team on a dashboard.
    let (account, mine) = member(&db, &api, a).await;
    grant_reader(&api, a, &program, account).await;
    let dashboard = create(&api, a, &mine, "Load").await;
    let (status, added) = add(
        &api,
        a,
        &mine,
        &dashboard,
        json!({"kind": "workload_heatmap", "settings": {"teamId": team, "weeks": 2}}),
    )
    .await;
    assert_eq!(status, 201, "{added}");
    let gadget = &added["gadgets"][0];
    let heatmap_path = format!(
        "/api/v1/workload/heatmap?scale=week&from=2026-11-16&to=2026-11-29&teamId={}",
        gadget["team"]["id"].as_str().unwrap()
    );
    let (status, heatmap) = send(by(&api, a, &mine, Method::GET, &heatmap_path)).await;
    assert_eq!(status, 200, "{heatmap}");
    let row = &heatmap["rows"][0];
    assert_eq!(
        (&row["resource"]["displayName"], &row["load"], &row["hidden"]),
        (&json!("Camille Martin"), &json!([1800, 0]), &json!([900, 0])),
        "SEC's load counts, as busy time"
    );
    let cell = format!("/api/v1/workload/cell?resourceId={camille}&from=2026-11-16&to=2026-11-22");
    let (status, details) = send(by(&api, a, &mine, Method::GET, &cell)).await;
    assert_eq!(status, 200, "{details}");
    let items = details["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{details}");
    let keys: Vec<&Value> = items.iter().map(|i| &i["issue"]).collect();
    assert!(keys.iter().any(|issue| issue["key"] == "PLAT-1"), "{details}");
    let busy = items.iter().find(|i| i["issue"].is_null()).unwrap();
    assert_eq!((&busy["minutes"], &busy["segments"]), (&json!(900), &json!([])));
    assert!(!details.to_string().contains("SEC"), "no detail: {details}");

    // A tenant admin sees it all; another tenant sees nothing of the team.
    let (_, full) = send(admin(&api, a, Method::GET, &heatmap_path)).await;
    assert_eq!(full["rows"][0]["hidden"], json!([0, 0]));
    let (status, theirs) = send(admin(&api, &db.tenant_b, Method::GET, &heatmap_path)).await;
    assert_eq!(status, 200, "{theirs}");
    assert_eq!(theirs["rows"], json!([]));
}

/// The share `body` added to `dashboard` by `session`.
async fn share(
    api: &TestApi,
    tenant: &SeedTenant,
    session: &(String, String),
    dashboard: &Value,
    body: Value,
) -> (u16, Value) {
    let path = format!("/api/v1/dashboards/{}/shares", id_of(dashboard));
    write(api, tenant, session, Method::POST, &path, dashboard, Some(body)).await
}

/// The dashboard `id` as `session` reads it.
async fn read_as(api: &TestApi, tenant: &SeedTenant, session: &(String, String), id: &str) -> (u16, Value) {
    send(by(
        api,
        tenant,
        session,
        Method::GET,
        &format!("/api/v1/dashboards/{id}"),
    ))
    .await
}

/// The names of the dashboards `session` lists, with their access.
async fn listed(api: &TestApi, tenant: &SeedTenant, session: &(String, String)) -> Vec<(String, String)> {
    let (status, list) = send(by(api, tenant, session, Method::GET, "/api/v1/dashboards")).await;
    assert_eq!(status, 200, "{list}");
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["name"].as_str().unwrap().to_owned(),
                d["access"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// `(access, canEdit, canShare, canDelete)` of a dashboard as read.
fn rights(dashboard: &Value) -> (String, bool, bool, bool) {
    (
        dashboard["access"].as_str().unwrap().to_owned(),
        dashboard["canEdit"].as_bool().unwrap(),
        dashboard["canShare"].as_bool().unwrap(),
        dashboard["canDelete"].as_bool().unwrap(),
    )
}

fn r(access: &str, edit: bool, share: bool, delete: bool) -> (String, bool, bool, bool) {
    (access.to_owned(), edit, share, delete)
}

/// The share of `dashboard` naming `target_id` (`null`: the organization).
fn share_of<'a>(dashboard: &'a Value, target_id: &Value) -> &'a Value {
    dashboard["shares"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| &s["targetId"] == target_id)
        .unwrap()
}

#[tokio::test]
async fn a_viewer_reads_a_shared_dashboard_and_an_editor_changes_it_for_everyone() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let (owner, lucas) = member(&db, &api, a).await;
    let (camille_id, camille) = member(&db, &api, a).await;
    let (ines_id, ines) = member(&db, &api, a).await;
    let board = create(&api, a, &lucas, "Platform steering").await;
    let (_, board) = add(&api, a, &lucas, &board, json!({"kind": "my_tickets"})).await;
    let (_, board) = add(
        &api,
        a,
        &lucas,
        &board,
        json!({"kind": "counter", "settings": {"query": "type = bug"}}),
    )
    .await;
    let id = id_of(&board).to_owned();
    let path = format!("/api/v1/dashboards/{id}");

    // Shared with Camille, read only.
    let (status, shared) = share(
        &api,
        a,
        &lucas,
        &board,
        json!({"target": "member", "targetId": camille_id, "role": "viewer"}),
    )
    .await;
    assert_eq!(status, 201, "{shared}");
    assert_eq!(
        shared["version"],
        json!(board["version"].as_i64().unwrap() + 1),
        "a share bumps the version"
    );
    let camille_share = shared["shares"][0].clone();
    assert_eq!(
        shared["shares"],
        json!([{"id": camille_share["id"], "target": "member", "targetId": camille_id, "name": "Test Member", "role": "viewer"}])
    );
    assert_eq!(rights(&shared), r("owner", true, true, true));
    assert_eq!(
        listed(&api, a, &camille).await,
        [("Platform steering".to_owned(), "viewer".to_owned())]
    );
    let (status, seen) = read_as(&api, a, &camille, &id).await;
    assert_eq!(status, 200, "{seen}");
    assert_eq!(rights(&seen), r("viewer", false, false, false));
    assert_eq!(
        (seen["mine"].clone(), seen["owner"]["accountId"].clone()),
        (json!(false), json!(owner))
    );
    assert_eq!(seen["gadgets"], shared["gadgets"], "the same gadgets");
    assert_eq!(
        seen["shares"], shared["shares"],
        "a viewer sees whom it is shared with"
    );
    let (status, _) = send(
        by(&api, a, &camille, Method::PUT, "/api/v1/dashboards/last-viewed")
            .json(&json!({"dashboardId": id})),
    )
    .await;
    assert_eq!(status, 204, "a shared dashboard opens first too");
    let gadget = format!("{path}/gadgets/{}", gadget_ids(&shared)[0]);
    let share_path = format!("{path}/shares/{}", camille_share["id"].as_str().unwrap());
    for (method, target, body) in [
        (
            Method::PUT,
            path.clone(),
            Some(json!({"name": "Mine now", "gadgets": []})),
        ),
        (Method::DELETE, path.clone(), None),
        (
            Method::POST,
            format!("{path}/gadgets"),
            Some(json!({"kind": "my_tickets"})),
        ),
        (
            Method::PUT,
            gadget.clone(),
            Some(json!({"width": 1, "height": 1})),
        ),
        (Method::DELETE, gadget.clone(), None),
        (
            Method::POST,
            format!("{path}/shares"),
            Some(json!({"target": "organization", "role": "viewer"})),
        ),
        (Method::PUT, share_path.clone(), Some(json!({"role": "editor"}))),
        (Method::DELETE, share_path.clone(), None),
    ] {
        let (status, problem) = write(&api, a, &camille, method.clone(), &target, &shared, body).await;
        assert_eq!(
            (status, problem["code"].as_str()),
            (403, Some("forbidden")),
            "{method} {target}: {problem}"
        );
    }
    // Not shared with Inès, nor with another tenant.
    assert!(listed(&api, a, &ines).await.is_empty());
    assert_eq!(read_as(&api, a, &ines, &id).await.0, 404);
    assert_eq!(send(api.request(Method::GET, b, &path)).await.0, 404);

    // Made an editor: Camille lays it out, renames it and shares it on.
    let (status, promoted) = write(
        &api,
        a,
        &lucas,
        Method::PUT,
        &share_path,
        &shared,
        Some(json!({"role": "editor"})),
    )
    .await;
    assert_eq!(status, 200, "{promoted}");
    assert_eq!(promoted["shares"][0]["role"], "editor");
    let (_, seen) = read_as(&api, a, &camille, &id).await;
    assert_eq!(rights(&seen), r("editor", true, true, false));
    let ids = gadget_ids(&seen);
    let (status, laid_out) = write(
        &api,
        a,
        &camille,
        Method::PUT,
        &path,
        &seen,
        Some(json!({"name": "Platform cockpit", "gadgets": [
            {"id": ids[1], "width": 4, "height": 1},
            {"id": ids[0], "width": 2, "height": 2}
        ]})),
    )
    .await;
    assert_eq!(status, 200, "{laid_out}");
    let (status, for_owner) = read_as(&api, a, &lucas, &id).await;
    assert_eq!(status, 200);
    assert_eq!(for_owner["name"], "Platform cockpit", "saved for everyone");
    assert_eq!(gadget_ids(&for_owner), [ids[1], ids[0]]);
    assert_eq!(for_owner["version"], laid_out["version"]);
    let (status, more) = add(&api, a, &camille, &laid_out, json!({"kind": "my_tickets"})).await;
    assert_eq!(status, 201, "{more}");
    let (status, on) = share(
        &api,
        a,
        &camille,
        &more,
        json!({"target": "organization", "role": "viewer"}),
    )
    .await;
    assert_eq!(status, 201, "{on}");
    assert_eq!(
        listed(&api, a, &ines).await,
        [("Platform cockpit".to_owned(), "viewer".to_owned())]
    );
    // An editor does not delete it.
    let (status, problem) = write(&api, a, &camille, Method::DELETE, &path, &on, None).await;
    assert_eq!(status, 403, "{problem}");
    // A stale ETag is refused, as for any write.
    let (status, _) = share(
        &api,
        a,
        &lucas,
        &more,
        json!({"target": "member", "targetId": ines_id, "role": "editor"}),
    )
    .await;
    assert_eq!(status, 412);

    // Refused shares say which field.
    let unknown = Uuid::from_u128(42);
    for (body, errors) in [
        (
            json!({"target": "everyone", "role": "owner"}),
            json!([{"field": "target", "code": "not_allowed"}, {"field": "role", "code": "not_allowed"}]),
        ),
        (
            json!({"target": "group", "role": "viewer"}),
            json!([{"field": "targetId", "code": "required"}]),
        ),
        (
            json!({"target": "organization", "targetId": unknown, "role": "viewer"}),
            json!([{"field": "targetId", "code": "not_allowed"}]),
        ),
        (
            json!({"target": "member", "targetId": owner, "role": "editor"}),
            json!([{"field": "targetId", "code": "owner"}]),
        ),
        (
            json!({"target": "group", "targetId": unknown, "role": "viewer"}),
            json!([{"field": "targetId", "code": "not_found"}]),
        ),
        (
            json!({"target": "team", "targetId": unknown, "role": "viewer"}),
            json!([{"field": "targetId", "code": "not_found"}]),
        ),
        (
            json!({"target": "member", "targetId": unknown, "role": "viewer"}),
            json!([{"field": "targetId", "code": "not_found"}]),
        ),
        (
            json!({"target": "organization", "role": "editor"}),
            json!([{"field": "target", "code": "duplicate"}]),
        ),
        (
            json!({"target": "member", "targetId": camille_id, "role": "viewer"}),
            json!([{"field": "target", "code": "duplicate"}]),
        ),
    ] {
        let (status, problem) = share(&api, a, &lucas, &on, body.clone()).await;
        assert_eq!(status, 400, "{body}: {problem}");
        assert_eq!(problem["errors"], errors, "{body}");
    }
    let (status, problem) = write(
        &api,
        a,
        &lucas,
        Method::PUT,
        &share_path,
        &on,
        Some(json!({"role": "admin"})),
    )
    .await;
    assert_eq!(
        (status, problem["errors"].clone()),
        (400, json!([{"field": "role", "code": "not_allowed"}]))
    );
    let missing = format!("{path}/shares/{unknown}");
    let (status, _) = write(&api, a, &lucas, Method::DELETE, &missing, &on, None).await;
    assert_eq!(status, 404);
    // Nothing above changed it.
    let (_, kept) = read_as(&api, a, &lucas, &id).await;
    assert_eq!(kept["version"], on["version"]);

    // Another tenant cannot share it, nor read its candidates' names.
    let (status, _) = send(
        api.request(Method::POST, b, &format!("{path}/shares"))
            .header("if-match", "*")
            .json(&json!({"target": "organization", "role": "viewer"})),
    )
    .await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn groups_teams_and_the_organization_share_with_the_strongest_role_until_revoked() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let (_, lucas) = member(&db, &api, a).await;
    let (ines_id, ines) = member(&db, &api, a).await;
    let (nathan_id, nathan) = member(&db, &api, a).await;
    let (_, paul) = member(&db, &api, a).await;
    let group = created(
        &api,
        a,
        "/api/v1/tenant/groups",
        json!({"name": "Steering committee"}),
    )
    .await;
    let group_id = id_of(&group).to_owned();
    let (status, _) = send(admin(
        &api,
        a,
        Method::PUT,
        &format!("/api/v1/tenant/groups/{group_id}/members/{ines_id}"),
    ))
    .await;
    assert_eq!(status, 204);
    let team = platform_team(&api, a).await;
    let resource = created(
        &api,
        a,
        "/api/v1/resources",
        json!({"kind": "person", "displayName": "Nathan Roux", "accountId": nathan_id}),
    )
    .await;
    let (status, _) = send(admin(
        &api,
        a,
        Method::PUT,
        &format!("/api/v1/teams/{team}/members/{}", id_of(&resource)),
    ))
    .await;
    assert!(status == 200 || status == 204, "{status}");

    // Candidates: members, then groups, then teams, by name.
    let (status, found) = send(by(
        &api,
        a,
        &paul,
        Method::GET,
        "/api/v1/dashboards/share-candidates?search=PLAT",
    ))
    .await;
    assert_eq!(status, 200, "{found}");
    assert_eq!(
        found,
        json!([{"target": "team", "id": team, "name": "Plateforme"}])
    );
    let (_, found) = send(
        by(
            &api,
            a,
            &paul,
            Method::GET,
            "/api/v1/dashboards/share-candidates?search=steer",
        )
        .header("accept-language", "en"),
    )
    .await;
    assert_eq!(
        found,
        json!([{"target": "group", "id": group_id, "name": "Steering committee"}])
    );
    let (_, all) = send(by(
        &api,
        a,
        &paul,
        Method::GET,
        "/api/v1/dashboards/share-candidates?limit=50",
    ))
    .await;
    let targets: Vec<&str> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["target"].as_str().unwrap())
        .collect();
    assert!(targets.iter().filter(|t| **t == "member").count() >= 4, "{all}");
    assert_eq!(targets.last(), Some(&"team"), "{all}");
    let (status, _) = send(by(
        &api,
        a,
        &paul,
        Method::GET,
        "/api/v1/dashboards/share-candidates?limit=51",
    ))
    .await;
    assert_eq!(status, 400);

    let board = create(&api, a, &lucas, "Release cockpit").await;
    let id = id_of(&board).to_owned();
    let path = format!("/api/v1/dashboards/{id}");
    let (status, board) = share(
        &api,
        a,
        &lucas,
        &board,
        json!({"target": "group", "targetId": group_id, "role": "viewer"}),
    )
    .await;
    assert_eq!(status, 201, "{board}");
    let (status, board) = share(
        &api,
        a,
        &lucas,
        &board,
        json!({"target": "team", "targetId": team, "role": "editor"}),
    )
    .await;
    assert_eq!(status, 201, "{board}");
    assert_eq!(
        listed(&api, a, &ines).await,
        [("Release cockpit".to_owned(), "viewer".to_owned())],
        "through the group"
    );
    assert_eq!(
        listed(&api, a, &nathan).await,
        [("Release cockpit".to_owned(), "editor".to_owned())],
        "through the team"
    );
    assert!(listed(&api, a, &paul).await.is_empty());
    // The team's name in the reader's language.
    let (_, in_english) = send(by(&api, a, &ines, Method::GET, &path).header("accept-language", "en")).await;
    assert_eq!(share_of(&in_english, &json!(team))["name"], "Platform");
    assert_eq!(
        share_of(&in_english, &json!(group_id))["name"],
        "Steering committee"
    );

    // The whole organization; Inès also directly, as editor: the strongest wins.
    let (_, board) = share(
        &api,
        a,
        &lucas,
        &board,
        json!({"target": "organization", "role": "viewer"}),
    )
    .await;
    let (status, board) = share(
        &api,
        a,
        &lucas,
        &board,
        json!({"target": "member", "targetId": ines_id, "role": "editor"}),
    )
    .await;
    assert_eq!(status, 201, "{board}");
    let order: Vec<&str> = board["shares"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["target"].as_str().unwrap())
        .collect();
    assert_eq!(order, ["organization", "team", "group", "member"]);
    assert_eq!(share_of(&board, &Value::Null)["name"], Value::Null);
    assert_eq!(
        listed(&api, a, &paul).await,
        [("Release cockpit".to_owned(), "viewer".to_owned())]
    );
    assert_eq!(
        rights(&read_as(&api, a, &ines, &id).await.1),
        r("editor", true, true, false)
    );

    // Each change is signalled to the browsers, naming the dashboard only.
    let signals: Vec<Value> = infra::sqlx::query_scalar(
        "SELECT payload -> 'signals' -> 0 FROM job WHERE kind = 'events.publish' \
         AND payload -> 'signals' -> 0 ->> 'dashboardId' = $1 ORDER BY created_at, id",
    )
    .bind(&id)
    .fetch_all(&db.owner_pool)
    .await
    .unwrap();
    assert_eq!(signals.len(), 4, "{signals:?}");
    assert_eq!(signals[0]["topic"], "dashboard");
    assert_eq!(signals[0]["kind"], "dashboard.shared");
    assert_eq!(signals[0]["actorId"], Value::Null);

    // Revoked: the organization's share goes, Paul no longer sees it.
    let org_share = share_of(&board, &Value::Null)["id"].as_str().unwrap().to_owned();
    let (status, board) = write(
        &api,
        a,
        &lucas,
        Method::DELETE,
        &format!("{path}/shares/{org_share}"),
        &board,
        None,
    )
    .await;
    assert_eq!(status, 200, "{board}");
    assert!(listed(&api, a, &paul).await.is_empty());
    assert_eq!(read_as(&api, a, &paul, &id).await.0, 404);
    // Inès loses her direct share: still a viewer through the group.
    let direct = share_of(&board, &json!(ines_id))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (_, board) = write(
        &api,
        a,
        &lucas,
        Method::DELETE,
        &format!("{path}/shares/{direct}"),
        &board,
        None,
    )
    .await;
    assert_eq!(
        rights(&read_as(&api, a, &ines, &id).await.1),
        r("viewer", false, false, false)
    );
    // Out of the group: gone.
    let (status, _) = send(admin(
        &api,
        a,
        Method::DELETE,
        &format!("/api/v1/tenant/groups/{group_id}/members/{ines_id}"),
    ))
    .await;
    assert_eq!(status, 204);
    assert_eq!(read_as(&api, a, &ines, &id).await.0, 404);
    // An editor revoking the share that gives them access gets 204.
    let team_share = share_of(&board, &json!(team))["id"].as_str().unwrap().to_owned();
    let (status, _) = write(
        &api,
        a,
        &nathan,
        Method::DELETE,
        &format!("{path}/shares/{team_share}"),
        &board,
        None,
    )
    .await;
    assert_eq!(status, 204);
    assert_eq!(read_as(&api, a, &nathan, &id).await.0, 404);
    let (_, kept) = read_as(&api, a, &lucas, &id).await;
    assert_eq!(kept["shares"].as_array().unwrap().len(), 1, "the group's share");
}

#[tokio::test]
async fn gadgets_of_a_shared_dashboard_show_what_the_reader_may_see() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let (lucas_id, lucas) = member(&db, &api, a).await;
    let (camille_id, camille) = member(&db, &api, a).await;
    let program = node(
        &api,
        a,
        json!({"type": "project", "name": "Platform", "key": "PLAT"}),
    )
    .await;
    let sprints = agile_board(&api, a, &program, "Platform sprints", "scrum").await;
    let (status, filter) = send(
        by(&api, a, &lucas, Method::POST, "/api/v1/saved-filters")
            .json(&json!({"name": "My incidents", "icon": "bug_report", "query": "type = bug"})),
    )
    .await;
    assert_eq!(status, 201, "{filter}");
    let board = create(&api, a, &lucas, "Platform").await;
    let (_, board) = add(
        &api,
        a,
        &lucas,
        &board,
        json!({"kind": "counter", "settings": {"filterId": filter["id"]}}),
    )
    .await;
    // Lucas sees the board: granted on the project.
    grant_reader(&api, a, &program, lucas_id).await;
    let (status, board) = add(
        &api,
        a,
        &lucas,
        &board,
        json!({"kind": "burndown", "settings": {"boardId": sprints}}),
    )
    .await;
    assert_eq!(status, 201, "{board}");
    let (status, board) = share(
        &api,
        a,
        &lucas,
        &board,
        json!({"target": "member", "targetId": camille_id, "role": "viewer"}),
    )
    .await;
    assert_eq!(status, 201, "{board}");
    let (owner_view, reader_view) = (
        &board["gadgets"],
        &read_as(&api, a, &camille, id_of(&board)).await.1["gadgets"],
    );
    assert_eq!(
        (
            &owner_view[0]["filter"]["name"],
            &owner_view[0]["filterUnavailable"],
            &owner_view[0]["query"]
        ),
        (&json!("My incidents"), &json!(false), &json!("type = bug"))
    );
    assert_eq!(
        (
            &reader_view[0]["filter"],
            &reader_view[0]["filterUnavailable"],
            &reader_view[0]["query"]
        ),
        (&Value::Null, &json!(true), &Value::Null),
        "Lucas's private filter is not Camille's"
    );
    assert_eq!(
        (
            &owner_view[1]["board"]["name"],
            &owner_view[1]["boardUnavailable"]
        ),
        (&json!("Platform sprints"), &json!(false))
    );
    assert_eq!(
        (&reader_view[1]["board"], &reader_view[1]["boardUnavailable"]),
        (&Value::Null, &json!(true)),
        "a board on a project Camille does not see"
    );
    // Once granted the project, she sees the burndown's board.
    grant_reader(&api, a, &program, camille_id).await;
    let (_, now) = read_as(&api, a, &camille, id_of(&board)).await;
    assert_eq!(now["gadgets"][1]["board"]["name"], "Platform sprints");
}

#[tokio::test]
async fn shared_dashboards_outlive_their_owner_and_a_tenant_admin_may_delete_them() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let (owner, lucas) = member(&db, &api, a).await;
    let (camille_id, camille) = member(&db, &api, a).await;
    let private = create(&api, a, &lucas, "Private").await;
    let board = create(&api, a, &lucas, "Shared").await;
    let (_, board) = share(
        &api,
        a,
        &lucas,
        &board,
        json!({"target": "member", "targetId": camille_id, "role": "editor"}),
    )
    .await;
    let (_, board) = share(
        &api,
        a,
        &lucas,
        &board,
        json!({"target": "organization", "role": "viewer"}),
    )
    .await;
    // A tenant admin who sees it (through the organization) may delete it,
    // not another's private one.
    let (_, as_admin) =
        send(api.request(Method::GET, a, &format!("/api/v1/dashboards/{}", id_of(&board)))).await;
    assert_eq!(rights(&as_admin), r("viewer", false, false, true));
    assert_eq!(
        send(api.request(Method::GET, a, &format!("/api/v1/dashboards/{}", id_of(&private))))
            .await
            .0,
        404
    );

    // Lucas leaves: his private dashboard goes, the shared one stays.
    let (status, _) = send(
        api.request(Method::DELETE, a, &format!("/api/v1/tenant/members/{owner}"))
            .header("if-match", "*"),
    )
    .await;
    assert_eq!(status, 204);
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let names: Vec<String> = infra::sqlx::query_scalar("SELECT name FROM dashboard ORDER BY name")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(names, ["Shared"]);
    let (status, kept) = read_as(&api, a, &camille, id_of(&board)).await;
    assert_eq!(status, 200, "{kept}");
    assert_eq!(
        kept["owner"]["accountId"],
        json!(owner),
        "shown under his former name"
    );
    assert_eq!(rights(&kept), r("editor", true, true, false));
    // Camille keeps editing it.
    let (status, renamed) = write(
        &api,
        a,
        &camille,
        Method::PUT,
        &format!("/api/v1/dashboards/{}", id_of(&kept)),
        &kept,
        Some(json!({"name": "Shared, kept", "gadgets": []})),
    )
    .await;
    assert_eq!(status, 200, "{renamed}");
    let signal: Value = infra::sqlx::query_scalar(
        "SELECT payload -> 'signals' -> 0 FROM job WHERE kind = 'events.publish' \
         AND payload -> 'signals' -> 0 ->> 'dashboardId' = $1 ORDER BY created_at DESC, id DESC LIMIT 1",
    )
    .bind(id_of(&kept))
    .fetch_one(&db.owner_pool)
    .await
    .unwrap();
    assert_eq!(signal["kind"], "dashboard.renamed");
    // The admin deletes it.
    let (status, _) = send(
        api.request(Method::DELETE, a, &format!("/api/v1/dashboards/{}", id_of(&kept)))
            .header("if-match", "*"),
    )
    .await;
    assert_eq!(status, 204);
    assert_eq!(read_as(&api, a, &camille, id_of(&kept)).await.0, 404);
}
