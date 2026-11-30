//! Integration tests of epic progress (L09-US07) on real PostgreSQL and
//! Valkey: an epic's tickets by status category with their estimates, at
//! any depth, sub-tasks left out (`expand=progress`); only the tickets the
//! member may see; no progress on another type; the epics of a Scrum
//! board's backlog with theirs; tenant isolation.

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

fn admin(api: &TestApi, tenant: &SeedTenant, method: Method, path: &str) -> reqwest::RequestBuilder {
    api.request(method, tenant, path).header("accept-language", "en")
}

async fn ok(request: reqwest::RequestBuilder, expected: u16) -> Value {
    let (status, body) = send(request).await;
    assert_eq!(status, expected, "{body}");
    body
}

fn id(body: &Value) -> String {
    body["id"].as_str().unwrap().to_owned()
}

async fn project(api: &TestApi, t: &SeedTenant, key: &str) -> String {
    id(&ok(
        admin(api, t, Method::POST, "/api/v1/nodes")
            .json(&json!({"type": "project", "name": key, "key": key})),
        201,
    )
    .await)
}

/// The ticket `{KEY}-n` of `project`, of type `kind` at status `status`
/// (keys), under `parent`, with `points` and `hours`, written directly.
#[allow(clippy::too_many_arguments)]
async fn ticket(
    db: &TestDb,
    tenant: &SeedTenant,
    project: &str,
    number: i32,
    kind: &str,
    status: &str,
    parent: Option<Uuid>,
    (points, hours): (Option<f64>, Option<f64>),
) -> Uuid {
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let id: Uuid = infra::sqlx::query_scalar(
        r#"
        INSERT INTO issue (id, tenant_id, project_id, key_number, key, type_id, status_id, summary, parent_id, fields)
        SELECT uuidv7(), app_current_tenant(), n.id, $2, n.key || '-' || $2,
               (SELECT t.item_id FROM issue_type t JOIN project_config_version v ON v.id = t.version_id
                AND v.state = 'published' AND v.config_id = n.config_id WHERE t.key = $3),
               (SELECT s.item_id FROM workflow_status s JOIN project_config_version v ON v.id = s.version_id
                AND v.state = 'published' AND v.config_id = n.config_id WHERE s.key = $4),
               'Ticket ' || $2, $5,
               jsonb_strip_nulls(jsonb_build_object(
                   (SELECT f.item_id::text FROM field_def f JOIN project_config_version v ON v.id = f.version_id
                    AND v.state = 'published' AND v.config_id = n.config_id WHERE f.key = 'story_points'), $6::float8,
                   (SELECT f.item_id::text FROM field_def f JOIN project_config_version v ON v.id = f.version_id
                    AND v.state = 'published' AND v.config_id = n.config_id WHERE f.key = 'original_estimate'), $7::float8))
        FROM node n WHERE n.id = $1::uuid
        RETURNING id
        "#,
    )
    .bind(project)
    .bind(number)
    .bind(kind)
    .bind(status)
    .bind(parent)
    .bind(points)
    .bind(hours)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    id
}

/// A session of `account` in `t`, as a cookie.
async fn session(api: &TestApi, t: &SeedTenant, account: Uuid) -> String {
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
    format!("mlbpp_session={}", opened.token)
}

/// Counts by category: to do, in progress, done; total and percent done.
fn counts(progress: &Value) -> (u64, u64, u64, u64, u64) {
    let n = |v: &Value| v.as_u64().unwrap();
    (
        n(&progress["todo"]["count"]),
        n(&progress["inProgress"]["count"]),
        n(&progress["done"]["count"]),
        n(&progress["total"]),
        n(&progress["donePercent"]),
    )
}

/// PLAT-1, an epic: 4 stories done (3 points, 6 h each), 3 in progress (one
/// of them under another story), 3 to do, and a done sub-task; SECRET-1, a
/// story to do under it in another project.
async fn epic_with_ten(api: &TestApi, db: &TestDb, t: &SeedTenant) -> (String, String, Uuid) {
    let plat = project(api, t, "PLAT").await;
    let secret = project(api, t, "SECRET").await;
    let epic = ticket(db, t, &plat, 1, "epic", "todo", None, (None, None)).await;
    let mut n = 2;
    for _ in 0..4 {
        ticket(
            db,
            t,
            &plat,
            n,
            "story",
            "done",
            Some(epic),
            (Some(3.0), Some(6.0)),
        )
        .await;
        n += 1;
    }
    let story = ticket(
        db,
        t,
        &plat,
        n,
        "story",
        "in_progress",
        Some(epic),
        (Some(5.0), None),
    )
    .await;
    n += 1;
    ticket(db, t, &plat, n, "task", "in_review", Some(epic), (None, None)).await;
    n += 1;
    // Deeper: a task under a story, and a sub-task, left out.
    ticket(
        db,
        t,
        &plat,
        n,
        "task",
        "in_progress",
        Some(story),
        (None, Some(4.0)),
    )
    .await;
    n += 1;
    ticket(db, t, &plat, n, "subtask", "done", Some(story), (None, None)).await;
    n += 1;
    for _ in 0..3 {
        ticket(db, t, &plat, n, "bug", "todo", Some(epic), (Some(1.0), None)).await;
        n += 1;
    }
    ticket(db, t, &secret, 1, "story", "todo", Some(epic), (Some(8.0), None)).await;
    (plat, secret, epic)
}

#[tokio::test]
async fn an_epic_counts_its_tickets_by_category_with_their_estimates() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    epic_with_ten(&api, &db, t).await;

    let issue = ok(
        admin(&api, t, Method::GET, "/api/v1/issues/PLAT-1?expand=progress"),
        200,
    )
    .await;
    let progress = &issue["progress"];
    // The admin sees SECRET too: 4 done of 11.
    assert_eq!(counts(progress), (4, 3, 4, 11, 36), "{progress}");
    assert_eq!(
        progress["done"],
        json!({"count": 4, "points": 12.0, "hours": 24.0})
    );
    assert_eq!(
        progress["inProgress"],
        json!({"count": 3, "points": 5.0, "hours": 4.0})
    );
    assert_eq!(progress["todo"]["points"], json!(11.0));

    // Only asked for; only on an epic.
    let plain = ok(admin(&api, t, Method::GET, "/api/v1/issues/PLAT-1"), 200).await;
    assert!(plain.get("progress").is_none(), "{plain}");
    let story = ok(
        admin(&api, t, Method::GET, "/api/v1/issues/PLAT-2?expand=progress"),
        200,
    )
    .await;
    assert!(story.get("progress").is_none(), "{story}");
    let (status, refused) = send(admin(
        &api,
        t,
        Method::GET,
        "/api/v1/issues/PLAT-1?expand=progres",
    ))
    .await;
    assert_eq!((status, &refused["code"]), (400, &json!("invalid_query")));
}

#[tokio::test]
async fn an_epic_without_tickets_is_at_zero() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let plat = project(&api, t, "PLAT").await;
    ticket(&db, t, &plat, 1, "epic", "todo", None, (None, None)).await;
    let issue = ok(
        admin(&api, t, Method::GET, "/api/v1/issues/PLAT-1?expand=progress"),
        200,
    )
    .await;
    assert_eq!(counts(&issue["progress"]), (0, 0, 0, 0, 0));
}

#[tokio::test]
async fn progress_counts_only_the_tickets_the_member_sees_in_their_tenant() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (t, b) = (&db.tenant_a, &db.tenant_b);
    let (plat, _, _) = epic_with_ten(&api, &db, t).await;

    // A reader of PLAT only: SECRET-1 does not count, 4 of 10 done.
    let reader = db.add_member(t, TenantRole::Member).await.account_id;
    let role: Uuid =
        infra::sqlx::query_scalar("SELECT id FROM role WHERE tenant_id = $1 AND label ->> 'en' = 'Reader'")
            .bind(t.id)
            .fetch_one(&db.owner_pool)
            .await
            .unwrap();
    ok(
        admin(&api, t, Method::POST, &format!("/api/v1/nodes/{plat}/grants"))
            .json(&json!({"roleId": role, "accountId": reader})),
        201,
    )
    .await;
    let cookie = session(&api, t, reader).await;
    let (status, read) = send(
        api.anonymous(Method::GET, t, "/api/v1/issues/PLAT-1?expand=progress")
            .header("cookie", cookie),
    )
    .await;
    assert_eq!(status, 200, "{read}");
    assert_eq!(counts(&read["progress"]), (3, 3, 4, 10, 40));

    // Another tenant does not see the epic.
    let (status, hidden) = send(admin(
        &api,
        b,
        Method::GET,
        "/api/v1/issues/PLAT-1?expand=progress",
    ))
    .await;
    assert_eq!((status, &hidden["code"]), (404, &json!("not_found")));
}

#[tokio::test]
async fn the_backlog_lists_the_epics_of_its_tickets_with_their_progress() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let (plat, _, _) = epic_with_ten(&api, &db, t).await;
    // A second epic, with one story to do; a story under no epic.
    let other = ticket(&db, t, &plat, 20, "epic", "todo", None, (None, None)).await;
    ticket(&db, t, &plat, 21, "story", "todo", Some(other), (None, None)).await;
    ticket(&db, t, &plat, 22, "story", "todo", None, (None, None)).await;
    let board = id(&ok(
        admin(&api, t, Method::POST, "/api/v1/boards").json(&json!({
            "nodeId": plat, "name": "Platform Scrum", "kind": "scrum",
            "filter": "project = PLAT AND type != epic", "columns": [{"name": "To do", "statuses": ["todo"]}], "quickFilters": []
        })),
        201,
    )
    .await);
    let backlog = ok(
        admin(&api, t, Method::GET, &format!("/api/v1/boards/{board}/backlog")),
        200,
    )
    .await;
    let epics = backlog["epics"].as_array().unwrap();
    assert_eq!(
        epics
            .iter()
            .map(|e| e["epic"]["key"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["PLAT-1", "PLAT-20"]
    );
    assert_eq!(counts(&epics[0]["progress"]), (4, 3, 4, 11, 36));
    assert_eq!(counts(&epics[1]["progress"]), (1, 0, 0, 1, 0));
    // Each ticket names its epic, for the filter.
    let items = backlog["backlog"]["items"].as_array().unwrap();
    let of = |key: &str| {
        items
            .iter()
            .find(|i| i["card"]["key"] == key)
            .map(|i| i["card"]["epic"]["key"].clone())
            .unwrap()
    };
    assert_eq!(
        (of("PLAT-11"), of("PLAT-21"), of("PLAT-22")),
        (json!("PLAT-1"), json!("PLAT-20"), Value::Null)
    );
}
