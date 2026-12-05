//! Integration tests of rescheduling a ticket from the Gantt (L12-US03) on
//! real PostgreSQL and Valkey: a move taking its assignments along in
//! calendar or working days (French holidays), a resize leaving them
//! flagged, the version read (`If-Match`), all or nothing on an overload
//! with its resource named, forcing it with the permission, the preview,
//! permission denials, the history entry and tenant isolation.

#![allow(clippy::unwrap_used)]

mod common;

use common::{TestApi, json, multi};
use infra::accounts::TenantRole;
use infra::uuid::Uuid;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

type Session = (String, String);

async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
    json(request.send().await.unwrap()).await
}

fn assert_problem(status: u16, body: &Value, expected_status: u16, code: &str) {
    assert_eq!(status, expected_status, "{body}");
    assert_eq!(body["code"], code, "{body}");
}

fn admin(api: &TestApi, tenant: &SeedTenant, method: Method, path: &str) -> reqwest::RequestBuilder {
    api.request(method, tenant, path).header("accept-language", "en")
}

fn as_member(
    api: &TestApi,
    tenant: &SeedTenant,
    session: &Session,
    method: Method,
    path: &str,
) -> reqwest::RequestBuilder {
    api.anonymous(method, tenant, path)
        .header("accept-language", "en")
        .header("cookie", format!("mlbpp_session={}", session.0))
        .header("x-csrf-token", &session.1)
}

async fn get(api: &TestApi, tenant: &SeedTenant, path: &str) -> Value {
    let (status, body) = send(admin(api, tenant, Method::GET, path)).await;
    assert_eq!(status, 200, "{body}");
    body
}

async fn created(api: &TestApi, tenant: &SeedTenant, path: &str, body: Value) -> Value {
    let (status, created) = send(admin(api, tenant, Method::POST, path).json(&body)).await;
    assert_eq!(status, 201, "{path}: {created}");
    created
}

async fn member(db: &TestDb, api: &TestApi, tenant: &SeedTenant) -> (Uuid, Session) {
    let account_id = db.add_member(tenant, TenantRole::Member).await.account_id;
    let settings = common::session_settings();
    let opened = infra::sessions::SessionStore::new(
        api.valkey.clone(),
        api.key_prefix.clone(),
        infra::sessions::SessionLifetime {
            idle: settings.idle,
            max_age: settings.max_age,
        },
    )
    .create(account_id, tenant.id)
    .await
    .unwrap();
    (account_id, (opened.token, opened.session.csrf_token))
}

/// Grants `account` a role of `permissions` on the project PLAT.
async fn grant(api: &TestApi, tenant: &SeedTenant, project: &str, account: Uuid, permissions: Value) {
    let role = created(
        api,
        tenant,
        "/api/v1/tenant/roles",
        json!({"labelTranslations": {"fr": format!("Planificateur {account}"), "en": format!("Planner {account}")}, "permissions": permissions}),
    )
    .await;
    created(
        api,
        tenant,
        &format!("/api/v1/nodes/{project}/grants"),
        json!({"roleId": role["id"], "accountId": account}),
    )
    .await;
}

/// The project PLAT with PLAT-1 (16 to 27 November 2026) and the undated
/// PLAT-2 and PLAT-3; the project's id.
async fn plat(api: &TestApi, tenant: &SeedTenant) -> String {
    let node = created(
        api,
        tenant,
        "/api/v1/nodes",
        json!({"type": "project", "name": "Identity platform", "key": "PLAT"}),
    )
    .await;
    let form = get(api, tenant, "/api/v1/projects/PLAT/issue-form").await;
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
        "/api/v1/projects/PLAT/issues",
        json!({"typeId": story, "summary": "Account migration scripts", "startDate": "2026-11-16", "dueDate": "2026-11-27"}),
    )
    .await;
    for summary in ["Directory sync", "Audit export"] {
        created(
            api,
            tenant,
            "/api/v1/projects/PLAT/issues",
            json!({"typeId": story, "summary": summary}),
        )
        .await;
    }
    node["id"].as_str().unwrap().to_owned()
}

async fn resource(api: &TestApi, tenant: &SeedTenant, name: &str) -> String {
    created(
        api,
        tenant,
        "/api/v1/resources",
        json!({"kind": "generic", "displayName": name}),
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn segment(start: &str, end: &str, mode: &str, value: u32) -> Value {
    json!({"start": start, "end": end, "mode": mode, "value": value})
}

fn assignments(issue: &str) -> String {
    format!("/api/v1/issues/{issue}/assignments")
}

/// The ticket `key`'s version, as an `If-Match` value.
async fn version(api: &TestApi, tenant: &SeedTenant, key: &str) -> String {
    format!(
        "\"{}\"",
        get(api, tenant, &format!("/api/v1/issues/{key}")).await["version"]
    )
}

fn reschedule(key: &str) -> String {
    format!("/api/v1/issues/{key}/reschedule")
}

fn preview(key: &str) -> String {
    format!("/api/v1/issues/{key}/reschedule-preview")
}

/// Assigns `resource` to `issue` on `segments` (hours per day).
async fn assign(api: &TestApi, tenant: &SeedTenant, issue: &str, resource: &str, segments: Value) -> Value {
    created(
        api,
        tenant,
        &assignments(issue),
        json!({"resourceId": resource, "segments": segments, "force": true}),
    )
    .await
}

/// The segments of the ticket's assignment of `resource`, as (start, end).
async fn spans(api: &TestApi, tenant: &SeedTenant, issue: &str, resource: &str) -> Vec<(String, String)> {
    let list = get(api, tenant, &assignments(issue)).await;
    let item = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["resource"]["id"] == resource)
        .unwrap_or_else(|| panic!("{list}"))
        .clone();
    item["segments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["start"].as_str().unwrap().to_owned(),
                s["end"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn span(start: &str, end: &str) -> Vec<(String, String)> {
    vec![(start.to_owned(), end.to_owned())]
}

async fn dates(api: &TestApi, tenant: &SeedTenant, key: &str) -> (Value, Value) {
    let issue = get(api, tenant, &format!("/api/v1/issues/{key}")).await;
    (issue["startDate"].clone(), issue["dueDate"].clone())
}

#[tokio::test]
async fn a_move_takes_the_assignments_along_in_calendar_days_and_a_resize_leaves_them() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    plat(&api, a).await;
    let nathan = resource(&api, a, "Nathan Roux").await;
    assign(
        &api,
        a,
        "PLAT-1",
        &nathan,
        json!([segment("2026-11-16", "2026-11-20", "hours_per_day", 240)]),
    )
    .await;

    // No If-Match: 428; a stale one: 412, nothing changed.
    let body = json!({"startDate": "2026-11-23", "dueDate": "2026-12-04", "shift": "calendar_days"});
    let (status, problem) = send(admin(&api, a, Method::POST, &reschedule("PLAT-1")).json(&body)).await;
    assert_problem(status, &problem, 428, "precondition_required");
    let (status, problem) = send(
        admin(&api, a, Method::POST, &reschedule("PLAT-1"))
            .header("if-match", "\"99\"")
            .json(&body),
    )
    .await;
    assert_problem(status, &problem, 412, "precondition_failed");
    assert_eq!(
        dates(&api, a, "PLAT-1").await,
        (json!("2026-11-16"), json!("2026-11-27"))
    );

    // AC: moved a week, its segment moves a week, the same weekdays.
    let response = admin(&api, a, Method::POST, &reschedule("PLAT-1"))
        .header("if-match", version(&api, a, "PLAT-1").await)
        .json(&body)
        .send()
        .await
        .unwrap();
    let etag = response.headers()["etag"].to_str().unwrap().to_owned();
    let (status, moved) = json(response).await;
    assert_eq!(status, 200, "{moved}");
    assert_eq!(
        (&moved["startDate"], &moved["dueDate"]),
        (&json!("2026-11-23"), &json!("2026-12-04"))
    );
    assert_eq!(etag, format!("\"{}\"", moved["version"]));
    assert_eq!(
        spans(&api, a, "PLAT-1", &nathan).await,
        span("2026-11-23", "2026-11-27")
    );

    // The history keeps the offset and its unit, after the dates changed.
    let activity = get(&api, a, "/api/v1/issues/PLAT-1/activity").await;
    let entry = activity["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["action"] == "assignments_shifted")
        .unwrap_or_else(|| panic!("{activity}"));
    assert_eq!(
        (&entry["new"]["text"], &entry["old"]["text"]),
        (&json!("7"), &json!("calendar_days"))
    );
    assert!(
        activity["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["field"] == "startDate"),
        "{activity}"
    );

    // A resize asked to shift: refused; resized alone: the assignment stays,
    // flagged outside the ticket's dates.
    let resize = json!({"startDate": "2026-11-23", "dueDate": "2026-11-25", "shift": "calendar_days"});
    let (status, problem) = send(
        admin(&api, a, Method::POST, &reschedule("PLAT-1"))
            .header("if-match", "*")
            .json(&resize),
    )
    .await;
    assert_problem(status, &problem, 400, "validation_failed");
    assert_eq!(problem["errors"][0]["field"], "shift");
    assert_eq!(problem["errors"][0]["code"], "not_a_move");
    let (status, resized) = send(
        admin(&api, a, Method::POST, &reschedule("PLAT-1"))
            .header("if-match", "*")
            .json(&json!({"startDate": "2026-11-23", "dueDate": "2026-11-25"})),
    )
    .await;
    assert_eq!(
        (status, &resized["dueDate"]),
        (200, &json!("2026-11-25")),
        "{resized}"
    );
    assert_eq!(
        spans(&api, a, "PLAT-1", &nathan).await,
        span("2026-11-23", "2026-11-27")
    );
    let list = get(&api, a, &assignments("PLAT-1")).await;
    assert_eq!(list["items"][0]["outsideIssueDates"], true);

    // The ticket's own rules hold: a due date before its start is refused.
    let (status, problem) = send(
        admin(&api, a, Method::POST, &reschedule("PLAT-1"))
            .header("if-match", "*")
            .json(&json!({"startDate": "2026-11-30", "dueDate": "2026-11-25"})),
    )
    .await;
    assert_problem(status, &problem, 400, "validation_failed");

    // An undated ticket has nothing to shift by.
    let (status, problem) = send(
        admin(&api, a, Method::POST, &reschedule("PLAT-2"))
            .header("if-match", "*")
            .json(&json!({"startDate": null, "dueDate": null, "shift": "working_days"})),
    )
    .await;
    assert_problem(status, &problem, 400, "validation_failed");
    assert_eq!(problem["errors"][0]["code"], "no_dates");
}

#[tokio::test]
async fn working_days_skip_the_resources_holidays() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    plat(&api, a).await;
    let nathan = resource(&api, a, "Nathan Roux").await;
    assign(
        &api,
        a,
        "PLAT-1",
        &nathan,
        json!([segment("2026-11-16", "2026-11-20", "total_effort", 1500)]),
    )
    .await;

    // A week earlier over Wednesday 11 November (Armistice): 4 working days
    // back; the segment keeps its 5 working days, 9 to 16 November.
    let body = json!({"startDate": "2026-11-09", "dueDate": "2026-11-20", "shift": "working_days"});
    let (status, preview) = send(admin(&api, a, Method::POST, &preview("PLAT-1")).json(&body)).await;
    assert_eq!(status, 200, "{preview}");
    assert_eq!(
        (
            &preview["offsetDays"],
            &preview["assignmentCount"],
            &preview["canShift"]
        ),
        (&json!(-7), &json!(1), &json!(true))
    );
    assert_eq!(
        (
            &preview["assignments"][0]["newStart"],
            &preview["assignments"][0]["newEnd"]
        ),
        (&json!("2026-11-09"), &json!("2026-11-16"))
    );
    assert_eq!(preview["assignments"][0]["resourceName"], "Nathan Roux");
    assert_eq!(
        (&preview["overloads"], &preview["blocked"]),
        (&json!([]), &json!(false))
    );
    assert_eq!(
        spans(&api, a, "PLAT-1", &nathan).await,
        span("2026-11-16", "2026-11-20"),
        "unchanged"
    );

    let (status, moved) = send(
        admin(&api, a, Method::POST, &reschedule("PLAT-1"))
            .header("if-match", "*")
            .json(&body),
    )
    .await;
    assert_eq!(status, 200, "{moved}");
    assert_eq!(
        spans(&api, a, "PLAT-1", &nathan).await,
        span("2026-11-09", "2026-11-16")
    );
    let list = get(&api, a, &assignments("PLAT-1")).await;
    assert_eq!(list["items"][0]["segments"][0]["workingDays"], 5);
    assert_eq!(list["items"][0]["segments"][0]["value"], 1500);
    let activity = get(&api, a, "/api/v1/issues/PLAT-1/activity").await;
    assert!(
        activity["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "assignments_shifted"
                && e["old"]["text"] == "working_days"
                && e["new"]["text"] == "-7"),
        "{activity}"
    );
}

#[tokio::test]
async fn an_overload_refuses_the_whole_move_unless_forced_with_the_permission() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let project = plat(&api, a).await;
    let nathan = resource(&api, a, "Nathan Roux").await;
    let lea = resource(&api, a, "Léa Martin").await;
    assign(
        &api,
        a,
        "PLAT-1",
        &lea,
        json!([segment("2026-11-16", "2026-11-20", "hours_per_day", 120)]),
    )
    .await;
    assign(
        &api,
        a,
        "PLAT-1",
        &nathan,
        json!([segment("2026-11-16", "2026-11-20", "hours_per_day", 240)]),
    )
    .await;
    // 4 h already planned for Nathan on Wednesday 25 November.
    assign(
        &api,
        a,
        "PLAT-2",
        &nathan,
        json!([segment("2026-11-25", "2026-11-25", "hours_per_day", 240)]),
    )
    .await;

    let body = json!({"startDate": "2026-11-23", "dueDate": "2026-12-04", "shift": "calendar_days"});
    let expected = json!([{
        "date": "2026-11-25", "plannedMinutes": 480, "availableMinutes": 420, "limitMinutes": 420,
        "resourceId": nathan, "resourceName": "Nathan Roux"
    }]);

    // The preview shows it before saving.
    let (status, shown) = send(admin(&api, a, Method::POST, &preview("PLAT-1")).json(&body)).await;
    assert_eq!(status, 200, "{shown}");
    assert_eq!(shown["overloads"], expected);
    assert_eq!(
        (&shown["blocked"], &shown["forceable"], &shown["mode"]),
        (&json!(true), &json!(true), &json!("blocking"))
    );
    assert_eq!(shown["assignments"].as_array().unwrap().len(), 2);

    // Refused: neither the ticket nor any assignment moved.
    let (status, problem) = send(
        admin(&api, a, Method::POST, &reschedule("PLAT-1"))
            .header("if-match", "*")
            .json(&body),
    )
    .await;
    assert_problem(status, &problem, 409, "workload.overload");
    assert_eq!(problem["overload"]["days"], expected);
    assert_eq!(problem["overload"]["forceable"], true);
    assert_eq!(
        dates(&api, a, "PLAT-1").await,
        (json!("2026-11-16"), json!("2026-11-27"))
    );
    assert_eq!(
        spans(&api, a, "PLAT-1", &lea).await,
        span("2026-11-16", "2026-11-20")
    );
    assert_eq!(
        spans(&api, a, "PLAT-1", &nathan).await,
        span("2026-11-16", "2026-11-20")
    );

    // Dates only, the assignments staying: no overload to check.
    let (planner, session) = member(&db, &api, a).await;
    grant(&api, a, &project, planner, json!(["view", "edit"])).await;
    let (status, problem) = send(
        as_member(&api, a, &session, Method::POST, &reschedule("PLAT-1"))
            .header("if-match", "*")
            .json(&body),
    )
    .await;
    assert_problem(status, &problem, 403, "permission.denied");
    let (status, problem) =
        send(as_member(&api, a, &session, Method::POST, &preview("PLAT-1")).json(&body)).await;
    assert_problem(status, &problem, 403, "permission.denied");
    let (status, shown) = send(
        as_member(&api, a, &session, Method::POST, &preview("PLAT-1"))
            .json(&json!({"startDate": "2026-11-23", "dueDate": "2026-12-04"})),
    )
    .await;
    assert_eq!(status, 200, "{shown}");
    assert_eq!(
        (
            &shown["canShift"],
            &shown["assignmentCount"],
            &shown["assignments"]
        ),
        (&json!(false), &json!(2), &json!([]))
    );

    // A planner who assigns but may not force: refused, and may not force.
    let (assigner, assigner_session) = member(&db, &api, a).await;
    grant(
        &api,
        a,
        &project,
        assigner,
        json!(["view", "edit", "assign_resources"]),
    )
    .await;
    let (status, problem) = send(
        as_member(&api, a, &assigner_session, Method::POST, &reschedule("PLAT-1"))
            .header("if-match", "*")
            .json(&body),
    )
    .await;
    assert_problem(status, &problem, 409, "workload.overload");
    assert_eq!(problem["overload"]["forceable"], false);
    let mut forced = body.clone();
    forced["force"] = json!(true);
    let (status, problem) = send(
        as_member(&api, a, &assigner_session, Method::POST, &reschedule("PLAT-1"))
            .header("if-match", "*")
            .json(&forced),
    )
    .await;
    assert_problem(status, &problem, 403, "permission.denied");

    // Forced by an admin: everything moves, the forced overload traced once.
    let (status, moved) = send(
        admin(&api, a, Method::POST, &reschedule("PLAT-1"))
            .header("if-match", "*")
            .json(&forced),
    )
    .await;
    assert_eq!(status, 200, "{moved}");
    assert_eq!(
        spans(&api, a, "PLAT-1", &lea).await,
        span("2026-11-23", "2026-11-27")
    );
    assert_eq!(
        spans(&api, a, "PLAT-1", &nathan).await,
        span("2026-11-23", "2026-11-27")
    );
    let page = get(&api, a, "/api/v1/tenant/forced-overloads").await;
    let traced: Vec<&Value> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["issueKey"] == "PLAT-1")
        .collect();
    assert_eq!(traced.len(), 1, "{page}");
    assert_eq!(traced[0]["resourceName"], "Nathan Roux");

    // Another tenant sees no such ticket.
    let (status, problem) = send(
        admin(&api, &db.tenant_b, Method::POST, &reschedule("PLAT-1"))
            .header("if-match", "*")
            .json(&body),
    )
    .await;
    assert_problem(status, &problem, 404, "not_found");
    let (status, problem) =
        send(admin(&api, &db.tenant_b, Method::POST, &preview("PLAT-1")).json(&body)).await;
    assert_problem(status, &problem, 404, "not_found");
}

#[tokio::test]
async fn editing_alone_moves_the_dates_and_a_viewer_moves_nothing() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let project = plat(&api, a).await;
    let nathan = resource(&api, a, "Nathan Roux").await;
    assign(
        &api,
        a,
        "PLAT-1",
        &nathan,
        json!([segment("2026-11-16", "2026-11-20", "hours_per_day", 240)]),
    )
    .await;
    let body = json!({"startDate": "2026-11-23", "dueDate": "2026-12-04"});

    let (viewer, viewer_session) = member(&db, &api, a).await;
    grant(&api, a, &project, viewer, json!(["view"])).await;
    let (status, problem) = send(
        as_member(&api, a, &viewer_session, Method::POST, &reschedule("PLAT-1"))
            .header("if-match", "*")
            .json(&body),
    )
    .await;
    assert_problem(status, &problem, 403, "permission.denied");

    let (editor, editor_session) = member(&db, &api, a).await;
    grant(&api, a, &project, editor, json!(["view", "edit"])).await;
    let (status, moved) = send(
        as_member(&api, a, &editor_session, Method::POST, &reschedule("PLAT-1"))
            .header("if-match", "*")
            .json(&body),
    )
    .await;
    assert_eq!(status, 200, "{moved}");
    assert_eq!(
        dates(&api, a, "PLAT-1").await,
        (json!("2026-11-23"), json!("2026-12-04"))
    );
    assert_eq!(
        spans(&api, a, "PLAT-1", &nathan).await,
        span("2026-11-16", "2026-11-20")
    );
    let activity = get(&api, a, "/api/v1/issues/PLAT-1/activity").await;
    assert!(
        !activity["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "assignments_shifted"),
        "{activity}"
    );
}
