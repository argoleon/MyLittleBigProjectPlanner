//! Integration tests of dashboards (L14-US01) on real PostgreSQL and
//! Valkey: creating and listing them, the dashboard opened first, gadgets
//! added, laid out, changed and removed, versions and stale writes, limits,
//! invalid input, the owner's privacy and tenant isolation; the gadgets fed
//! by a query (L14-US02), their settings checked and the saved filter they
//! follow; the burndown and workload mini-heatmap gadgets (L14-US03), the
//! board or team they name, what the reader may see of them, and busy time
//! for confidential load.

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
