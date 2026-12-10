//! Integration tests of `POST /api/v1/search/aggregate` (L14-US02) on real
//! PostgreSQL and Valkey: counts per value of system fields (statuses in
//! their order with their category and label, priorities, people with the
//! empty bucket, dates per period), of custom fields (lists counted in
//! each value, numbers per range, checkboxes), the biggest buckets and the
//! others, the projects in sight (confidential ones), tenant isolation, and
//! the errors.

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

fn count_request(
    api: &TestApi,
    tenant: &SeedTenant,
    language: &str,
    body: &Value,
) -> reqwest::RequestBuilder {
    api.request(Method::POST, tenant, "/api/v1/search/aggregate")
        .header("accept-language", language)
        .json(body)
}

async fn count(api: &TestApi, tenant: &SeedTenant, body: Value) -> Value {
    let (status, counts) = send(count_request(api, tenant, "en", &body)).await;
    assert_eq!(status, 200, "{body}: {counts}");
    counts
}

/// `(value, label, count)` of each bucket.
fn buckets(counts: &Value) -> Vec<(Value, String, i64)> {
    counts["buckets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| {
            (
                b["value"].clone(),
                b["label"].as_str().unwrap().to_owned(),
                b["count"].as_i64().unwrap(),
            )
        })
        .collect()
}

async fn node(api: &TestApi, tenant: &SeedTenant, body: Value) -> Uuid {
    let (status, node) = send(api.request(Method::POST, tenant, "/api/v1/nodes").json(&body)).await;
    assert_eq!(status, 201, "{node}");
    node["id"].as_str().unwrap().parse().unwrap()
}

/// `count` tickets of `project` straight in SQL, numbered from `first`, in
/// rotation: statuses todo, in_progress, in_review, done (`n % 4`);
/// priorities lowest to highest (`n % 5`); `assignees` then nobody; due in
/// `n` days but none when `n % 3 = 0`.
async fn seed(
    db: &TestDb,
    tenant: &SeedTenant,
    project: Uuid,
    key: &str,
    first: i32,
    count: i32,
    assignees: &[Uuid],
) {
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    infra::sqlx::query(
        r#"
        INSERT INTO issue (id, tenant_id, project_id, key_number, key, type_id, status_id, summary, priority,
                           assignee_id, due_date)
        SELECT uuidv7(), app_current_tenant(), $1, n, $2 || '-' || n,
               (SELECT t.item_id FROM issue_type t JOIN project_config_version v ON v.id = t.version_id
                AND v.state = 'published' WHERE t.key = 'task' LIMIT 1),
               (SELECT s.item_id FROM workflow_status s JOIN project_config_version v ON v.id = s.version_id
                AND v.state = 'published' WHERE s.key = (ARRAY['todo', 'in_progress', 'in_review', 'done'])[n % 4 + 1]
                LIMIT 1),
               'Ticket ' || n,
               (ARRAY['lowest', 'low', 'medium', 'high', 'highest'])[n % 5 + 1],
               ($5::uuid[])[n % (cardinality($5::uuid[]) + 1)],
               CASE WHEN n % 3 = 0 THEN NULL ELSE DATE '2026-12-07' + n END
        FROM generate_series($3::int, $3::int + $4::int - 1) AS n
        "#,
    )
    .bind(project)
    .bind(key)
    .bind(first)
    .bind(count)
    .bind(assignees)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn system_fields_count_in_their_order_with_labels_in_the_language_asked() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let me = api.session(a).member.account_id;
    let plat = node(
        &api,
        a,
        json!({"type": "project", "name": "Platform", "key": "PLAT"}),
    )
    .await;
    // PLAT-1 to PLAT-8: two of each status; odd ones mine, even ones nobody's.
    seed(&db, a, plat, "PLAT", 1, 8, &[me]).await;

    let statuses = count(
        &api,
        a,
        json!({"query": "project = PLAT", "groupBy": {"field": "status"}}),
    )
    .await;
    assert_eq!(
        buckets(&statuses),
        [
            (json!("todo"), "To do".to_owned(), 2),
            (json!("in_progress"), "In progress".to_owned(), 2),
            (json!("in_review"), "In review".to_owned(), 2),
            (json!("done"), "Done".to_owned(), 2),
        ],
        "in the workflow's order: {statuses}"
    );
    let categories: Vec<&Value> = statuses["buckets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| &b["category"])
        .collect();
    assert_eq!(
        categories,
        [
            &json!("todo"),
            &json!("in_progress"),
            &json!("in_progress"),
            &json!("done")
        ]
    );
    assert_eq!(
        (
            &statuses["field"],
            &statuses["total"],
            &statuses["others"],
            &statuses["ordered"]
        ),
        (&json!("status"), &json!(8), &json!(0), &json!(true))
    );

    // In French, the status categories.
    let (status, french) = send(count_request(
        &api,
        a,
        "fr",
        &json!({"query": "", "groupBy": {"field": "statusCategory"}}),
    ))
    .await;
    assert_eq!(status, 200, "{french}");
    assert_eq!(
        buckets(&french),
        [
            (json!("todo"), "À faire".to_owned(), 2),
            (json!("in_progress"), "En cours".to_owned(), 4),
            (json!("done"), "Terminé".to_owned(), 2),
        ]
    );

    // Priorities from the highest; n % 5 gives low, medium, high, highest,
    // lowest in turn from PLAT-1.
    let priorities = count(&api, a, json!({"groupBy": {"field": "priority"}})).await;
    assert_eq!(
        buckets(&priorities),
        [
            (json!("highest"), "Highest".to_owned(), 1),
            (json!("high"), "High".to_owned(), 2),
            (json!("medium"), "Medium".to_owned(), 2),
            (json!("low"), "Low".to_owned(), 2),
            (json!("lowest"), "Lowest".to_owned(), 1),
        ]
    );

    // People, the biggest first, the unassigned in the empty bucket: not
    // done are PLAT-1, 2, 4, 5, 6 and 8, of which 1 and 5 are mine.
    let name: String = infra::sqlx::query_scalar("SELECT display_name FROM account WHERE id = $1")
        .bind(me)
        .fetch_one(&db.owner_pool)
        .await
        .unwrap();
    let people = count(
        &api,
        a,
        json!({"query": "statusCategory != done", "groupBy": {"field": "assignee"}}),
    )
    .await;
    assert_eq!(
        buckets(&people),
        [
            (Value::Null, "None".to_owned(), 4),
            (json!(me.to_string()), name, 2)
        ],
        "{people}"
    );
    assert_eq!(people["ordered"], false);

    // Due dates per week (from Monday 2026-12-07): PLAT-1, 2, 4, 5 that
    // week, 7 and 8 the next; 3 and 6 have none (last). Two buckets: the
    // biggest two, in their order, the rest added up.
    let weeks = count(
        &api,
        a,
        json!({"groupBy": {"field": "due", "period": "week"}, "limit": 2}),
    )
    .await;
    assert_eq!(
        buckets(&weeks),
        [
            (json!("2026-12-07"), "2026-12-07".to_owned(), 4),
            (json!("2026-12-14"), "2026-12-14".to_owned(), 2),
        ],
        "{weeks}"
    );
    assert_eq!(
        (weeks["others"].clone(), weeks["period"].clone()),
        (json!(2), json!("week"))
    );
    let months = count(&api, a, json!({"groupBy": {"field": "due", "period": "month"}})).await;
    assert_eq!(
        buckets(&months),
        [
            (json!("2026-12-01"), "2026-12-01".to_owned(), 6),
            (Value::Null, "None".to_owned(), 2),
        ]
    );
    let created = count(&api, a, json!({"groupBy": {"field": "created", "period": "day"}})).await;
    assert_eq!(created["total"], 8);
    assert_eq!(
        created["buckets"].as_array().unwrap().len(),
        1,
        "all created today: {created}"
    );
}

#[tokio::test]
async fn custom_fields_count_per_list_value_range_and_tick() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let plat = node(
        &api,
        a,
        json!({"type": "project", "name": "Platform", "key": "PLAT"}),
    )
    .await;

    // A configuration with a component list (several values), story points
    // and a "blocked" checkbox, for PLAT.
    let (status, config) = send(
        api.request(Method::POST, a, "/api/v1/project-configs")
            .json(&json!({"nameTranslations": {"en": "Software"}})),
    )
    .await;
    assert_eq!(status, 201, "{config}");
    let base = format!("/api/v1/project-configs/{}", config["id"].as_str().unwrap());
    for body in [
        json!({"key": "component", "labelTranslations": {"en": "Component"}, "kind": "multi_select", "allTypes": true,
        "options": {"values": [
            {"labelTranslations": {"fr": "Annuaire", "en": "Directory"}},
            {"labelTranslations": {"fr": "Messagerie", "en": "Mail"}},
        ]}}),
        json!({"key": "points", "labelTranslations": {"en": "Points"}, "kind": "number", "allTypes": true}),
        json!({"key": "blocked", "labelTranslations": {"en": "Blocked"}, "kind": "checkbox", "allTypes": true}),
        json!({"key": "notes", "labelTranslations": {"en": "Notes"}, "kind": "short_text", "allTypes": true}),
    ] {
        let (status, field) = send(
            api.request(Method::POST, a, &format!("{base}/fields"))
                .json(&body),
        )
        .await;
        assert_eq!(status, 201, "{field}");
    }
    let (status, published) = send(
        api.request(Method::POST, a, &format!("{base}/publish"))
            .header("if-match", "*"),
    )
    .await;
    assert_eq!(status, 200, "{published}");
    let (status, moved) = send(
        api.request(Method::PUT, a, &format!("/api/v1/nodes/{plat}/configuration"))
            .json(&json!({"configId": config["id"]})),
    )
    .await;
    assert_eq!(status, 200, "{moved}");
    seed(&db, a, plat, "PLAT", 1, 4, &[]).await;

    // The item ids of the fields and of the list values.
    let item = |key: &'static str| {
        let db = &db;
        async move {
            infra::sqlx::query_scalar::<_, Uuid>(
                "SELECT f.item_id FROM field_def f JOIN project_config_version v ON v.id = f.version_id \
                 AND v.state = 'published' WHERE f.tenant_id = $1 AND f.key = $2",
            )
            .bind(db.tenant_a.id)
            .bind(key)
            .fetch_one(&db.owner_pool)
            .await
            .unwrap()
        }
    };
    let (component, points, blocked) = (
        item("component").await,
        item("points").await,
        item("blocked").await,
    );
    let values: Vec<String> = infra::sqlx::query_scalar(
        "SELECT v ->> 'id' FROM field_def f JOIN project_config_version cv ON cv.id = f.version_id \
         AND cv.state = 'published', jsonb_array_elements(f.options -> 'values') v \
         WHERE f.tenant_id = $1 AND f.key = 'component' ORDER BY v ->> 'id'",
    )
    .bind(a.id)
    .fetch_all(&db.owner_pool)
    .await
    .unwrap();
    assert_eq!(values.len(), 2, "{values:?}");
    let labels: Vec<String> = infra::sqlx::query_scalar(
        "SELECT v -> 'label' ->> 'en' FROM field_def f JOIN project_config_version cv ON cv.id = f.version_id \
         AND cv.state = 'published', jsonb_array_elements(f.options -> 'values') v \
         WHERE f.tenant_id = $1 AND f.key = 'component' ORDER BY v ->> 'id'",
    )
    .bind(a.id)
    .fetch_all(&db.owner_pool)
    .await
    .unwrap();
    // PLAT-1: both components, 3 points, blocked; PLAT-2: the first, 12.5
    // points; PLAT-3: the first, 14 points, not blocked; PLAT-4: nothing.
    let fields = [
        json!({component.to_string(): [values[0], values[1]], points.to_string(): 3, blocked.to_string(): true}),
        json!({component.to_string(): [values[0]], points.to_string(): 12.5}),
        json!({component.to_string(): [values[0]], points.to_string(): 14, blocked.to_string(): false}),
        json!({}),
    ];
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    for (n, fields) in fields.iter().enumerate() {
        let updated = infra::sqlx::query("UPDATE issue SET fields = $1 WHERE key = $2")
            .bind(fields)
            .bind(format!("PLAT-{}", n + 1))
            .execute(&mut *tx)
            .await
            .unwrap();
        assert_eq!(updated.rows_affected(), 1);
    }
    tx.commit().await.unwrap();

    let components = count(&api, a, json!({"groupBy": {"field": "component"}})).await;
    assert_eq!(
        buckets(&components),
        [
            (json!(values[0]), labels[0].clone(), 3),
            (json!(values[1]), labels[1].clone(), 1),
            (Value::Null, "None".to_owned(), 1),
        ],
        "a ticket counts in each of its values: {components}"
    );
    assert_eq!(components["total"], 4);

    let ranges = count(&api, a, json!({"groupBy": {"field": "points", "width": 10}})).await;
    assert_eq!(
        buckets(&ranges),
        [
            (json!("0"), "0".to_owned(), 1),
            (json!("10"), "10".to_owned(), 2),
            (Value::Null, "None".to_owned(), 1),
        ],
        "{ranges}"
    );
    assert_eq!(ranges["width"], 10.0);

    let ticks = count(&api, a, json!({"groupBy": {"field": "BLOCKED"}})).await;
    assert_eq!(
        buckets(&ticks),
        [
            (json!("true"), "Yes".to_owned(), 1),
            (json!("false"), "No".to_owned(), 3)
        ],
        "unticked when never set: {ticks}"
    );

    // Texts do not group; a number needs its width.
    for (body, field, code) in [
        (
            json!({"groupBy": {"field": "notes"}}),
            "groupBy.field",
            "not_groupable",
        ),
        (
            json!({"groupBy": {"field": "points"}}),
            "groupBy.width",
            "required",
        ),
        (
            json!({"groupBy": {"field": "nope"}}),
            "groupBy.field",
            "unknown_field",
        ),
    ] {
        let (status, problem) = send(count_request(&api, a, "en", &body)).await;
        assert_eq!(status, 400, "{body}: {problem}");
        assert_eq!(problem["errors"][0]["field"], field, "{problem}");
        assert_eq!(problem["errors"][0]["code"], code, "{problem}");
    }
}

#[tokio::test]
async fn members_count_only_the_tickets_they_see_and_tenants_stay_apart() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let hr = node(
        &api,
        a,
        json!({"type": "portfolio", "name": "Human resources", "key": "PORTF-HR"}),
    )
    .await;
    let pay = node(
        &api,
        a,
        json!({"type": "project", "name": "Payroll", "key": "PAY", "parentId": hr}),
    )
    .await;
    let secret = node(
        &api,
        a,
        json!({"type": "project", "name": "Restructuring", "key": "SECRET", "parentId": hr}),
    )
    .await;
    let (status, body) = send(
        api.request(Method::PUT, a, &format!("/api/v1/nodes/{secret}/confidentiality"))
            .header("if-match", "*")
            .json(&json!({"confidential": true})),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    seed(&db, a, pay, "PAY", 1, 2, &[]).await;
    seed(&db, a, secret, "SECRET", 1, 3, &[]).await;
    let member = db.add_member(a, TenantRole::Member).await;
    let reader: Uuid =
        infra::sqlx::query_scalar("SELECT id FROM role WHERE tenant_id = $1 AND label ->> 'en' = 'Reader'")
            .bind(a.id)
            .fetch_one(&db.owner_pool)
            .await
            .unwrap();
    let (status, body) = send(
        api.request(Method::POST, a, &format!("/api/v1/nodes/{hr}/grants"))
            .json(&json!({"roleId": reader, "accountId": member.account_id})),
    )
    .await;
    assert_eq!(status, 201, "{body}");
    let session = infra::sessions::SessionStore::new(
        api.valkey.clone(),
        api.key_prefix.clone(),
        infra::sessions::SessionLifetime {
            idle: common::session_settings().idle,
            max_age: common::session_settings().max_age,
        },
    )
    .create(member.account_id, a.id)
    .await
    .unwrap();
    let body = json!({"query": "project IN descendantsOf(\"PORTF-HR\")", "groupBy": {"field": "project"}});
    let (status, counts) = send(
        api.anonymous(Method::POST, a, "/api/v1/search/aggregate")
            .header("cookie", format!("mlbpp_session={}", session.token))
            .header("x-csrf-token", &session.session.csrf_token)
            .json(&body),
    )
    .await;
    assert_eq!(status, 200, "{counts}");
    assert_eq!(
        (buckets(&counts), counts["total"].clone()),
        (vec![(json!(pay.to_string()), "Payroll".to_owned(), 2)], json!(2)),
        "not the confidential project"
    );
    let everything = count(&api, a, body.clone()).await;
    assert_eq!(
        buckets(&everything),
        [
            (json!(secret.to_string()), "Restructuring".to_owned(), 3),
            (json!(pay.to_string()), "Payroll".to_owned(), 2),
        ],
        "the tenant admin sees it"
    );

    // Tenant B counts its own tickets only.
    let pay_b = node(&api, b, json!({"type": "project", "name": "Paie", "key": "PAY"})).await;
    seed(&db, b, pay_b, "PAY", 7, 1, &[]).await;
    let theirs = count(&api, b, json!({"groupBy": {"field": "project"}})).await;
    assert_eq!(
        buckets(&theirs),
        [(json!(pay_b.to_string()), "Paie".to_owned(), 1)]
    );
}

#[tokio::test]
async fn a_count_that_cannot_run_answers_problem_details() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    for (body, field, code) in [
        (
            json!({"groupBy": {"field": "summary"}}),
            "groupBy.field",
            "not_groupable",
        ),
        (json!({"groupBy": {"field": "due"}}), "groupBy.period", "required"),
        (
            json!({"groupBy": {"field": "due", "period": "year"}}),
            "groupBy.period",
            "not_allowed",
        ),
        (
            json!({"groupBy": {"field": "status", "period": "day"}}),
            "groupBy.period",
            "not_allowed",
        ),
        (
            json!({"groupBy": {"field": "status", "width": 2}}),
            "groupBy.width",
            "not_allowed",
        ),
        (
            json!({"groupBy": {"field": "status"}, "limit": 0}),
            "limit",
            "out_of_range",
        ),
        (
            json!({"groupBy": {"field": "status"}, "limit": 51}),
            "limit",
            "out_of_range",
        ),
    ] {
        let (status, problem) = send(count_request(&api, a, "en", &body)).await;
        assert_eq!(status, 400, "{body}: {problem}");
        assert_eq!(problem["code"], "validation_failed", "{problem}");
        assert_eq!(problem["errors"][0]["field"], field, "{body}: {problem}");
        assert_eq!(problem["errors"][0]["code"], code, "{body}: {problem}");
    }
    let (status, problem) = send(count_request(
        &api,
        a,
        "en",
        &json!({"query": "status = ", "groupBy": {"field": "status"}}),
    ))
    .await;
    assert_eq!(status, 400, "{problem}");
    assert_eq!(problem["code"], "query.invalid");
    assert_eq!(problem["query"]["reason"], "syntax");
    let (status, problem) = send(count_request(&api, a, "en", &json!({"query": "", "groupBy": {}}))).await;
    assert_eq!(status, 400, "{problem}");
    let (status, _) = send(
        api.anonymous(Method::POST, a, "/api/v1/search/aggregate")
            .json(&json!({"groupBy": {"field": "status"}})),
    )
    .await;
    assert_eq!(status, 401);
}
