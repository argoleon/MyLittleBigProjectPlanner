//! Integration tests of the sprint burndown (L09-US04) on real PostgreSQL
//! and Valkey, its history seeded at chosen moments: what remains each day
//! in points or in hours, a ticket done, a ticket added mid-way and an
//! estimate lowered shown on their day, the ideal line flat on a public
//! holiday; a sprint not started refused; readers read it; tenant isolation.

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

/// The ticket `KEY-n` of `project`, a story of `points` and `remaining` hours, written directly.
async fn ticket(
    db: &TestDb,
    tenant: &SeedTenant,
    project: &str,
    number: i32,
    points: f64,
    remaining: f64,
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
                    AND v.state = 'published' AND v.config_id = n.config_id WHERE f.key = 'remaining'), $4::float8)
        FROM node n WHERE n.id = $1::uuid
        RETURNING id
        "#,
    )
    .bind(project)
    .bind(number)
    .bind(points)
    .bind(remaining)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    id
}

/// Records, at `at`, that the ticket `issue`'s field `key` (a system field
/// key, or `status` with status keys) went from `old` to `new`, and sets it
/// to `new`, as a change made then would have.
async fn changed(db: &TestDb, tenant: &SeedTenant, issue: Uuid, key: &str, old: &str, new: &str, at: &str) {
    let issue = issue.to_string();
    if key == "status" {
        exec(
            db,
            tenant,
            r#"
            WITH s AS (
                SELECT s.key, s.item_id FROM workflow_status s
                JOIN project_config_version v ON v.id = s.version_id AND v.state = 'published'
                JOIN node n ON n.config_id = v.config_id JOIN issue i ON i.project_id = n.id
                WHERE i.id = $1::uuid
            ), logged AS (
                INSERT INTO audit_log (id, tenant_id, entity_type, entity_id, change_id, action, field,
                                       old_value, new_value, origin, created_at)
                VALUES (uuidv7(), app_current_tenant(), 'issue', $1::uuid, uuidv7(), 'updated', 'status',
                        to_jsonb((SELECT item_id::text FROM s WHERE s.key = $2)),
                        to_jsonb((SELECT item_id::text FROM s WHERE s.key = $3)), 'system', $4::timestamptz)
            )
            UPDATE issue SET status_id = (SELECT item_id FROM s WHERE s.key = $3) WHERE id = $1::uuid
            "#,
            &[&issue, old, new, at],
        )
        .await;
    } else {
        exec(
            db,
            tenant,
            r#"
            WITH f AS (
                SELECT f.item_id FROM field_def f
                JOIN project_config_version v ON v.id = f.version_id AND v.state = 'published'
                JOIN node n ON n.config_id = v.config_id JOIN issue i ON i.project_id = n.id
                WHERE i.id = $1::uuid AND f.key = $2
            ), logged AS (
                INSERT INTO audit_log (id, tenant_id, entity_type, entity_id, change_id, action, field,
                                       old_value, new_value, origin, created_at)
                VALUES (uuidv7(), app_current_tenant(), 'issue', $1::uuid, uuidv7(), 'updated',
                        'fields.' || (SELECT item_id FROM f), to_jsonb($3::float8), to_jsonb($4::float8),
                        'system', $5::timestamptz)
            )
            UPDATE issue SET fields = fields || jsonb_build_object((SELECT item_id::text FROM f), $4::float8)
            WHERE id = $1::uuid
            "#,
            &[&issue, key, old, new, at],
        )
        .await;
    }
}

struct Sprint {
    board: String,
    id: String,
}

/// Each day's date, whether worked, remaining, added, removed and completed.
fn days(burndown: &Value) -> Vec<(String, bool, Value, f64, f64, f64)> {
    burndown["days"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["date"].as_str().unwrap()[8..].to_owned(),
                d["working"].as_bool().unwrap(),
                d["remaining"].clone(),
                d["added"].as_f64().unwrap(),
                d["removed"].as_f64().unwrap(),
                d["completed"].as_f64().unwrap(),
            )
        })
        .collect()
}

#[tokio::test]
async fn points_burn_down_day_by_day_with_scope_changes_on_their_day() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let ([p1, p2, p3], sprint) = started_with_tickets(&api, &db, t, "points").await;

    // Done on the 10th; added on the 12th (Thursday); lowered from 5 to 3 on the 13th.
    changed(&db, t, p1, "status", "todo", "done", "2026-11-10T15:00:00+01:00").await;
    ok(
        admin(
            &api,
            t,
            Method::POST,
            &format!("/api/v1/boards/{}/backlog/moves", sprint.board),
        )
        .json(&json!({"issueId": p3, "sprintId": sprint.id})),
        204,
    )
    .await;
    exec(
        &db,
        t,
        "UPDATE sprint_issue SET added_at = '2026-11-12T10:00:00+01:00' WHERE issue_id = $1::uuid",
        &[&p3.to_string()],
    )
    .await;
    changed(&db, t, p2, "story_points", "5", "3", "2026-11-13T09:00:00+01:00").await;

    let burndown = ok(
        admin(
            &api,
            t,
            Method::GET,
            &format!("/api/v1/sprints/{}/burndown", sprint.id),
        ),
        200,
    )
    .await;
    assert_eq!(
        (&burndown["estimation"], &burndown["start"]),
        (&json!("points"), &json!(13.0))
    );
    let expected = [
        ("09", true, json!(13.0), 0.0, 0.0, 0.0),
        ("10", true, json!(5.0), 0.0, 0.0, 8.0),
        // Armistice: a public holiday of the tenant calendar.
        ("11", false, json!(5.0), 0.0, 0.0, 0.0),
        ("12", true, json!(8.0), 3.0, 0.0, 0.0),
        ("13", true, json!(6.0), 0.0, 2.0, 0.0),
        ("14", false, json!(6.0), 0.0, 0.0, 0.0),
        ("15", false, json!(6.0), 0.0, 0.0, 0.0),
    ];
    let all = days(&burndown);
    assert_eq!(all.len(), 12);
    for (got, want) in all.iter().zip(expected) {
        assert_eq!(
            (got.0.as_str(), got.1, &got.2, got.3, got.4, got.5),
            (want.0, want.1, &want.2, want.3, want.4, want.5)
        );
    }
    // The ideal line: 13 over 9 working days, flat on the holiday, zero at the end.
    let ideal: Vec<f64> = burndown["days"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["ideal"].as_f64().unwrap())
        .collect();
    assert!((ideal[0] - 13.0 * 8.0 / 9.0).abs() < 1e-9);
    assert_eq!(ideal[1], ideal[2]);
    assert_eq!(ideal[11], 0.0);
}

/// PLAT with three stories (8, 5 and 3 points; 16, 10 and 6 hours left),
/// the first two committed to a sprint started on 9 November.
async fn started_with_tickets(
    api: &TestApi,
    db: &TestDb,
    t: &SeedTenant,
    estimation: &str,
) -> ([Uuid; 3], Sprint) {
    let project = ok(
        admin(api, t, Method::POST, "/api/v1/nodes")
            .json(&json!({"type": "project", "name": "Identity platform", "key": "PLAT"})),
        201,
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let p1 = ticket(db, t, &project, 1, 8.0, 16.0).await;
    let p2 = ticket(db, t, &project, 2, 5.0, 10.0).await;
    let p3 = ticket(db, t, &project, 3, 3.0, 6.0).await;
    let sprint = started_on(api, db, t, &project, estimation, &[p1, p2]).await;
    ([p1, p2, p3], sprint)
}

/// A Scrum board on `project` estimated in `estimation`, its sprint from 9
/// to 20 November 2026 started on the 9th with `committed`, planned on the 6th.
async fn started_on(
    api: &TestApi,
    db: &TestDb,
    t: &SeedTenant,
    project: &str,
    estimation: &str,
    committed: &[Uuid],
) -> Sprint {
    let board = ok(
        admin(api, t, Method::POST, "/api/v1/boards").json(&json!({
            "nodeId": project, "name": "Platform Scrum", "kind": "scrum", "estimation": estimation,
            "filter": "project = PLAT", "columns": [{"name": "To do", "statuses": ["todo"]}], "quickFilters": []
        })),
        201,
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let id = ok(
        admin(api, t, Method::POST, &format!("/api/v1/boards/{board}/sprints")).json(&json!({})),
        201,
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for issue in committed {
        ok(
            admin(
                api,
                t,
                Method::POST,
                &format!("/api/v1/boards/{board}/backlog/moves"),
            )
            .json(&json!({"issueId": issue, "sprintId": id})),
            204,
        )
        .await;
    }
    ok(
        admin(api, t, Method::POST, &format!("/api/v1/sprints/{id}/start"))
            .header("if-match", "*")
            .json(&json!({"startDate": "2026-11-09", "endDate": "2026-11-20"})),
        200,
    )
    .await;
    exec(
        db,
        t,
        "UPDATE sprint SET started_at = '2026-11-09T08:00:00+01:00' WHERE id = $1::uuid",
        &[&id],
    )
    .await;
    exec(
        db,
        t,
        "UPDATE sprint_issue SET added_at = '2026-11-06T10:00:00+01:00' WHERE sprint_id = $1::uuid",
        &[&id],
    )
    .await;
    Sprint { board, id }
}

#[tokio::test]
async fn hours_burn_down_on_the_remaining_work_entered() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let ([p1, p2, _], sprint) = started_with_tickets(&api, &db, t, "hours").await;
    changed(&db, t, p1, "remaining", "16", "9.5", "2026-11-10T17:00:00+01:00").await;
    changed(&db, t, p2, "remaining", "10", "0", "2026-11-12T11:00:00+01:00").await;
    changed(&db, t, p2, "status", "todo", "done", "2026-11-12T11:00:01+01:00").await;

    let burndown = ok(
        admin(
            &api,
            t,
            Method::GET,
            &format!("/api/v1/sprints/{}/burndown", sprint.id),
        ),
        200,
    )
    .await;
    assert_eq!(
        (&burndown["estimation"], &burndown["start"]),
        (&json!("hours"), &json!(26.0))
    );
    let remaining: Vec<Value> = days(&burndown).into_iter().map(|d| d.2).take(4).collect();
    assert_eq!(
        remaining,
        [json!(26.0), json!(9.5 + 10.0), json!(19.5), json!(9.5)]
    );
}

#[tokio::test]
async fn only_a_started_sprint_has_a_burndown_which_readers_read_in_their_tenant() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (t, b) = (&db.tenant_a, &db.tenant_b);
    let ([_, _, _], sprint) = started_with_tickets(&api, &db, t, "points").await;
    let future = ok(
        admin(
            &api,
            t,
            Method::POST,
            &format!("/api/v1/boards/{}/sprints", sprint.board),
        )
        .json(&json!({})),
        201,
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, refused) = send(admin(
        &api,
        t,
        Method::GET,
        &format!("/api/v1/sprints/{future}/burndown"),
    ))
    .await;
    assert_eq!(
        (status, &refused["code"]),
        (409, &json!("sprint.not_started")),
        "{refused}"
    );

    // A reader of the project reads it.
    let account = db.add_member(t, TenantRole::Member).await.account_id;
    let role: Uuid =
        infra::sqlx::query_scalar("SELECT id FROM role WHERE tenant_id = $1 AND label ->> 'en' = 'Reader'")
            .bind(t.id)
            .fetch_one(&db.owner_pool)
            .await
            .unwrap();
    let node = ok(
        admin(&api, t, Method::GET, &format!("/api/v1/boards/{}", sprint.board)),
        200,
    )
    .await["node"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    ok(
        admin(&api, t, Method::POST, &format!("/api/v1/nodes/{node}/grants"))
            .json(&json!({"roleId": role, "accountId": account})),
        201,
    )
    .await;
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
    let (status, read) = send(
        api.anonymous(Method::GET, t, &format!("/api/v1/sprints/{}/burndown", sprint.id))
            .header("cookie", format!("mlbpp_session={}", opened.token)),
    )
    .await;
    assert_eq!((status, &read["start"]), (200, &json!(13.0)), "{read}");

    // Another tenant does not see it.
    let (status, hidden) = send(admin(
        &api,
        b,
        Method::GET,
        &format!("/api/v1/sprints/{}/burndown", sprint.id),
    ))
    .await;
    assert_eq!((status, &hidden["code"]), (404, &json!("not_found")), "{hidden}");
}
