//! Integration tests of `POST /api/v1/gantt` (L12-US02) and of milestones on
//! real PostgreSQL and Valkey: the tickets of a query grouped by project,
//! each project once with its summary, progress from the children or the
//! status, milestones, finish-to-start dependencies from the "blocks" and
//! "depends on" links, the projects in sight, tenant isolation, errors, the
//! 5,000-ticket cap; a milestone lasts one day; the lag, earliest start and
//! violation of each dependency in the organization's working days (L12-US04).

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeSet;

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

async fn grant(db: &TestDb, api: &TestApi, tenant: &SeedTenant, node: &str, label: &str, account: Uuid) {
    let role: Uuid =
        infra::sqlx::query_scalar("SELECT id FROM role WHERE tenant_id = $1 AND label ->> 'en' = $2")
            .bind(tenant.id)
            .bind(label)
            .fetch_one(&db.owner_pool)
            .await
            .unwrap();
    let path = format!("/api/v1/nodes/{node}/grants");
    let (status, granted) =
        send(admin(api, tenant, Method::POST, &path).json(&json!({"roleId": role, "accountId": account})))
            .await;
    assert_eq!(status, 201, "{granted}");
}

async fn node(api: &TestApi, tenant: &SeedTenant, body: Value) -> String {
    let (status, node) = send(admin(api, tenant, Method::POST, "/api/v1/nodes").json(&body)).await;
    assert_eq!(status, 201, "{node}");
    node["id"].as_str().unwrap().to_owned()
}

async fn type_id(api: &TestApi, tenant: &SeedTenant, code: &str, type_key: &str) -> Value {
    let (status, form) = send(admin(
        api,
        tenant,
        Method::GET,
        &format!("/api/v1/projects/{code}/issue-form"),
    ))
    .await;
    assert_eq!(status, 200, "{form}");
    form["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["key"] == type_key)
        .unwrap_or_else(|| panic!("no type {type_key} in {form}"))["id"]
        .clone()
}

/// Asks to create a ticket of `type_key` in `code`, with its dates and parent.
async fn try_create(
    api: &TestApi,
    tenant: &SeedTenant,
    code: &str,
    type_key: &str,
    summary: &str,
    dates: (Option<&str>, Option<&str>),
    parent: Option<&Value>,
) -> (u16, Value) {
    let body = json!({
        "typeId": type_id(api, tenant, code, type_key).await,
        "summary": summary,
        "startDate": dates.0,
        "dueDate": dates.1,
        "parentId": parent,
    });
    send(
        admin(
            api,
            tenant,
            Method::POST,
            &format!("/api/v1/projects/{code}/issues"),
        )
        .json(&body),
    )
    .await
}

async fn create(
    api: &TestApi,
    tenant: &SeedTenant,
    code: &str,
    type_key: &str,
    summary: &str,
    dates: (Option<&str>, Option<&str>),
    parent: Option<&Value>,
) -> Value {
    let (status, created) = try_create(api, tenant, code, type_key, summary, dates, parent).await;
    assert_eq!(status, 201, "{created}");
    created
}

async fn link(api: &TestApi, tenant: &SeedTenant, from: &str, relation: &str, to: &str) {
    let (status, made) = send(
        admin(api, tenant, Method::POST, &format!("/api/v1/issues/{from}/links"))
            .json(&json!({"relation": relation, "issue": to})),
    )
    .await;
    assert_eq!(status, 201, "{made}");
}

/// Puts the ticket `key` in the status `status` of its project's workflow,
/// straight in SQL: the Gantt only reads it.
async fn set_status(db: &TestDb, tenant: &SeedTenant, key: &str, status: &str) {
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let changed = infra::sqlx::query(
        "UPDATE issue i SET status_id = s.item_id
         FROM node n
         JOIN project_config_version v ON v.config_id = n.config_id AND v.state = 'published'
         JOIN workflow_status s ON s.version_id = v.id
         WHERE i.key = $1 AND n.id = i.project_id AND s.key = $2",
    )
    .bind(key)
    .bind(status)
    .execute(&mut *tx)
    .await
    .unwrap()
    .rows_affected();
    tx.commit().await.unwrap();
    assert_eq!(changed, 1, "{key} to {status}");
}

fn gantt_request(api: &TestApi, tenant: &SeedTenant, query: &str) -> reqwest::RequestBuilder {
    admin(api, tenant, Method::POST, "/api/v1/gantt").json(&json!({"query": query}))
}

async fn gantt(api: &TestApi, tenant: &SeedTenant, query: &str) -> Value {
    let (status, body) = send(gantt_request(api, tenant, query)).await;
    assert_eq!(status, 200, "{body}");
    body
}

fn values<'a>(list: &'a Value, field: &str) -> Vec<&'a str> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|item| item[field].as_str().unwrap())
        .collect()
}

fn row<'a>(gantt: &'a Value, key: &str) -> &'a Value {
    gantt["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["key"] == key)
        .unwrap_or_else(|| panic!("no row {key} in {gantt}"))
}

/// The dependencies as (predecessor key, successor key).
fn dependencies(gantt: &Value) -> BTreeSet<(String, String)> {
    let key_of = |id: &Value| {
        gantt["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == *id)
            .unwrap_or_else(|| panic!("dependency on a ticket not shown: {id}"))["key"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    gantt["dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (key_of(&d["predecessorId"]), key_of(&d["successorId"])))
        .collect()
}

fn pairs(items: &[(&str, &str)]) -> BTreeSet<(String, String)> {
    items
        .iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect()
}

/// A program PROG-X of two projects (their ids, after its own): PLAT (an epic with two stories, a
/// milestone, an undated task) and CRM (two tasks), linked across.
async fn program(api: &TestApi, db: &TestDb, tenant: &SeedTenant) -> (String, String, String) {
    let prog = node(
        api,
        tenant,
        json!({"type": "program", "name": "Transformation", "key": "PROG-X"}),
    )
    .await;
    let plat = node(
        api,
        tenant,
        json!({"type": "project", "name": "Identity platform", "key": "PLAT", "parentId": prog}),
    )
    .await;
    let crm = node(
        api,
        tenant,
        json!({"type": "project", "name": "Customer relations", "key": "CRM", "parentId": prog}),
    )
    .await;
    let epic = create(
        api,
        tenant,
        "PLAT",
        "epic",
        "OIDC",
        (Some("2027-01-04"), Some("2027-01-29")),
        None,
    )
    .await;
    create(
        api,
        tenant,
        "PLAT",
        "story",
        "Provider",
        (Some("2027-01-04"), Some("2027-01-08")),
        Some(&epic["id"]),
    )
    .await;
    create(
        api,
        tenant,
        "PLAT",
        "story",
        "Clients",
        (Some("2027-01-11"), Some("2027-01-15")),
        Some(&epic["id"]),
    )
    .await;
    create(
        api,
        tenant,
        "PLAT",
        "milestone",
        "Go live",
        (Some("2027-01-29"), Some("2027-01-29")),
        None,
    )
    .await;
    create(api, tenant, "PLAT", "task", "Someday", (None, None), None).await;
    create(
        api,
        tenant,
        "CRM",
        "task",
        "Import",
        (Some("2027-01-06"), Some("2027-01-12")),
        None,
    )
    .await;
    create(
        api,
        tenant,
        "CRM",
        "task",
        "Switch",
        (None, Some("2027-01-22")),
        None,
    )
    .await;
    set_status(db, tenant, "PLAT-2", "done").await;
    set_status(db, tenant, "PLAT-3", "in_progress").await;
    link(api, tenant, "PLAT-2", "blocks", "PLAT-3").await;
    link(api, tenant, "CRM-2", "depends_on", "PLAT-3").await;
    link(api, tenant, "PLAT-3", "relates_to", "CRM-1").await;
    (prog, plat, crm)
}

#[tokio::test]
async fn a_program_shows_each_project_once_with_progress_milestones_and_dependencies() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let (prog_x, _, _) = program(&api, &db, a).await;

    // By start: the projects interleave, each still comes once, in the
    // order of its first ticket, its tickets in the query's order.
    let chart = gantt(
        &api,
        a,
        "project IN descendantsOf(\"PROG-X\") ORDER BY start, key",
    )
    .await;
    assert_eq!(values(&chart["projects"], "key"), ["PLAT", "CRM"]);
    assert_eq!(
        values(&chart["rows"], "key"),
        ["PLAT-1", "PLAT-2", "PLAT-3", "PLAT-4", "PLAT-5", "CRM-1", "CRM-2"]
    );
    let plat = &chart["projects"][0];
    assert_eq!(
        (&plat["name"], &plat["start"], &plat["end"], &plat["progress"]),
        (
            &json!("Identity platform"),
            &json!("2027-01-04"),
            &json!("2027-01-29"),
            &json!(20)
        ),
        "one done of five"
    );
    let crm = &chart["projects"][1];
    assert_eq!(
        (&crm["start"], &crm["end"], &crm["progress"]),
        (&json!("2027-01-06"), &json!("2027-01-22"), &json!(0))
    );
    for key in ["PLAT-1", "PLAT-5"] {
        assert_eq!(row(&chart, key)["projectId"], plat["id"]);
    }
    assert_eq!(row(&chart, "CRM-2")["projectId"], crm["id"]);

    // Progress: the epic from its stories (one done, one in progress), the
    // others from their status.
    let progress: Vec<(&str, &Value)> = ["PLAT-1", "PLAT-2", "PLAT-3", "PLAT-4", "CRM-1"]
        .into_iter()
        .map(|key| (key, &row(&chart, key)["progress"]))
        .collect();
    assert_eq!(
        progress,
        [
            ("PLAT-1", &json!(50)),
            ("PLAT-2", &json!(100)),
            ("PLAT-3", &json!(50)),
            ("PLAT-4", &json!(0)),
            ("CRM-1", &json!(0))
        ]
    );
    let milestone = row(&chart, "PLAT-4");
    assert_eq!(
        (
            &milestone["milestone"],
            &milestone["type"]["key"],
            &milestone["startDate"],
            &milestone["dueDate"]
        ),
        (
            &json!(true),
            &json!("milestone"),
            &json!("2027-01-29"),
            &json!("2027-01-29")
        )
    );
    assert_eq!(row(&chart, "PLAT-1")["milestone"], false);
    let undated = row(&chart, "PLAT-5");
    assert_eq!(
        (&undated["startDate"], &undated["dueDate"]),
        (&Value::Null, &Value::Null)
    );

    // What rescheduling needs (L12-US03): the right to, each ticket's
    // version and how many assignments a move may take along.
    assert_eq!((&plat["canEdit"], &crm["canEdit"]), (&json!(true), &json!(true)));
    assert_eq!(row(&chart, "PLAT-1")["version"], 1);
    assert_eq!(row(&chart, "PLAT-1")["assignmentCount"], 0);
    let (status, resource) = send(
        admin(&api, a, Method::POST, "/api/v1/resources")
            .json(&json!({"kind": "generic", "displayName": "Nathan Roux"})),
    )
    .await;
    assert_eq!(status, 201, "{resource}");
    let (status, assigned) = send(
        admin(&api, a, Method::POST, "/api/v1/issues/PLAT-1/assignments").json(&json!({
            "resourceId": resource["id"],
            "segments": [{"start": "2027-01-04", "end": "2027-01-08", "mode": "hours_per_day", "value": 60}]
        })),
    )
    .await;
    assert_eq!(status, 201, "{assigned}");
    let again = gantt(&api, a, "project IN descendantsOf(\"PROG-X\") ORDER BY key").await;
    assert_eq!(row(&again, "PLAT-1")["assignmentCount"], 1);
    assert_eq!(row(&again, "PLAT-2")["assignmentCount"], 0);
    assert_eq!(row(&chart, "PLAT-3")["status"]["category"], "in_progress");
    assert_eq!(row(&chart, "PLAT-3")["summary"], "Clients");

    // "PLAT-2 blocks PLAT-3": PLAT-3 starts once PLAT-2 is finished; "CRM-2
    // depends on PLAT-3": CRM-2 starts once PLAT-3 is. "Relates to" is no
    // dependency.
    assert_eq!(
        dependencies(&chart),
        pairs(&[("PLAT-2", "PLAT-3"), ("PLAT-3", "CRM-2")])
    );
    assert_eq!(
        (&chart["truncated"], &chart["maxRows"]),
        (&json!(false), &json!(5000))
    );

    // A portfolio over PROG-X and PROG-Y, PLAT under both programs: PLAT
    // reached twice, shown once, its tickets once.
    let portfolio = node(
        &api,
        a,
        json!({"type": "portfolio", "name": "IT", "key": "PORTF-IT"}),
    )
    .await;
    let prog_y = node(
        &api,
        a,
        json!({"type": "program", "name": "Compliance", "key": "PROG-Y", "parentId": portfolio}),
    )
    .await;
    let parent_of = |child: &str, parent: &str, weight: u8| {
        admin(
            &api,
            a,
            Method::PUT,
            &format!("/api/v1/nodes/{child}/parents/{parent}"),
        )
        .json(&json!({"weightPercent": weight}))
    };
    let (status, linked) = send(parent_of(&prog_x, &portfolio, 100)).await;
    assert_eq!(status, 201, "{linked}");
    let (status, linked) = send(parent_of(plat["id"].as_str().unwrap(), &prog_y, 40)).await;
    assert_eq!(status, 201, "{linked}");
    let twice = gantt(
        &api,
        a,
        "project IN descendantsOf(\"PORTF-IT\") ORDER BY start, key",
    )
    .await;
    assert_eq!(values(&twice["projects"], "key"), ["PLAT", "CRM"]);
    assert_eq!(values(&twice["rows"], "key"), values(&chart["rows"], "key"));

    // Only the dependencies between tickets shown: without PLAT-3, none.
    let without = gantt(
        &api,
        a,
        "project IN descendantsOf(\"PROG-X\") AND key != PLAT-3 ORDER BY key",
    )
    .await;
    assert_eq!(dependencies(&without), pairs(&[]));
    // A project's summary is over its tickets shown.
    let crm_only = gantt(&api, a, "project = CRM AND key = CRM-1").await;
    assert_eq!(
        (&crm_only["projects"][0]["start"], &crm_only["projects"][0]["end"]),
        (&json!("2027-01-06"), &json!("2027-01-12"))
    );
    // Nothing matches: an empty Gantt.
    let empty = gantt(&api, a, "project = CRM AND key = CRM-99").await;
    assert_eq!(
        (&empty["projects"], &empty["rows"], &empty["dependencies"]),
        (&json!([]), &json!([]), &json!([]))
    );
}

#[tokio::test]
async fn members_see_only_their_projects_and_tenants_stay_apart() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let (_, plat, _) = program(&api, &db, a).await;
    let (lea, reader) = member(&db, &api, a).await;
    grant(&db, &api, a, &plat, "Reader", lea).await;

    // CRM out of sight: its tickets, its summary and the dependency on it.
    let (status, chart) = send(
        as_member(&api, a, &reader, Method::POST, "/api/v1/gantt")
            .json(&json!({"query": "project IN descendantsOf(\"PROG-X\") ORDER BY key"})),
    )
    .await;
    assert_eq!(status, 200, "{chart}");
    assert_eq!(values(&chart["projects"], "key"), ["PLAT"]);
    assert_eq!(
        values(&chart["rows"], "key"),
        ["PLAT-1", "PLAT-2", "PLAT-3", "PLAT-4", "PLAT-5"]
    );
    assert_eq!(dependencies(&chart), pairs(&[("PLAT-2", "PLAT-3")]));
    assert_eq!(
        chart["projects"][0]["canEdit"], false,
        "a reader reschedules nothing"
    );

    // Another tenant with its own PLAT: never alpha's tickets.
    node(
        &api,
        b,
        json!({"type": "project", "name": "Plateforme", "key": "PLAT"}),
    )
    .await;
    create(&api, b, "PLAT", "task", "Elsewhere", (None, None), None).await;
    let theirs = gantt(&api, b, "project = PLAT OR key IN (CRM-1, PLAT-2)").await;
    assert_eq!(values(&theirs["rows"], "summary"), ["Elsewhere"]);
    assert_eq!(theirs["dependencies"], json!([]));
}

#[tokio::test]
async fn requests_are_checked() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;

    let (status, invalid) = send(gantt_request(&api, a, "project = ")).await;
    assert_problem(status, &invalid, 400, "query.invalid");
    let (status, unknown) = send(gantt_request(&api, a, "colour = red")).await;
    assert_problem(status, &unknown, 400, "query.invalid");
    let (status, extra) = send(
        admin(&api, a, Method::POST, "/api/v1/gantt").json(&json!({"query": "key = A-1", "scale": "week"})),
    )
    .await;
    assert_eq!(status, 400, "{extra}");
    let (status, anonymous) = send(
        api.anonymous(Method::POST, a, "/api/v1/gantt")
            .json(&json!({"query": "key = A-1"})),
    )
    .await;
    assert_problem(status, &anonymous, 401, "unauthenticated");
}

#[tokio::test]
async fn beyond_five_thousand_tickets_the_gantt_is_truncated() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    node(
        &api,
        a,
        json!({"type": "project", "name": "Data lake", "key": "DATA"}),
    )
    .await;
    create(
        &api,
        a,
        "DATA",
        "task",
        "First",
        (Some("2027-01-04"), Some("2027-01-08")),
        None,
    )
    .await;
    // 5,000 more, straight in SQL.
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    infra::sqlx::query(
        "INSERT INTO issue (id, tenant_id, project_id, key_number, key, type_id, status_id, summary, priority,
                            created_at)
         SELECT uuidv7(), app_current_tenant(), i.project_id, n, 'DATA-' || n, i.type_id, i.status_id,
                'Ticket ' || n, i.priority, now()
         FROM issue i, generate_series(2, 5001) AS n
         WHERE i.key = 'DATA-1'",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let chart = gantt(&api, a, "project = DATA ORDER BY key").await;
    assert_eq!(
        (chart["rows"].as_array().unwrap().len(), &chart["truncated"]),
        (5000, &json!(true))
    );
    let fewer = gantt(&api, a, "project = DATA AND key != DATA-1").await;
    assert_eq!(
        (fewer["rows"].as_array().unwrap().len(), &fewer["truncated"]),
        (5000, &json!(false))
    );
}

#[tokio::test]
async fn a_milestone_lasts_one_day() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    node(
        &api,
        a,
        json!({"type": "project", "name": "Identity platform", "key": "PLAT"}),
    )
    .await;

    let (status, refused) = try_create(
        &api,
        a,
        "PLAT",
        "milestone",
        "Go live",
        (Some("2027-01-04"), Some("2027-01-08")),
        None,
    )
    .await;
    assert_problem(status, &refused, 400, "validation_failed");
    assert_eq!(
        refused["errors"],
        json!([{"field": "dueDate", "code": "milestone_one_day"}])
    );
    // One date, or the same twice: a day.
    create(
        &api,
        a,
        "PLAT",
        "milestone",
        "Go live",
        (None, Some("2027-01-29")),
        None,
    )
    .await;
    create(
        &api,
        a,
        "PLAT",
        "milestone",
        "Kick-off",
        (Some("2027-01-04"), Some("2027-01-04")),
        None,
    )
    .await;
    // Other types span days.
    create(
        &api,
        a,
        "PLAT",
        "task",
        "Build",
        (Some("2027-01-04"), Some("2027-01-08")),
        None,
    )
    .await;

    let edit = |key: &str, body: Value| {
        admin(&api, a, Method::PATCH, &format!("/api/v1/issues/{key}"))
            .header("if-match", "*")
            .json(&body)
    };
    let (status, refused) = send(edit("PLAT-1", json!({"startDate": "2027-01-27"}))).await;
    assert_problem(status, &refused, 400, "validation_failed");
    assert_eq!(
        refused["errors"],
        json!([{"field": "dueDate", "code": "milestone_one_day"}])
    );
    let (status, moved) = send(edit(
        "PLAT-2",
        json!({"startDate": "2027-01-11", "dueDate": "2027-01-11"}),
    ))
    .await;
    assert_eq!(
        (status, &moved["startDate"], &moved["dueDate"]),
        (200, &json!("2027-01-11"), &json!("2027-01-11")),
        "{moved}"
    );
    let (status, stretched) = send(edit("PLAT-3", json!({"dueDate": "2027-01-15"}))).await;
    assert_eq!(status, 200, "{stretched}");
}

#[tokio::test]
async fn dependencies_give_their_lag_earliest_start_and_violation_in_working_days() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    node(
        &api,
        a,
        json!({"type": "project", "name": "Identity platform", "key": "PLAT"}),
    )
    .await;
    let task = |summary: &'static str, start: Option<&'static str>, due: Option<&'static str>| {
        create(&api, a, "PLAT", "task", summary, (start, due), None)
    };
    // Design ends on Tuesday 4 May 2027; Ascension is Thursday 6 May.
    task("Design", Some("2027-04-26"), Some("2027-05-04")).await;
    task("Build", Some("2027-05-07"), Some("2027-05-14")).await;
    task("Test", Some("2027-05-10"), Some("2027-05-14")).await;
    task("Someday", None, None).await;
    task("Review", Some("2027-05-04"), Some("2027-05-06")).await;
    let lagged = |from: &str, relation: &str, to: &str, lag: i64| {
        admin(&api, a, Method::POST, &format!("/api/v1/issues/{from}/links"))
            .json(&json!({"relation": relation, "issue": to, "lagDays": lag}))
    };
    for (from, relation, to, lag) in [
        ("PLAT-1", "blocks", "PLAT-2", 2),
        ("PLAT-3", "depends_on", "PLAT-1", 2),
        ("PLAT-1", "blocks", "PLAT-4", 0),
        ("PLAT-1", "blocks", "PLAT-5", -1),
    ] {
        let (status, made) = send(lagged(from, relation, to, lag)).await;
        assert_eq!(status, 201, "{made}");
    }
    // (successor, lag, earliest start, violated)
    let read = |chart: &Value| -> Vec<(String, i64, Value, bool)> {
        let from_design = |id: &Value| row(chart, "PLAT-1")["id"] == *id;
        let mut found: Vec<(String, i64, Value, bool)> = chart["dependencies"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| {
                assert!(from_design(&d["predecessorId"]), "{d}");
                let successor = chart["rows"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["id"] == d["successorId"])
                    .unwrap();
                (
                    successor["key"].as_str().unwrap().to_owned(),
                    d["lagDays"].as_i64().unwrap(),
                    d["earliestStart"].clone(),
                    d["violated"].as_bool().unwrap(),
                )
            })
            .collect();
        found.sort_by(|x, y| x.0.cmp(&y.0));
        found
    };
    let expected = |rows: &[(&str, i64, &str, bool)]| -> Vec<(String, i64, Value, bool)> {
        rows.iter()
            .map(|(key, lag, earliest, violated)| ((*key).to_owned(), *lag, json!(earliest), *violated))
            .collect()
    };

    // +2 working days over Ascension: from Monday 10 May; Build starts on
    // Friday 7, too early. −1: Review may start on Design's last day.
    let chart = gantt(&api, a, "project = PLAT ORDER BY key").await;
    assert_eq!(
        read(&chart),
        expected(&[
            ("PLAT-2", 2, "2027-05-10", true),
            ("PLAT-3", 2, "2027-05-10", false),
            ("PLAT-4", 0, "2027-05-05", false),
            ("PLAT-5", -1, "2027-05-04", false),
        ])
    );

    // The organization closes on Wednesday 5 May: one more day for each.
    let (status, calendars) = send(admin(&api, a, Method::GET, "/api/v1/calendars")).await;
    assert_eq!(status, 200, "{calendars}");
    let organization = calendars["items"][0]["id"].as_str().unwrap().to_owned();
    let (status, closure) = send(
        admin(
            &api,
            a,
            Method::POST,
            &format!("/api/v1/calendars/{organization}/exceptions"),
        )
        .json(&json!({"day": "2027-05-05", "kind": "non_working", "label": "Closed"})),
    )
    .await;
    assert_eq!(status, 201, "{closure}");
    let chart = gantt(&api, a, "project = PLAT ORDER BY key").await;
    assert_eq!(
        read(&chart),
        expected(&[
            ("PLAT-2", 2, "2027-05-11", true),
            ("PLAT-3", 2, "2027-05-11", true),
            ("PLAT-4", 0, "2027-05-07", false),
            ("PLAT-5", -1, "2027-05-04", false),
        ])
    );
}
