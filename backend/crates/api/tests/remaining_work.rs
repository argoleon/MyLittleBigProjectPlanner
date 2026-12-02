//! Integration tests of remaining work (L10-US02) on real PostgreSQL and
//! Valkey: re-estimated alone or while logging time in one transaction,
//! lowered by the time logged when left out, kept in the ticket's history
//! and its outbox, read by the hours burndown on its day; refused below zero
//! or both ways at once; who re-estimates (`log_time` or `edit`), archived
//! projects, tenant isolation.

#![allow(clippy::unwrap_used)]

mod common;

use common::{TestApi, json, multi};
use infra::accounts::TenantRole;
use infra::uuid::Uuid;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};
use time::Date;

async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
    json(request.send().await.unwrap()).await
}

fn admin(api: &TestApi, tenant: &SeedTenant, method: Method, path: &str) -> reqwest::RequestBuilder {
    api.request(method, tenant, path).header("accept-language", "en")
}

async fn ok(request: reqwest::RequestBuilder, expected: u16) -> Value {
    let (status, body) = send(request).await;
    assert_eq!(status, expected, "{body}");
    body
}

/// The status and the first field error of a refused request, or its code.
async fn refused(request: reqwest::RequestBuilder) -> (u16, String) {
    let (status, body) = send(request).await;
    let what = body["errors"][0]
        .as_object()
        .map(|e| format!("{} {}", e["field"].as_str().unwrap(), e["code"].as_str().unwrap()))
        .unwrap_or_else(|| body["code"].as_str().unwrap_or_default().to_owned());
    (status, what)
}

/// The project PLAT with the stories of `summaries`; its id.
async fn plat(api: &TestApi, t: &SeedTenant, summaries: &[&str]) -> String {
    let node = ok(
        admin(api, t, Method::POST, "/api/v1/nodes")
            .json(&json!({"type": "project", "name": "Identity platform", "key": "PLAT"})),
        201,
    )
    .await;
    let form = ok(
        admin(api, t, Method::GET, "/api/v1/projects/PLAT/issue-form"),
        200,
    )
    .await;
    let story = form["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["key"] == "story")
        .unwrap()["id"]
        .clone();
    for summary in summaries {
        ok(
            admin(api, t, Method::POST, "/api/v1/projects/PLAT/issues")
                .json(&json!({"typeId": story, "summary": summary})),
            201,
        )
        .await;
    }
    node["id"].as_str().unwrap().to_owned()
}

/// The remaining work of `key` in minutes, as its Time spent tab reads it.
async fn remaining(api: &TestApi, t: &SeedTenant, key: &str) -> Value {
    ok(
        admin(api, t, Method::GET, &format!("/api/v1/issues/{key}/time-entries")),
        200,
    )
    .await["remainingMinutes"]
        .clone()
}

/// The value of the field `remaining` on the ticket `key`, in hours.
async fn field(api: &TestApi, t: &SeedTenant, key: &str) -> Value {
    let issue = ok(admin(api, t, Method::GET, &format!("/api/v1/issues/{key}")), 200).await;
    issue["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["key"] == "remaining")
        .map_or(Value::Null, |f| f["value"].clone())
}

fn set(api: &TestApi, t: &SeedTenant, key: &str, body: &Value) -> reqwest::RequestBuilder {
    admin(api, t, Method::PUT, &format!("/api/v1/issues/{key}/remaining")).json(body)
}

fn log(api: &TestApi, t: &SeedTenant, key: &str, body: &Value) -> reqwest::RequestBuilder {
    admin(
        api,
        t,
        Method::POST,
        &format!("/api/v1/issues/{key}/time-entries"),
    )
    .json(body)
}

#[tokio::test]
async fn logging_time_re_estimates_the_remaining_work_or_lowers_it() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    plat(&api, t, &["Migrate to OIDC", "Directory scoping"]).await;

    // Not estimated: nothing suggested, nothing lowered.
    assert_eq!(remaining(&api, t, "PLAT-1").await, Value::Null);
    ok(
        log(
            &api,
            t,
            "PLAT-2",
            &json!({"workDate": "2026-11-05", "duration": "1h"}),
        ),
        201,
    )
    .await;
    assert_eq!(remaining(&api, t, "PLAT-2").await, Value::Null);

    // 10 h left, set alone: its ETag is the ticket's version.
    let response = set(&api, t, "PLAT-1", &json!({"remaining": "10h"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let etag = response.headers()["etag"].to_str().unwrap().to_owned();
    let (_, body) = json(response).await;
    assert_eq!(body["remainingMinutes"], 600);
    assert_eq!(etag, format!("\"{}\"", body["version"]));
    assert_eq!(field(&api, t, "PLAT-1").await, json!(10.0));

    // 3 h logged, 4 h left given: both in one go.
    ok(
        log(
            &api,
            t,
            "PLAT-1",
            &json!({"workDate": "2026-11-06", "duration": "3h", "remaining": "4h"}),
        ),
        201,
    )
    .await;
    assert_eq!(remaining(&api, t, "PLAT-1").await, 240);
    assert_eq!(field(&api, t, "PLAT-1").await, json!(4.0));

    // Left out: lowered by the time logged, never below zero.
    ok(
        log(
            &api,
            t,
            "PLAT-1",
            &json!({"workDate": "2026-11-09", "minutes": 90}),
        ),
        201,
    )
    .await;
    assert_eq!(remaining(&api, t, "PLAT-1").await, 150);
    ok(
        log(
            &api,
            t,
            "PLAT-1",
            &json!({"workDate": "2026-11-10", "duration": "5h"}),
        ),
        201,
    )
    .await;
    assert_eq!(remaining(&api, t, "PLAT-1").await, 0);

    // Changing an entry with a remaining work sets it too; without, it stays.
    let entry = ok(
        admin(&api, t, Method::GET, "/api/v1/issues/PLAT-1/time-entries"),
        200,
    )
    .await["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = format!("/api/v1/time-entries/{entry}");
    ok(
        admin(&api, t, Method::PUT, &path)
            .header("if-match", "\"1\"")
            .json(&json!({"workDate": "2026-11-10", "duration": "4h", "remainingMinutes": 30})),
        200,
    )
    .await;
    assert_eq!(remaining(&api, t, "PLAT-1").await, 30);
    ok(
        admin(&api, t, Method::PUT, &path)
            .header("if-match", "\"2\"")
            .json(&json!({"workDate": "2026-11-10", "duration": "3h"})),
        200,
    )
    .await;
    assert_eq!(remaining(&api, t, "PLAT-1").await, 30);

    // Cleared.
    ok(set(&api, t, "PLAT-1", &json!({"remaining": ""})), 200).await;
    assert_eq!(remaining(&api, t, "PLAT-1").await, Value::Null);

    // Each change is in the history, as the field, and in the outbox.
    let activity = ok(
        admin(&api, t, Method::GET, "/api/v1/issues/PLAT-1/activity?limit=50"),
        200,
    )
    .await;
    let changes: Vec<(Value, Value)> = activity["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["action"] == "updated" && e["fieldLabel"] == "Remaining work")
        .map(|e| (e["old"]["text"].clone(), e["new"]["text"].clone()))
        .collect();
    assert_eq!(changes.len(), 6, "{changes:?}");
    assert_eq!(changes[0].1, Value::Null, "newest first: cleared");
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    let updates: i64 = infra::sqlx::query_scalar(
        "SELECT count(*) FROM outbox_event WHERE kind = 'issue.updated' AND payload->>'key' = 'PLAT-1'",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(updates, 6);
}

#[tokio::test]
async fn remaining_work_is_refused_below_zero_both_ways_or_when_logging_fails() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    plat(&api, t, &["Migrate to OIDC"]).await;
    ok(set(&api, t, "PLAT-1", &json!({"remaining": "10h"})), 200).await;

    for (body, expected) in [
        (json!({"remaining": "-1h"}), "remaining invalid"),
        (json!({"remainingMinutes": -30}), "remainingMinutes out_of_range"),
        (json!({"remaining": "soon"}), "remaining invalid"),
        (
            json!({"remaining": "1h", "remainingMinutes": 60}),
            "remainingMinutes not_allowed",
        ),
        (json!({}), "remaining required"),
    ] {
        assert_eq!(
            refused(set(&api, t, "PLAT-1", &body)).await,
            (400, expected.to_owned()),
            "{body}"
        );
    }
    // A refused remaining work logs no time; a refused entry sets no remaining work.
    assert_eq!(
        refused(log(
            &api,
            t,
            "PLAT-1",
            &json!({"workDate": "2026-11-06", "duration": "1h", "remaining": "-2"})
        ))
        .await,
        (400, "remaining invalid".to_owned())
    );
    assert_eq!(
        refused(log(
            &api,
            t,
            "PLAT-1",
            &json!({"workDate": "2026-11-06", "duration": "25h", "remaining": "2h"})
        ))
        .await,
        (400, "duration out_of_range".to_owned())
    );
    let listed = ok(
        admin(&api, t, Method::GET, "/api/v1/issues/PLAT-1/time-entries"),
        200,
    )
    .await;
    assert_eq!(
        (&listed["totalMinutes"], &listed["remainingMinutes"]),
        (&json!(0), &json!(600))
    );
}

#[tokio::test]
async fn those_who_log_time_or_edit_re_estimate_in_their_tenant() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let project = plat(&api, t, &["Migrate to OIDC"]).await;
    let timekeeper = role(&api, t, "Time keeper", json!(["view", "log_time"])).await;
    let editor = role(&api, t, "Editor", json!(["view", "edit"])).await;
    let reader = role(&api, t, "Viewer", json!(["view"])).await;
    let mut sessions = Vec::new();
    for role in [&timekeeper, &editor, &reader] {
        let account = db.add_member(t, TenantRole::Member).await.account_id;
        ok(
            admin(&api, t, Method::POST, &format!("/api/v1/nodes/{project}/grants"))
                .json(&json!({"roleId": role, "accountId": account})),
            201,
        )
        .await;
        sessions.push(session(&api, t, account).await);
    }
    let as_member = |(cookie, csrf): &(String, String), method: Method, path: &str| {
        api.anonymous(method, t, path)
            .header("cookie", cookie)
            .header("x-csrf-token", csrf)
    };
    let path = "/api/v1/issues/PLAT-1/remaining";
    for (session, minutes) in [(&sessions[0], 300), (&sessions[1], 240)] {
        let read = ok(
            as_member(session, Method::GET, "/api/v1/issues/PLAT-1/time-entries"),
            200,
        )
        .await;
        assert_eq!(read["canEstimate"], true);
        ok(
            as_member(session, Method::PUT, path).json(&json!({"remainingMinutes": minutes})),
            200,
        )
        .await;
    }
    let read = ok(
        as_member(&sessions[2], Method::GET, "/api/v1/issues/PLAT-1/time-entries"),
        200,
    )
    .await;
    assert_eq!(
        (&read["canEstimate"], &read["remainingMinutes"]),
        (&json!(false), &json!(240))
    );
    assert_eq!(
        refused(as_member(&sessions[2], Method::PUT, path).json(&json!({"remaining": "1h"}))).await,
        (403, "permission.denied".to_owned())
    );

    // Another tenant never reaches it.
    assert_eq!(
        refused(set(&api, &db.tenant_b, "PLAT-1", &json!({"remaining": "1h"}))).await,
        (404, "not_found".to_owned())
    );

    // An archived project is no longer re-estimated.
    ok(
        admin(
            &api,
            t,
            Method::PUT,
            &format!("/api/v1/nodes/{project}/archiving"),
        )
        .header("if-match", "*")
        .json(&json!({"archived": true})),
        200,
    )
    .await;
    assert_eq!(
        refused(set(&api, t, "PLAT-1", &json!({"remaining": "1h"}))).await,
        (409, "node.archived".to_owned())
    );
    let read = ok(
        admin(&api, t, Method::GET, "/api/v1/issues/PLAT-1/time-entries"),
        200,
    )
    .await;
    assert_eq!(read["canEstimate"], false);
}

#[tokio::test]
async fn the_hours_burndown_reads_the_remaining_work_on_its_day() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let project = plat(&api, t, &["Migrate to OIDC", "Directory scoping"]).await;
    ok(set(&api, t, "PLAT-1", &json!({"remaining": "10h"})), 200).await;
    ok(set(&api, t, "PLAT-2", &json!({"remaining": "6h"})), 200).await;
    let board = ok(
        admin(&api, t, Method::POST, "/api/v1/boards").json(&json!({
            "nodeId": project, "name": "Platform Scrum", "kind": "scrum", "estimation": "hours",
            "filter": "project = PLAT", "columns": [{"name": "To do", "statuses": ["todo"]}], "quickFilters": []
        })),
        201,
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let sprint = ok(
        admin(&api, t, Method::POST, &format!("/api/v1/boards/{board}/sprints")).json(&json!({})),
        201,
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for key in ["PLAT-1", "PLAT-2"] {
        let issue = ok(admin(&api, t, Method::GET, &format!("/api/v1/issues/{key}")), 200).await;
        ok(
            admin(
                &api,
                t,
                Method::POST,
                &format!("/api/v1/boards/{board}/backlog/moves"),
            )
            .json(&json!({"issueId": issue["id"], "sprintId": sprint})),
            204,
        )
        .await;
    }
    let today: Date =
        infra::sqlx::query_scalar("SELECT (now() AT TIME ZONE time_zone)::date FROM tenant WHERE id = $1")
            .bind(t.id)
            .fetch_one(&db.owner_pool)
            .await
            .unwrap();
    let end = today.checked_add(time::Duration::days(13)).unwrap();
    ok(
        admin(&api, t, Method::POST, &format!("/api/v1/sprints/{sprint}/start"))
            .header("if-match", "*")
            .json(&json!({"startDate": today.to_string(), "endDate": end.to_string()})),
        200,
    )
    .await;

    // 3 h logged on PLAT-1, 7 h left as suggested; PLAT-2 re-estimated to 8 h.
    ok(
        log(
            &api,
            t,
            "PLAT-1",
            &json!({"workDate": today.to_string(), "duration": "3h", "remaining": "7h"}),
        ),
        201,
    )
    .await;
    ok(set(&api, t, "PLAT-2", &json!({"remaining": "8h"})), 200).await;

    let burndown = ok(
        admin(
            &api,
            t,
            Method::GET,
            &format!("/api/v1/sprints/{sprint}/burndown"),
        ),
        200,
    )
    .await;
    assert_eq!(burndown["start"], json!(16.0));
    let first = &burndown["days"][0];
    assert_eq!(first["date"], json!(today.to_string()));
    assert_eq!(first["remaining"], json!(15.0), "{first}");
}

/// A role of `t` labelled `label` with `permissions`; its id.
async fn role(api: &TestApi, t: &SeedTenant, label: &str, permissions: Value) -> String {
    ok(
        admin(api, t, Method::POST, "/api/v1/tenant/roles")
            .json(&json!({"labelTranslations": {"en": label}, "permissions": permissions})),
        201,
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A session of `account` in `t`: its cookie and CSRF token.
async fn session(api: &TestApi, t: &SeedTenant, account: Uuid) -> (String, String) {
    let settings = common::session_settings();
    let opened = infra::sessions::SessionStore::new(
        api.valkey.clone(),
        api.key_prefix.clone(),
        infra::sessions::SessionLifetime {
            idle: settings.idle,
            max_age: settings.max_age,
        },
    )
    .create(account, t.id)
    .await
    .unwrap();
    (
        format!("mlbpp_session={}", opened.token),
        opened.session.csrf_token,
    )
}
