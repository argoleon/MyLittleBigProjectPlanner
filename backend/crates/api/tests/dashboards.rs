//! Integration tests of dashboards (L14-US01) on real PostgreSQL and
//! Valkey: creating and listing them, the dashboard opened first, gadgets
//! added, laid out, changed and removed, versions and stale writes, limits,
//! invalid input, the owner's privacy and tenant isolation; the gadgets fed
//! by a query (L14-US02), their settings checked and the saved filter they
//! follow.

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
    assert_eq!(empty, json!({"items": [], "openingId": null}));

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
            "canEdit": true,
            "canDelete": true,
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
            "filterUnavailable": false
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
        (json!({"kind": "burndown"}), "kind", "not_allowed"),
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
