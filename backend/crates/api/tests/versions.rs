//! Integration tests of versions and releases (L09-US06) on real
//! PostgreSQL and Valkey: a project's versions created, changed, archived
//! and deleted with their progress by status category; a ticket's fix
//! versions set, shown, kept in its history and found by `fixVersion`;
//! releasing with open tickets moved or left; release notes by type in the
//! language asked for; permissions, other nodes and tenant isolation.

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

async fn code(request: reqwest::RequestBuilder) -> (u16, Value) {
    let (status, body) = send(request).await;
    (status, body["code"].clone())
}

fn id(body: &Value) -> String {
    body["id"].as_str().unwrap().to_owned()
}

/// The ticket `PLAT-n` of `project`, of type `kind` (key) at status `status` (key), written directly.
async fn ticket(
    db: &TestDb,
    tenant: &SeedTenant,
    project: &str,
    number: i32,
    kind: &str,
    status: &str,
) -> Uuid {
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let id: Uuid = infra::sqlx::query_scalar(
        r#"
        INSERT INTO issue (id, tenant_id, project_id, key_number, key, type_id, status_id, summary)
        SELECT uuidv7(), app_current_tenant(), n.id, $2, n.key || '-' || $2,
               (SELECT t.item_id FROM issue_type t JOIN project_config_version v ON v.id = t.version_id
                AND v.state = 'published' AND v.config_id = n.config_id WHERE t.key = $3),
               (SELECT s.item_id FROM workflow_status s JOIN project_config_version v ON v.id = s.version_id
                AND v.state = 'published' AND v.config_id = n.config_id WHERE s.key = $4),
               'Ticket ' || $2
        FROM node n WHERE n.id = $1::uuid
        RETURNING id
        "#,
    )
    .bind(project)
    .bind(number)
    .bind(kind)
    .bind(status)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    id
}

async fn project(api: &TestApi, t: &SeedTenant, key: &str) -> String {
    id(&ok(
        admin(api, t, Method::POST, "/api/v1/nodes")
            .json(&json!({"type": "project", "name": key, "key": key})),
        201,
    )
    .await)
}

async fn version(api: &TestApi, t: &SeedTenant, project: &str, body: Value) -> String {
    id(&ok(
        admin(api, t, Method::POST, &format!("/api/v1/nodes/{project}/versions")).json(&body),
        201,
    )
    .await)
}

async fn set(api: &TestApi, t: &SeedTenant, issue: &str, versions: &[&str]) -> (u16, Value) {
    send(
        admin(
            api,
            t,
            Method::PUT,
            &format!("/api/v1/issues/{issue}/fix-versions"),
        )
        .json(&json!({"versionIds": versions})),
    )
    .await
}

fn names(list: &Value) -> Vec<String> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|v| v["name"].as_str().unwrap().to_owned())
        .collect()
}

async fn search(api: &TestApi, t: &SeedTenant, query: &str) -> Vec<String> {
    let page = ok(
        admin(api, t, Method::POST, "/api/v1/search").json(&json!({"query": query})),
        200,
    )
    .await;
    let mut keys: Vec<String> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["key"].as_str().unwrap().to_owned())
        .collect();
    keys.sort();
    keys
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

/// A member granted the default role `role` (English label) on `node`: their session.
async fn member_with(api: &TestApi, db: &TestDb, t: &SeedTenant, node: &str, role: &str) -> (String, String) {
    let account = db.add_member(t, TenantRole::Member).await.account_id;
    let role: Uuid =
        infra::sqlx::query_scalar("SELECT id FROM role WHERE tenant_id = $1 AND label ->> 'en' = $2")
            .bind(t.id)
            .bind(role)
            .fetch_one(&db.owner_pool)
            .await
            .unwrap();
    ok(
        admin(api, t, Method::POST, &format!("/api/v1/nodes/{node}/grants"))
            .json(&json!({"roleId": role, "accountId": account})),
        201,
    )
    .await;
    session(api, t, account).await
}

#[tokio::test]
async fn versions_are_created_changed_archived_and_deleted_with_their_progress() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let plat = project(&api, t, "PLAT").await;
    let created = admin(&api, t, Method::POST, &format!("/api/v1/nodes/{plat}/versions"))
        .json(&json!({"name": " 2.1 ", "description": "Identity", "releaseDate": "2026-12-11"}))
        .send()
        .await
        .unwrap();
    assert_eq!(created.status(), 201);
    assert_eq!(created.headers()["etag"], "\"1\"");
    let (_, v21) = json(created).await;
    assert_eq!(
        (
            &v21["name"],
            &v21["status"],
            &v21["releaseDate"],
            &v21["progress"]["total"]
        ),
        (
            &json!("2.1"),
            &json!("unreleased"),
            &json!("2026-12-11"),
            &json!(0)
        )
    );
    let v21 = id(&v21);
    let v22 = version(&api, t, &plat, json!({"name": "2.2"})).await;
    let v20 = version(
        &api,
        t,
        &plat,
        json!({"name": "2.0", "releaseDate": "2026-10-16"}),
    )
    .await;

    // Refused: a name taken whatever its case, an empty or long name.
    let path = format!("/api/v1/nodes/{plat}/versions");
    assert_eq!(
        code(admin(&api, t, Method::POST, &path).json(&json!({"name": "2.2"}))).await,
        (409, json!("version.name_taken"))
    );
    let (status, refused) = send(
        admin(&api, t, Method::POST, &path).json(&json!({"name": " ", "description": "x".repeat(2001)})),
    )
    .await;
    assert_eq!(status, 400, "{refused}");
    assert_eq!(
        refused["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| (e["field"].as_str().unwrap(), e["code"].as_str().unwrap()))
            .collect::<Vec<_>>(),
        [("name", "required"), ("description", "too_long")]
    );

    // Progress counts the tickets by status category.
    let p1 = ticket(&db, t, &plat, 1, "story", "todo").await;
    let p2 = ticket(&db, t, &plat, 2, "story", "in_progress").await;
    let p3 = ticket(&db, t, &plat, 3, "bug", "done").await;
    for issue in [p1, p2, p3] {
        assert_eq!(set(&api, t, &issue.to_string(), &[&v21]).await.0, 200);
    }
    let listed = ok(admin(&api, t, Method::GET, &path), 200).await;
    assert_eq!(names(&listed["items"]), ["2.0", "2.1", "2.2"]);
    assert_eq!(listed["canManage"], json!(true));
    assert_eq!(
        listed["items"][1]["progress"],
        json!({"todo": 1, "inProgress": 1, "done": 1, "total": 3})
    );

    // Changed with its ETag; archived out of the list, then back.
    let version_path = format!("/api/v1/versions/{v22}");
    assert_eq!(
        code(
            admin(&api, t, Method::PATCH, &version_path)
                .header("if-match", "\"9\"")
                .json(&json!({"releaseDate": "2027-02-15"}))
        )
        .await,
        (412, json!("precondition_failed"))
    );
    let changed = ok(
        admin(&api, t, Method::PATCH, &version_path)
            .header("if-match", "\"1\"")
            .json(&json!({"releaseDate": "2027-02-15", "description": "Passkeys"})),
        200,
    )
    .await;
    assert_eq!(
        (
            &changed["releaseDate"],
            &changed["description"],
            &changed["version"]
        ),
        (&json!("2027-02-15"), &json!("Passkeys"), &json!(2))
    );
    assert_eq!(
        code(
            admin(&api, t, Method::PATCH, &version_path)
                .header("if-match", "*")
                .json(&json!({"name": "2.1"}))
        )
        .await,
        (409, json!("version.name_taken"))
    );
    let archived = ok(
        admin(&api, t, Method::PATCH, &version_path)
            .header("if-match", "*")
            .json(&json!({"archived": true})),
        200,
    )
    .await;
    assert_eq!(archived["status"], json!("archived"));
    assert_eq!(
        names(&ok(admin(&api, t, Method::GET, &path), 200).await["items"]),
        ["2.0", "2.1"]
    );
    assert_eq!(
        names(&ok(admin(&api, t, Method::GET, &format!("{path}?archived=true")), 200).await["items"]),
        ["2.0", "2.1", "2.2"]
    );
    let back = ok(
        admin(&api, t, Method::PATCH, &version_path)
            .header("if-match", "*")
            .json(&json!({"archived": false})),
        200,
    )
    .await;
    assert_eq!(back["status"], json!("unreleased"));

    // Deleted: its tickets no longer have it.
    ok(
        admin(&api, t, Method::DELETE, &format!("/api/v1/versions/{v21}")).header("if-match", "*"),
        204,
    )
    .await;
    let issue = ok(admin(&api, t, Method::GET, "/api/v1/issues/PLAT-1"), 200).await;
    assert_eq!(issue["fixVersions"], json!([]));
    assert_eq!(
        code(admin(&api, t, Method::GET, &format!("/api/v1/versions/{v21}"))).await,
        (404, json!("not_found"))
    );
    ok(
        admin(&api, t, Method::GET, &format!("/api/v1/versions/{v20}")),
        200,
    )
    .await;
}

#[tokio::test]
async fn tickets_take_several_versions_of_their_project_kept_in_history_and_found_by_query() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let plat = project(&api, t, "PLAT").await;
    let pay = project(&api, t, "PAY").await;
    let v21 = version(
        &api,
        t,
        &plat,
        json!({"name": "2.1", "releaseDate": "2026-12-11"}),
    )
    .await;
    let v203 = version(
        &api,
        t,
        &plat,
        json!({"name": "2.0.3", "releaseDate": "2026-11-20"}),
    )
    .await;
    let old = version(&api, t, &plat, json!({"name": "1.9"})).await;
    let pay21 = version(&api, t, &pay, json!({"name": "2.1"})).await;
    ticket(&db, t, &plat, 1, "bug", "todo").await;
    ticket(&db, t, &plat, 2, "story", "todo").await;
    ticket(&db, t, &pay, 1, "story", "todo").await;

    let (status, set1) = set(&api, t, "PLAT-1", &[&v21, &v203, &v21]).await;
    assert_eq!(status, 200, "{set1}");
    // In the order of the project's versions.
    assert_eq!(names(&set1["items"]), ["2.0.3", "2.1"]);
    let issue = ok(admin(&api, t, Method::GET, "/api/v1/issues/PLAT-1"), 200).await;
    assert_eq!(names(&issue["fixVersions"]), ["2.0.3", "2.1"]);
    assert_eq!(issue["fixVersions"][1]["status"], json!("unreleased"));
    let activity = ok(admin(&api, t, Method::GET, "/api/v1/issues/PLAT-1/activity"), 200).await;
    let entry = &activity["items"][0];
    assert_eq!(
        (
            &entry["action"],
            &entry["field"],
            &entry["old"],
            &entry["new"]["text"]
        ),
        (
            &json!("updated"),
            &json!("fixVersions"),
            &Value::Null,
            &json!("2.0.3, 2.1")
        )
    );
    // Setting the same again records nothing.
    set(&api, t, "PLAT-1", &[&v203, &v21]).await;
    let again = ok(admin(&api, t, Method::GET, "/api/v1/issues/PLAT-1/activity"), 200).await;
    assert_eq!(
        again["items"].as_array().unwrap().len(),
        activity["items"].as_array().unwrap().len()
    );

    // Only versions of its project; an archived one only if held.
    assert_eq!(
        set(&api, t, "PLAT-2", &[&pay21]).await.1["errors"][0],
        json!({"field": "versionIds", "code": "not_found"})
    );
    assert_eq!(
        set(&api, t, "PLAT-2", &[&Uuid::nil().to_string()]).await.1["errors"][0]["code"],
        json!("not_found")
    );
    set(&api, t, "PLAT-2", &[&old]).await;
    ok(
        admin(&api, t, Method::PATCH, &format!("/api/v1/versions/{old}"))
            .header("if-match", "*")
            .json(&json!({"archived": true})),
        200,
    )
    .await;
    assert_eq!(set(&api, t, "PLAT-2", &[&old, &v21]).await.0, 200);
    assert_eq!(
        set(&api, t, "PLAT-1", &[&old]).await.1["errors"][0],
        json!({"field": "versionIds", "code": "archived"})
    );
    set(&api, t, "PAY-1", &[&pay21]).await;

    assert_eq!(
        search(&api, t, "fixVersion = \"2.1\"").await,
        ["PAY-1", "PLAT-1", "PLAT-2"]
    );
    assert_eq!(
        search(&api, t, "project = PLAT AND fixVersion = 2.0.3").await,
        ["PLAT-1"]
    );
    assert_eq!(search(&api, t, "fixVersion IS EMPTY").await, Vec::<String>::new());

    // Cleared.
    let (status, cleared) = set(&api, t, "PLAT-1", &[]).await;
    assert_eq!((status, &cleared["items"]), (200, &json!([])));
    let activity = ok(admin(&api, t, Method::GET, "/api/v1/issues/PLAT-1/activity"), 200).await;
    assert_eq!(
        (&activity["items"][0]["old"]["text"], &activity["items"][0]["new"]),
        (&json!("2.0.3, 2.1"), &Value::Null)
    );
    assert_eq!(search(&api, t, "fixVersion IS EMPTY").await, ["PLAT-1"]);
}

#[tokio::test]
async fn releasing_moves_open_tickets_or_leaves_them_and_is_undone() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let plat = project(&api, t, "PLAT").await;
    let pay = project(&api, t, "PAY").await;
    let v21 = version(
        &api,
        t,
        &plat,
        json!({"name": "2.1", "releaseDate": "2026-12-11"}),
    )
    .await;
    let v22 = version(&api, t, &plat, json!({"name": "2.2"})).await;
    let v203 = version(&api, t, &plat, json!({"name": "2.0.3"})).await;
    let pay1 = version(&api, t, &pay, json!({"name": "1.0"})).await;
    ticket(&db, t, &plat, 1, "story", "done").await;
    ticket(&db, t, &plat, 2, "story", "in_progress").await;
    ticket(&db, t, &plat, 3, "bug", "todo").await;
    for (issue, versions) in [
        ("PLAT-1", vec![v21.as_str()]),
        ("PLAT-2", vec![v21.as_str(), v203.as_str()]),
        ("PLAT-3", vec![v21.as_str()]),
    ] {
        set(&api, t, issue, &versions).await;
    }
    let release = format!("/api/v1/versions/{v21}/release");

    // Open tickets only go to another unreleased version of the project.
    for target in [&v21, &pay1] {
        let (status, refused) = send(
            admin(&api, t, Method::POST, &release)
                .header("if-match", "*")
                .json(&json!({"moveTo": target})),
        )
        .await;
        assert_eq!(
            (status, &refused["errors"][0]),
            (400, &json!({"field": "moveTo", "code": "invalid"})),
            "{refused}"
        );
    }
    assert_eq!(
        code(admin(&api, t, Method::POST, &release).json(&json!({}))).await,
        (428, json!("precondition_required"))
    );

    let released = ok(
        admin(&api, t, Method::POST, &release)
            .header("if-match", "\"1\"")
            .json(&json!({"releaseDate": "2026-12-10", "moveTo": v22})),
        200,
    )
    .await;
    assert_eq!(
        (
            &released["status"],
            &released["releaseDate"],
            &released["progress"]["total"]
        ),
        (&json!("released"), &json!("2026-12-10"), &json!(1))
    );
    assert!(released["releasedAt"].is_string());
    let fix = |issue: Value| names(&issue["fixVersions"]);
    assert_eq!(
        fix(ok(admin(&api, t, Method::GET, "/api/v1/issues/PLAT-1"), 200).await),
        ["2.1"]
    );
    assert_eq!(
        fix(ok(admin(&api, t, Method::GET, "/api/v1/issues/PLAT-2"), 200).await),
        ["2.2", "2.0.3"]
    );
    let activity = ok(admin(&api, t, Method::GET, "/api/v1/issues/PLAT-3/activity"), 200).await;
    assert_eq!(
        (
            &activity["items"][0]["old"]["text"],
            &activity["items"][0]["new"]["text"]
        ),
        (&json!("2.1"), &json!("2.2"))
    );
    assert_eq!(
        code(
            admin(&api, t, Method::POST, &release)
                .header("if-match", "*")
                .json(&json!({}))
        )
        .await,
        (409, json!("version.not_unreleased"))
    );
    // A released version is no target either.
    let (status, _) = send(
        admin(&api, t, Method::POST, &format!("/api/v1/versions/{v22}/release"))
            .header("if-match", "*")
            .json(&json!({"moveTo": v21})),
    )
    .await;
    assert_eq!(status, 400);

    // Unreleased again, then released with its open tickets left in it,
    // on today's date.
    let unrelease = format!("/api/v1/versions/{v21}/unrelease");
    let back = ok(
        admin(&api, t, Method::POST, &unrelease).header("if-match", "*"),
        200,
    )
    .await;
    assert_eq!(
        (&back["status"], &back["releasedAt"]),
        (&json!("unreleased"), &Value::Null)
    );
    assert_eq!(
        code(admin(&api, t, Method::POST, &unrelease).header("if-match", "*")).await,
        (409, json!("version.not_released"))
    );
    set(&api, t, "PLAT-3", &[&v21]).await;
    let left = ok(
        admin(&api, t, Method::POST, &release)
            .header("if-match", "*")
            .json(&json!({})),
        200,
    )
    .await;
    assert_eq!(
        left["progress"],
        json!({"todo": 1, "inProgress": 0, "done": 1, "total": 2})
    );
    assert!(left["releaseDate"].is_string());
    // A released version keeps a date.
    assert_eq!(
        send(
            admin(&api, t, Method::PATCH, &format!("/api/v1/versions/{v21}"))
                .header("if-match", "*")
                .json(&json!({"releaseDate": null}))
        )
        .await
        .1["errors"][0],
        json!({"field": "releaseDate", "code": "required"})
    );
}

#[tokio::test]
async fn release_notes_group_done_tickets_by_type_in_the_language_asked_for() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let plat = project(&api, t, "PLAT").await;
    let v21 = version(&api, t, &plat, json!({"name": "2.1"})).await;
    for (n, kind, status) in [
        (3, "task", "done"),
        (1, "bug", "done"),
        (2, "story", "done"),
        (4, "story", "todo"),
        (5, "story", "done"),
    ] {
        ticket(&db, t, &plat, n, kind, status).await;
        set(&api, t, &format!("PLAT-{n}"), &[&v21]).await;
    }
    let notes = ok(
        admin(
            &api,
            t,
            Method::GET,
            &format!("/api/v1/versions/{v21}/release-notes?language=fr"),
        ),
        200,
    )
    .await;
    assert_eq!(notes["language"], json!("fr"));
    let groups: Vec<(String, Vec<String>)> = notes["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| {
            (
                g["type"]["label"].as_str().unwrap().to_owned(),
                g["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|i| i["key"].as_str().unwrap().to_owned())
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        groups,
        [
            ("Story".to_owned(), vec!["PLAT-2".to_owned(), "PLAT-5".to_owned()]),
            ("Tâche".to_owned(), vec!["PLAT-3".to_owned()]),
            ("Bug".to_owned(), vec!["PLAT-1".to_owned()]),
        ]
    );
    assert_eq!(notes["notDone"][0]["key"], json!("PLAT-4"));
    assert_eq!(
        notes["markdown"],
        json!(
            "# 2.1\n\n## Story\n\n- PLAT-2 Ticket 2\n- PLAT-5 Ticket 5\n\n## Tâche\n\n- PLAT-3 Ticket 3\n\n\
             ## Bug\n\n- PLAT-1 Ticket 1\n"
        )
    );
    assert_eq!(notes["version"]["progress"]["done"], json!(4));
    // The reader's language by default; English asked for.
    let en = ok(
        admin(
            &api,
            t,
            Method::GET,
            &format!("/api/v1/versions/{v21}/release-notes"),
        ),
        200,
    )
    .await;
    assert_eq!(
        (&en["language"], &en["groups"][1]["type"]["label"]),
        (&json!("en"), &json!("Task"))
    );
    let (status, refused) = send(admin(
        &api,
        t,
        Method::GET,
        &format!("/api/v1/versions/{v21}/release-notes?language=de"),
    ))
    .await;
    assert_eq!(
        (status, &refused["errors"][0]),
        (400, &json!({"field": "language", "code": "invalid"}))
    );
}

#[tokio::test]
async fn readers_read_versions_contributors_set_them_managers_manage_them_in_their_tenant() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (t, b) = (&db.tenant_a, &db.tenant_b);
    let plat = project(&api, t, "PLAT").await;
    let v21 = version(&api, t, &plat, json!({"name": "2.1"})).await;
    ticket(&db, t, &plat, 1, "story", "todo").await;
    let list = format!("/api/v1/nodes/{plat}/versions");
    let fix = "/api/v1/issues/PLAT-1/fix-versions";

    let as_member = |session: &(String, String), method: Method, path: &str| {
        api.anonymous(method, t, path)
            .header("cookie", session.0.clone())
            .header("x-csrf-token", session.1.clone())
    };
    // Reader: reads, may neither manage nor set.
    let reader = member_with(&api, &db, t, &plat, "Reader").await;
    let (status, read) = send(as_member(&reader, Method::GET, &list)).await;
    assert_eq!((status, &read["canManage"]), (200, &json!(false)), "{read}");
    ok(
        as_member(
            &reader,
            Method::GET,
            &format!("/api/v1/versions/{v21}/release-notes"),
        ),
        200,
    )
    .await;
    assert_eq!(
        code(as_member(&reader, Method::PUT, fix).json(&json!({"versionIds": [v21]}))).await,
        (403, json!("permission.denied"))
    );
    // Contributor: sets a ticket's versions, may not create one.
    let contributor = member_with(&api, &db, t, &plat, "Contributor").await;
    ok(
        as_member(&contributor, Method::PUT, fix).json(&json!({"versionIds": [v21]})),
        200,
    )
    .await;
    assert_eq!(
        code(as_member(&contributor, Method::POST, &list).json(&json!({"name": "2.2"}))).await,
        (403, json!("permission.denied"))
    );
    assert_eq!(
        code(
            as_member(
                &contributor,
                Method::POST,
                &format!("/api/v1/versions/{v21}/release")
            )
            .header("if-match", "*")
            .json(&json!({}))
        )
        .await,
        (403, json!("permission.denied"))
    );
    // Project manager: manages.
    let manager = member_with(&api, &db, t, &plat, "Project manager").await;
    let (status, read) = send(as_member(&manager, Method::GET, &list)).await;
    assert_eq!((status, &read["canManage"]), (200, &json!(true)));
    ok(
        as_member(&manager, Method::POST, &list).json(&json!({"name": "2.2"})),
        201,
    )
    .await;

    // A member without access sees nothing.
    let outsider = db.add_member(t, TenantRole::Member).await.account_id;
    let outsider = session(&api, t, outsider).await;
    assert_eq!(
        code(as_member(&outsider, Method::GET, &list)).await,
        (404, json!("not_found"))
    );
    assert_eq!(
        code(as_member(
            &outsider,
            Method::GET,
            &format!("/api/v1/versions/{v21}")
        ))
        .await,
        (404, json!("not_found"))
    );

    // A portfolio has no versions.
    let portfolio = id(&ok(
        admin(&api, t, Method::POST, "/api/v1/nodes")
            .json(&json!({"type": "portfolio", "name": "Digital", "key": "DIG"})),
        201,
    )
    .await);
    assert_eq!(
        code(admin(
            &api,
            t,
            Method::GET,
            &format!("/api/v1/nodes/{portfolio}/versions")
        ))
        .await,
        (404, json!("not_found"))
    );

    // Another tenant sees none of it.
    assert_eq!(
        code(admin(&api, b, Method::GET, &list)).await,
        (404, json!("not_found"))
    );
    assert_eq!(
        code(admin(&api, b, Method::GET, &format!("/api/v1/versions/{v21}"))).await,
        (404, json!("not_found"))
    );
    assert_eq!(
        code(
            admin(&api, b, Method::PATCH, &format!("/api/v1/versions/{v21}"))
                .header("if-match", "*")
                .json(&json!({"name": "x"}))
        )
        .await,
        (404, json!("not_found"))
    );
}
