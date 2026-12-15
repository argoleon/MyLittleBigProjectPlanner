//! Integration tests of the API conventions (L15-US07, specification §15)
//! on real PostgreSQL and Valkey: `?fields=` on every JSON `GET` of the
//! contract, kept with the cursor, the ETag and the other parameters; the
//! creations made idempotent and the deletions made conditional by this
//! story. Their presence on every operation is checked on the contract
//! (`openapi::tests::every_operation_follows_the_conventions_or_says_why_not`).

#![allow(clippy::unwrap_used)]

mod common;

use common::{TestApi, json, multi};
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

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

/// The project PLAT with two stories, a comment and a time entry on PLAT-1.
async fn seed(api: &TestApi, t: &SeedTenant) -> String {
    let node = ok(
        admin(api, t, Method::POST, "/api/v1/nodes")
            .json(&json!({"type": "project", "name": "Platform", "key": "PLAT"})),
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
    for summary in ["Sign-in audit", "Session expiry"] {
        ok(
            admin(api, t, Method::POST, "/api/v1/projects/PLAT/issues")
                .json(&json!({"typeId": story, "summary": summary})),
            201,
        )
        .await;
    }
    node["id"].as_str().unwrap().to_owned()
}

fn said(text: &str) -> Value {
    json!({"content": {"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": text}]}]}})
}

/// The objects of a response where `?fields=` applies: the response, each
/// element of an array, or each element of a page's `items`.
fn selected_objects(body: &Value) -> Vec<&serde_json::Map<String, Value>> {
    match body {
        Value::Array(items) => items.iter().filter_map(Value::as_object).collect(),
        Value::Object(map) => match map.get("items") {
            Some(Value::Array(items)) => items.iter().filter_map(Value::as_object).collect(),
            _ => vec![map],
        },
        _ => Vec::new(),
    }
}

/// Every `GET` of the contract without path parameters that documents the
/// generic `fields`: an unknown name is refused before anything runs, and a
/// name the answer holds leaves only that field, wherever the resources are.
#[tokio::test]
async fn every_get_selects_the_fields_asked_for() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    seed(&api, t).await;
    ok(
        admin(&api, t, Method::POST, "/api/v1/issues/PLAT-1/comments").json(&said("Checked")),
        201,
    )
    .await;

    let contract = serde_json::to_value(api::openapi::contract()).unwrap();
    let mut selected = Vec::new();
    for (path, item) in contract["paths"].as_object().unwrap() {
        let operation = &item["get"];
        let documents_fields = operation["parameters"]
            .as_array()
            .is_some_and(|ps| ps.iter().any(|p| p["in"] == "query" && p["name"] == "fields"));
        if !documents_fields || path.contains('{') || path.starts_with("/api/v1/portal/") {
            continue;
        }
        let (status, problem) =
            send(admin(&api, t, Method::GET, &format!("{path}?fields=noSuchField"))).await;
        assert_eq!(
            (status, &problem["code"]),
            (400, &json!("invalid_query")),
            "GET {path}: {problem}"
        );
        assert_eq!(problem["errors"][0]["field"], "fields.noSuchField", "GET {path}");

        let (status, whole) = send(admin(&api, t, Method::GET, path)).await;
        if status != 200 {
            // Needs parameters of its own (`from`, `to`…): the refusal above
            // already went through the layer.
            continue;
        }
        let Some(name) = selected_objects(&whole)
            .iter()
            .find_map(|object| object.keys().next().cloned())
        else {
            continue;
        };
        let (status, narrow) = send(admin(&api, t, Method::GET, &format!("{path}?fields={name}"))).await;
        assert_eq!(status, 200, "GET {path}?fields={name}: {narrow}");
        let objects = selected_objects(&narrow);
        assert_eq!(objects.len(), selected_objects(&whole).len(), "GET {path}");
        for object in objects {
            assert!(
                object.keys().all(|key| *key == name),
                "GET {path}?fields={name} kept {:?}",
                object.keys().collect::<Vec<_>>()
            );
        }
        selected.push(path.clone());
    }
    // A broad sample of the contract went through, pages and arrays included.
    for expected in [
        "/api/v1/me",
        "/api/v1/tenant/members",
        "/api/v1/calendars",
        "/api/v1/nodes",
    ] {
        assert!(
            selected.iter().any(|p| p == expected),
            "{expected} not checked: {selected:?}"
        );
    }
    assert!(selected.len() >= 25, "only {} operations checked", selected.len());
}

#[tokio::test]
async fn fields_keep_the_cursor_the_etag_and_the_other_parameters() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let project = seed(&api, t).await;
    ok(
        admin(&api, t, Method::POST, "/api/v1/nodes")
            .json(&json!({"type": "project", "name": "CRM", "key": "CRM"})),
        201,
    )
    .await;

    // A page: each item narrowed, the cursor kept and followed with the
    // other parameters.
    let first = ok(
        admin(
            &api,
            t,
            Method::GET,
            "/api/v1/nodes?type=project&limit=1&fields=key,name",
        ),
        200,
    )
    .await;
    assert_eq!(first["items"].as_array().unwrap().len(), 1);
    assert_eq!(first["items"][0].as_object().unwrap().len(), 2, "{first}");
    let cursor = first["nextCursor"].as_str().unwrap();
    let next = ok(
        admin(
            &api,
            t,
            Method::GET,
            &format!("/api/v1/nodes?type=project&limit=1&fields=key&cursor={cursor}"),
        ),
        200,
    )
    .await;
    assert_eq!(next["items"][0].as_object().unwrap().len(), 1, "{next}");
    assert_ne!(next["items"][0]["key"], first["items"][0]["key"]);

    // A resource: same ETag with or without a selection, and 304 still.
    let path = format!("/api/v1/nodes/{project}");
    let whole = admin(&api, t, Method::GET, &path).send().await.unwrap();
    let etag = whole.headers()["etag"].clone();
    let narrow = admin(&api, t, Method::GET, &format!("{path}?fields=id,key"))
        .send()
        .await
        .unwrap();
    assert_eq!(narrow.headers()["etag"], etag);
    let (_, body) = json(narrow).await;
    assert_eq!(body, json!({"id": project, "key": "PLAT"}));
    let unchanged = admin(&api, t, Method::GET, &format!("{path}?fields=id"))
        .header("if-none-match", etag)
        .send()
        .await
        .unwrap();
    assert_eq!(unchanged.status(), 304);

    // Errors are never narrowed: a refusal stays a whole Problem.
    let (status, problem) = send(admin(
        &api,
        t,
        Method::GET,
        "/api/v1/nodes/0193a4f2-7c1e-7d5a-9b3e-2f6c8a1d4e71?fields=id",
    ))
    .await;
    assert_eq!((status, &problem["code"]), (404, &json!("not_found")));
    // An empty selection means no selection.
    let all = ok(admin(&api, t, Method::GET, &format!("{path}?fields=")), 200).await;
    assert!(all.as_object().unwrap().len() > 2);
    // The operations handling `fields` themselves keep their defaults.
    let items = ok(admin(&api, t, Method::GET, "/api/v1/reference-items"), 200).await;
    assert!(items["items"].is_array());
}

#[tokio::test]
async fn comments_and_time_entries_replay_their_creation_and_delete_the_version_read() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    seed(&api, t).await;

    for (path, body, other) in [
        (
            "/api/v1/issues/PLAT-1/comments",
            said("Deployed"),
            said("Rolled back"),
        ),
        (
            "/api/v1/issues/PLAT-1/time-entries",
            json!({"workDate": "2026-11-06", "duration": "1h30"}),
            json!({"workDate": "2026-11-05", "duration": "2h"}),
        ),
    ] {
        // Keys are the tenant's: each creation takes its own.
        let key = format!("key-of-{path}");
        let created = admin(&api, t, Method::POST, path)
            .header("idempotency-key", &key)
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(created.status(), 201);
        let location = created.headers()["location"].to_str().unwrap().to_owned();
        let (_, first) = json(created).await;
        let replayed = admin(&api, t, Method::POST, path)
            .header("idempotency-key", &key)
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(replayed.status(), 201, "{path}");
        assert_eq!(replayed.headers()["idempotent-replayed"], "true");
        assert_eq!(replayed.headers()["location"].to_str().unwrap(), location);
        let (_, again) = json(replayed).await;
        assert_eq!(again["id"], first["id"], "{path}");
        assert!(location.ends_with(first["id"].as_str().unwrap()), "{location}");
        // The same key with another request is refused.
        let (status, reused) = send(
            admin(&api, t, Method::POST, path)
                .header("idempotency-key", &key)
                .json(&other),
        )
        .await;
        assert_eq!(
            (status, &reused["code"]),
            (422, &json!("idempotency_key.reused")),
            "{path}"
        );
    }
    let listed = ok(admin(&api, t, Method::GET, "/api/v1/issues/PLAT-1/comments"), 200).await;
    assert_eq!(listed.as_array().unwrap().len(), 1, "one comment, not two");
    let entries = ok(
        admin(&api, t, Method::GET, "/api/v1/issues/PLAT-1/time-entries"),
        200,
    )
    .await;
    assert_eq!(
        entries["items"].as_array().unwrap().len(),
        1,
        "one entry, not two"
    );

    // Deleting takes the version read: 428 without, 412 when it changed.
    let comment = &listed[0];
    let entry = &entries["items"][0];
    for (path, version) in [
        (
            format!(
                "/api/v1/issues/PLAT-1/comments/{}",
                comment["id"].as_str().unwrap()
            ),
            comment["version"].as_i64().unwrap(),
        ),
        (
            format!("/api/v1/time-entries/{}", entry["id"].as_str().unwrap()),
            entry["version"].as_i64().unwrap(),
        ),
    ] {
        let (status, problem) = send(admin(&api, t, Method::DELETE, &path)).await;
        assert_eq!(
            (status, &problem["code"]),
            (428, &json!("precondition_required")),
            "{path}"
        );
        let (status, problem) =
            send(admin(&api, t, Method::DELETE, &path).header("if-match", format!("\"{}\"", version + 1)))
                .await;
        assert_eq!(
            (status, &problem["code"]),
            (412, &json!("precondition_failed")),
            "{path}"
        );
        let response = admin(&api, t, Method::DELETE, &path)
            .header("if-match", format!("\"{version}\""))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 204, "{path}");
    }
}
