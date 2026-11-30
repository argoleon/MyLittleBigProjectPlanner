//! Integration tests of a Scrum board's velocity (L09-US05) on real
//! PostgreSQL and Valkey, its sprints run through the API: committed and
//! completed per closed sprint, the oldest first, and their average over
//! the last N; a sprint estimated otherwise than the board now is kept out
//! of the average, and closed in the estimation it started with; `last`
//! checked; Kanban boards refused; readers read it, members without access
//! and other tenants do not.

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

/// Runs `sql` with `binds` (all text, cast in the query) in the tenant's context.
async fn exec(db: &TestDb, tenant: &SeedTenant, sql: &'static str, binds: &[&str]) {
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let mut query = infra::sqlx::query(sql);
    for bind in binds {
        query = query.bind((*bind).to_owned());
    }
    query.execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
}

/// The ticket `PLAT-n` of `project`: a story of `points`, and of `hours`
/// as original estimate, written directly.
async fn ticket(
    db: &TestDb,
    tenant: &SeedTenant,
    project: &str,
    number: i32,
    points: f64,
    hours: f64,
) -> Uuid {
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let id: Uuid = infra::sqlx::query_scalar(
        r#"
        INSERT INTO issue (id, tenant_id, project_id, key_number, key, type_id, status_id, summary, fields)
        SELECT uuidv7(), app_current_tenant(), n.id, $2, 'PLAT-' || $2,
               (SELECT t.item_id FROM issue_type t JOIN project_config_version v ON v.id = t.version_id
                AND v.state = 'published' AND v.config_id = n.config_id WHERE t.key = 'story'),
               (SELECT s.item_id FROM workflow_status s JOIN project_config_version v ON v.id = s.version_id
                AND v.state = 'published' AND v.config_id = n.config_id WHERE s.key = 'todo'),
               'Ticket ' || $2,
               jsonb_build_object(
                   (SELECT f.item_id::text FROM field_def f JOIN project_config_version v ON v.id = f.version_id
                    AND v.state = 'published' AND v.config_id = n.config_id WHERE f.key = 'story_points'), $3::float8,
                   (SELECT f.item_id::text FROM field_def f JOIN project_config_version v ON v.id = f.version_id
                    AND v.state = 'published' AND v.config_id = n.config_id WHERE f.key = 'original_estimate'), $4::float8)
        FROM node n WHERE n.id = $1::uuid
        RETURNING id
        "#,
    )
    .bind(project)
    .bind(number)
    .bind(points)
    .bind(hours)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    id
}

/// Moves the ticket `issue` to the status of key `status`, directly.
async fn status(db: &TestDb, tenant: &SeedTenant, issue: Uuid, status: &str) {
    exec(
        db,
        tenant,
        r#"
        UPDATE issue i SET status_id = s.item_id
        FROM workflow_status s
        JOIN project_config_version v ON v.id = s.version_id AND v.state = 'published'
        JOIN node n ON n.config_id = v.config_id
        WHERE i.id = $1::uuid AND n.id = i.project_id AND s.key = $2
        "#,
        &[&issue.to_string(), status],
    )
    .await;
}

/// A project PLAT and its board of `kind` estimated in `estimation`.
struct Setup {
    project: String,
    board: String,
    next: i32,
}

async fn setup(api: &TestApi, t: &SeedTenant, kind: &str, estimation: &str) -> Setup {
    let project = id(&ok(
        admin(api, t, Method::POST, "/api/v1/nodes")
            .json(&json!({"type": "project", "name": "Identity platform", "key": "PLAT"})),
        201,
    )
    .await);
    let board = id(&ok(
        admin(api, t, Method::POST, "/api/v1/boards").json(&json!({
            "nodeId": project, "name": "Platform Scrum", "kind": kind, "estimation": estimation,
            "filter": "project = PLAT", "columns": [{"name": "To do", "statuses": ["todo"]}], "quickFilters": []
        })),
        201,
    )
    .await);
    Setup {
        project,
        board,
        next: 1,
    }
}

/// A sprint of the board started with new tickets of `(points, hours)`;
/// its id and the tickets.
async fn start(
    api: &TestApi,
    db: &TestDb,
    t: &SeedTenant,
    s: &mut Setup,
    tickets: &[(f64, f64)],
) -> (String, Vec<Uuid>) {
    let sprint = id(&ok(
        admin(
            api,
            t,
            Method::POST,
            &format!("/api/v1/boards/{}/sprints", s.board),
        )
        .json(&json!({})),
        201,
    )
    .await);
    let mut issues = Vec::new();
    for (points, hours) in tickets {
        let issue = ticket(db, t, &s.project, s.next, *points, *hours).await;
        s.next += 1;
        ok(
            admin(
                api,
                t,
                Method::POST,
                &format!("/api/v1/boards/{}/backlog/moves", s.board),
            )
            .json(&json!({"issueId": issue, "sprintId": sprint})),
            204,
        )
        .await;
        issues.push(issue);
    }
    ok(
        admin(api, t, Method::POST, &format!("/api/v1/sprints/{sprint}/start"))
            .header("if-match", "*")
            .json(&json!({"startDate": "2026-11-09", "endDate": "2026-11-20"})),
        200,
    )
    .await;
    (sprint, issues)
}

/// Closes the sprint `sprint`, its unfinished tickets back to the backlog.
async fn close(api: &TestApi, t: &SeedTenant, sprint: &str) {
    ok(
        admin(api, t, Method::POST, &format!("/api/v1/sprints/{sprint}/close"))
            .header("if-match", "*")
            .json(&json!({"moveTo": "backlog"})),
        200,
    )
    .await;
}

/// A sprint started with `tickets`, the first `done` of them done, closed.
async fn run(
    api: &TestApi,
    db: &TestDb,
    t: &SeedTenant,
    s: &mut Setup,
    tickets: &[(f64, f64)],
    done: usize,
) -> String {
    let (sprint, issues) = start(api, db, t, s, tickets).await;
    for issue in issues.iter().take(done) {
        status(db, t, *issue, "done").await;
    }
    close(api, t, &sprint).await;
    sprint
}

async fn velocity(api: &TestApi, t: &SeedTenant, board: &str, query: &str) -> Value {
    ok(
        admin(
            api,
            t,
            Method::GET,
            &format!("/api/v1/boards/{board}/velocity{query}"),
        ),
        200,
    )
    .await
}

/// Each sprint's name, committed, completed, committed count, completed count.
fn bars(velocity: &Value) -> Vec<(String, Value, Value, u64, u64)> {
    velocity["sprints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["sprint"]["name"].as_str().unwrap().to_owned(),
                s["committed"].clone(),
                s["completed"].clone(),
                s["committedCount"].as_u64().unwrap(),
                s["completedCount"].as_u64().unwrap(),
            )
        })
        .collect()
}

#[tokio::test]
async fn velocity_compares_committed_and_completed_over_the_last_closed_sprints() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let mut s = setup(&api, t, "scrum", "points").await;
    // Sprint n commits n + 2 points and completes n (its first ticket).
    for n in 1..=6 {
        run(&api, &db, t, &mut s, &[(f64::from(n), 0.0), (2.0, 0.0)], 1).await;
    }
    // Neither the active sprint nor a future one counts.
    start(&api, &db, t, &mut s, &[(13.0, 0.0)]).await;
    ok(
        admin(
            &api,
            t,
            Method::POST,
            &format!("/api/v1/boards/{}/sprints", s.board),
        )
        .json(&json!({})),
        201,
    )
    .await;

    let six = velocity(&api, t, &s.board, "?last=6").await;
    assert_eq!(
        (&six["estimation"], &six["last"], &six["average"]),
        (&json!("points"), &json!(6), &json!(3.5))
    );
    let expected: Vec<(String, Value, Value, u64, u64)> = (1..=6)
        .map(|n| {
            (
                format!("PLAT Sprint {n}"),
                json!(f64::from(n) + 2.0),
                json!(f64::from(n)),
                2,
                1,
            )
        })
        .collect();
    assert_eq!(bars(&six), expected);
    assert_eq!(six["sprints"][0]["estimation"], json!("points"));
    assert_eq!(six["sprints"][0]["sprint"]["state"], json!("closed"));

    // The last three, the oldest first.
    let three = velocity(&api, t, &s.board, "?last=3").await;
    assert_eq!(
        bars(&three).iter().map(|b| b.0.as_str()).collect::<Vec<_>>(),
        ["PLAT Sprint 4", "PLAT Sprint 5", "PLAT Sprint 6"]
    );
    assert_eq!(three["average"], json!(5.0));
    // Six by default; no more than there are.
    assert_eq!(velocity(&api, t, &s.board, "").await["last"], json!(6));
    assert_eq!(
        velocity(&api, t, &s.board, "?last=50").await["sprints"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
}

#[tokio::test]
async fn a_sprint_estimated_otherwise_keeps_its_counts_but_stays_out_of_the_average() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let mut s = setup(&api, t, "scrum", "points").await;
    run(&api, &db, t, &mut s, &[(5.0, 10.0), (3.0, 6.0)], 1).await;
    // Started in points, the board changed to hours before its close: it
    // closes in points, as it committed.
    let (changed, issues) = start(&api, &db, t, &mut s, &[(8.0, 16.0)]).await;
    exec(
        &db,
        t,
        "UPDATE board SET estimation = 'hours' WHERE id = $1::uuid",
        &[&s.board],
    )
    .await;
    status(&db, t, issues[0], "done").await;
    close(&api, t, &changed).await;
    let sprint = ok(
        admin(&api, t, Method::GET, &format!("/api/v1/sprints/{changed}")),
        200,
    )
    .await;
    assert_eq!(
        (&sprint["committedEstimate"], &sprint["completedEstimate"]),
        (&json!(8.0), &json!(8.0))
    );
    // Then one in hours.
    run(&api, &db, t, &mut s, &[(1.0, 12.0), (1.0, 4.0)], 2).await;

    let v = velocity(&api, t, &s.board, "").await;
    assert_eq!(v["estimation"], json!("hours"));
    assert_eq!(
        bars(&v),
        [
            ("PLAT Sprint 1".to_owned(), Value::Null, Value::Null, 2, 1),
            ("PLAT Sprint 2".to_owned(), Value::Null, Value::Null, 1, 1),
            ("PLAT Sprint 3".to_owned(), json!(16.0), json!(16.0), 2, 2),
        ]
    );
    assert_eq!(
        v["sprints"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["estimation"].clone())
            .collect::<Vec<_>>(),
        [json!("points"), json!("points"), json!("hours")]
    );
    assert_eq!(v["average"], json!(16.0));
}

#[tokio::test]
async fn a_board_without_closed_sprints_has_no_average() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let s = setup(&api, t, "scrum", "points").await;
    let v = velocity(&api, t, &s.board, "?last=3").await;
    assert_eq!(
        (&v["sprints"], &v["average"], &v["last"]),
        (&json!([]), &Value::Null, &json!(3))
    );
}

#[tokio::test]
async fn last_is_checked_and_kanban_boards_have_no_velocity() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let s = setup(&api, t, "scrum", "points").await;
    for last in ["0", "51"] {
        let (status, refused) = send(admin(
            &api,
            t,
            Method::GET,
            &format!("/api/v1/boards/{}/velocity?last={last}", s.board),
        ))
        .await;
        assert_eq!(
            (
                status,
                &refused["code"],
                &refused["errors"][0]["field"],
                &refused["errors"][0]["code"]
            ),
            (
                400,
                &json!("validation_failed"),
                &json!("last"),
                &json!("invalid")
            ),
            "{refused}"
        );
    }
    let (status, refused) = send(admin(
        &api,
        t,
        Method::GET,
        &format!("/api/v1/boards/{}/velocity?last=many", s.board),
    ))
    .await;
    assert_eq!(status, 400, "{refused}");

    let kanban = id(&ok(
        admin(&api, t, Method::POST, "/api/v1/boards").json(&json!({
            "nodeId": s.project, "name": "Platform Kanban", "kind": "kanban",
            "filter": "project = PLAT", "columns": [{"name": "To do", "statuses": ["todo"]}], "quickFilters": []
        })),
        201,
    )
    .await);
    let (status, refused) = send(admin(
        &api,
        t,
        Method::GET,
        &format!("/api/v1/boards/{kanban}/velocity"),
    ))
    .await;
    assert_eq!(
        (status, &refused["code"]),
        (409, &json!("board.not_scrum")),
        "{refused}"
    );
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

#[tokio::test]
async fn readers_read_velocity_in_their_tenant_only() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (t, b) = (&db.tenant_a, &db.tenant_b);
    let mut s = setup(&api, t, "scrum", "points").await;
    run(&api, &db, t, &mut s, &[(5.0, 0.0), (3.0, 0.0)], 1).await;
    let path = format!("/api/v1/boards/{}/velocity", s.board);

    // A member without access to the project does not see the board.
    let outsider = db.add_member(t, TenantRole::Member).await.account_id;
    let cookie = session(&api, t, outsider).await;
    let (status, hidden) = send(api.anonymous(Method::GET, t, &path).header("cookie", cookie)).await;
    assert_eq!((status, &hidden["code"]), (404, &json!("not_found")), "{hidden}");

    // A reader of the project reads it.
    let reader = db.add_member(t, TenantRole::Member).await.account_id;
    let role: Uuid =
        infra::sqlx::query_scalar("SELECT id FROM role WHERE tenant_id = $1 AND label ->> 'en' = 'Reader'")
            .bind(t.id)
            .fetch_one(&db.owner_pool)
            .await
            .unwrap();
    ok(
        admin(
            &api,
            t,
            Method::POST,
            &format!("/api/v1/nodes/{}/grants", s.project),
        )
        .json(&json!({"roleId": role, "accountId": reader})),
        201,
    )
    .await;
    let cookie = session(&api, t, reader).await;
    let (status, read) = send(api.anonymous(Method::GET, t, &path).header("cookie", cookie)).await;
    assert_eq!((status, &read["average"]), (200, &json!(5.0)), "{read}");

    // Another tenant does not see it.
    let (status, hidden) = send(admin(&api, b, Method::GET, &path)).await;
    assert_eq!((status, &hidden["code"]), (404, &json!("not_found")), "{hidden}");
}
