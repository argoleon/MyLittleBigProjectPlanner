//! Integration tests of the searches through the history and the links of
//! tickets (P03-US01, P03-US02) on real PostgreSQL and Valkey: what a ticket
//! was, each qualifier of a change, fields without a history refused, links
//! in both directions, former keys, projects out of sight, tenant isolation.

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

/// A request of the tenant admin, or of `session`.
fn request(
    api: &TestApi,
    tenant: &SeedTenant,
    session: Option<&Session>,
    method: Method,
    path: &str,
) -> reqwest::RequestBuilder {
    match session {
        None => api.request(method, tenant, path),
        Some((token, csrf)) => api
            .anonymous(method, tenant, path)
            .header("cookie", format!("mlbpp_session={token}"))
            .header("x-csrf-token", csrf),
    }
    .header("accept-language", "en")
}

/// The answer to a request that must succeed.
async fn done(
    api: &TestApi,
    tenant: &SeedTenant,
    session: Option<&Session>,
    method: Method,
    path: &str,
    body: Value,
) -> Value {
    let request = request(api, tenant, session, method, path).header("if-match", "*");
    let request = if body.is_null() {
        request
    } else {
        request.json(&body)
    };
    let (status, answer) = send(request).await;
    assert!((200..300).contains(&status), "{path}: {status} {answer}");
    answer
}

async fn get(api: &TestApi, tenant: &SeedTenant, path: &str) -> Value {
    done(api, tenant, None, Method::GET, path, Value::Null).await
}

/// The keys `query` finds, in order, and its total checked against them.
async fn found_by(api: &TestApi, tenant: &SeedTenant, session: Option<&Session>, query: &str) -> Vec<String> {
    let body = json!({"query": format!("{query} ORDER BY key")});
    let page = done(api, tenant, session, Method::POST, "/api/v1/search", body).await;
    let keys: Vec<String> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["key"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(page["total"], keys.len(), "{query}: {page}");
    keys
}

async fn assert_found(api: &TestApi, tenant: &SeedTenant, cases: &[(&str, &[&str])]) {
    for (query, expected) in cases {
        assert_eq!(found_by(api, tenant, None, query).await, *expected, "{query}");
    }
}

async fn project(api: &TestApi, tenant: &SeedTenant, code: &str) -> String {
    let body = json!({"type": "project", "name": code, "key": code});
    let node = done(api, tenant, None, Method::POST, "/api/v1/nodes", body).await;
    node["id"].as_str().unwrap().to_owned()
}

/// Creates a ticket of type `type_key`; its key.
async fn create(api: &TestApi, tenant: &SeedTenant, code: &str, type_key: &str, summary: &str) -> String {
    let form = get(api, tenant, &format!("/api/v1/projects/{code}/issue-form")).await;
    let types = form["types"].as_array().unwrap();
    let kind = types.iter().find(|t| t["key"] == type_key).unwrap();
    let body = json!({"summary": summary, "typeId": kind["id"]});
    let path = format!("/api/v1/projects/{code}/issues");
    let issue = done(api, tenant, None, Method::POST, &path, body).await;
    issue["key"].as_str().unwrap().to_owned()
}

/// Edits the ticket `issue`.
async fn edit(api: &TestApi, tenant: &SeedTenant, session: Option<&Session>, issue: &str, body: Value) {
    let path = format!("/api/v1/issues/{issue}");
    done(api, tenant, session, Method::PATCH, &path, body).await;
}

/// Takes the ticket `issue` through the statuses `to`, one after the other.
async fn walk(api: &TestApi, tenant: &SeedTenant, session: Option<&Session>, issue: &str, to: &[&str]) {
    let path = format!("/api/v1/issues/{issue}/transitions");
    for status in to {
        let list = done(api, tenant, session, Method::GET, &path, Value::Null).await;
        let transition = list
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["toStatus"]["key"] == *status)
            .unwrap_or_else(|| panic!("{issue}: no transition to {status} in {list}"));
        let body = json!({"transitionId": transition["id"]});
        done(api, tenant, session, Method::POST, &path, body).await;
    }
}

async fn link(api: &TestApi, tenant: &SeedTenant, from: &str, relation: &str, to: &str) {
    let body = json!({"relation": relation, "issue": to});
    let path = format!("/api/v1/issues/{from}/links");
    done(api, tenant, None, Method::POST, &path, body).await;
}

/// A member with the role `label` on `node`: their email and session.
async fn member(
    db: &TestDb,
    api: &TestApi,
    tenant: &SeedTenant,
    node: &str,
    label: &str,
) -> (String, Session) {
    let member = db.add_member(tenant, TenantRole::Member).await;
    let role: Uuid =
        infra::sqlx::query_scalar("SELECT id FROM role WHERE tenant_id = $1 AND label ->> 'en' = $2")
            .bind(tenant.id)
            .bind(label)
            .fetch_one(&db.owner_pool)
            .await
            .unwrap();
    let body = json!({"roleId": role, "accountId": member.account_id});
    let path = format!("/api/v1/nodes/{node}/grants");
    done(api, tenant, None, Method::POST, &path, body).await;
    let settings = common::session_settings();
    let opened = infra::sessions::SessionStore::new(
        api.valkey.clone(),
        api.key_prefix.clone(),
        infra::sessions::SessionLifetime {
            idle: settings.idle,
            max_age: settings.max_age,
        },
    )
    .create(member.account_id, tenant.id)
    .await
    .unwrap();
    (member.email, (opened.token, opened.session.csrf_token))
}

/// Dates the changes of `field` of the ticket `issue` at `at`, as if they
/// were made then.
async fn backdate(db: &TestDb, tenant: &SeedTenant, issue: &str, field: &str, at: &str) {
    let mut tx = infra::db::begin_tenant_tx(&db.owner_pool, tenant.id)
        .await
        .unwrap();
    let changed = infra::sqlx::query(
        "UPDATE audit_log SET created_at = $4::text::timestamptz WHERE tenant_id = $1 AND field = $3 \
         AND entity_id = (SELECT i.id FROM issue i WHERE i.tenant_id = $1 AND i.key = $2)",
    )
    .bind(tenant.id)
    .bind(issue)
    .bind(field)
    .bind(at)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert!(changed.rows_affected() > 0, "{issue}: no change of {field}");
}

#[tokio::test]
async fn a_status_once_held_finds_the_ticket_even_after_it_left_it() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let plat = project(&api, t, "PLAT").await;
    for n in 1..=4 {
        create(&api, t, "PLAT", "task", &format!("Ticket {n}")).await;
    }
    let (email, contributor) = member(&db, &api, t, &plat, "Contributor").await;
    // 1 went through to done, 2 is in review, 3 in progress, 4 never moved.
    walk(&api, t, None, "PLAT-1", &["in_progress", "in_review", "done"]).await;
    walk(
        &api,
        t,
        Some(&contributor),
        "PLAT-2",
        &["in_progress", "in_review"],
    )
    .await;
    walk(&api, t, None, "PLAT-3", &["in_progress"]).await;

    assert_found(
        &api,
        t,
        &[
            ("status WAS in_review", &["PLAT-1", "PLAT-2"]),
            ("status was IN_REVIEW", &["PLAT-1", "PLAT-2"]),
            ("status WAS in_review AND status != in_review", &["PLAT-1"]),
            ("NOT status WAS in_review", &["PLAT-3", "PLAT-4"]),
            (
                "status WAS IN (in_review, in_progress)",
                &["PLAT-1", "PLAT-2", "PLAT-3"],
            ),
            ("status WAS todo", &["PLAT-1", "PLAT-2", "PLAT-3", "PLAT-4"]),
            ("status WAS cancelled", &[]),
            ("status CHANGED", &["PLAT-1", "PLAT-2", "PLAT-3"]),
            ("NOT status CHANGED", &["PLAT-4"]),
            ("status CHANGED FROM in_review", &["PLAT-1"]),
            ("status CHANGED TO in_review", &["PLAT-1", "PLAT-2"]),
            ("status CHANGED TO (in_review, done)", &["PLAT-1", "PLAT-2"]),
            (
                "status CHANGED FROM in_progress TO in_review",
                &["PLAT-1", "PLAT-2"],
            ),
            // One change left todo and another reached done: none did both.
            ("status CHANGED FROM todo TO done", &[]),
            ("status CHANGED BY currentUser()", &["PLAT-1", "PLAT-3"]),
            ("status CHANGED TO in_review BY currentUser()", &["PLAT-1"]),
            ("priority CHANGED", &[]),
        ],
    )
    .await;
    let by_email = format!("status CHANGED BY \"{}\"", email.to_uppercase());
    assert_found(&api, t, &[(&by_email, &["PLAT-2"])]).await;
    let by_both = format!("status CHANGED TO in_review BY (currentUser(), \"{email}\")");
    assert_found(&api, t, &[(&by_both, &["PLAT-1", "PLAT-2"])]).await;
    // `currentUser()` is whoever asks.
    assert_eq!(
        found_by(&api, t, Some(&contributor), "status CHANGED BY currentUser()").await,
        ["PLAT-2"]
    );
}

#[tokio::test]
async fn the_dates_of_changes_are_read_in_the_time_zone_of_the_reader() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    project(&api, t, "PLAT").await;
    for n in 1..=3 {
        create(&api, t, "PLAT", "task", &format!("Ticket {n}")).await;
        walk(&api, t, None, &format!("PLAT-{n}"), &["in_progress"]).await;
    }
    done(
        &api,
        t,
        None,
        Method::PUT,
        "/api/v1/me/preferences",
        json!({"locale": "en", "timeZone": "Europe/Paris"}),
    )
    .await;
    // 1: on 10 March at 23:30 in Paris; 2: on 11 March at 00:30 in Paris,
    // still the 10th in UTC; 3: just now.
    backdate(&db, t, "PLAT-1", "status", "2026-03-10T22:30:00Z").await;
    backdate(&db, t, "PLAT-2", "status", "2026-03-10T23:30:00Z").await;
    assert_found(
        &api,
        t,
        &[
            ("status CHANGED AFTER -7d", &["PLAT-3"]),
            (
                "status CHANGED TO in_progress AFTER -7d BY currentUser()",
                &["PLAT-3"],
            ),
            ("status CHANGED TO done AFTER -7d", &[]),
            ("NOT status CHANGED AFTER -7d", &["PLAT-1", "PLAT-2"]),
            ("status CHANGED BEFORE 2026-03-11", &["PLAT-1"]),
            ("status CHANGED AFTER 2026-03-11 BEFORE -7d", &["PLAT-2"]),
            // The last day counts whole; a time stops at it.
            ("status CHANGED DURING (2026-03-10, 2026-03-10)", &["PLAT-1"]),
            (
                "status CHANGED DURING (2026-03-10, 2026-03-11)",
                &["PLAT-1", "PLAT-2"],
            ),
            (
                "status CHANGED DURING (2026-03-10, \"2026-03-11 00:15\")",
                &["PLAT-1"],
            ),
            ("status CHANGED DURING (-1d, now())", &["PLAT-3"]),
        ],
    )
    .await;
}

#[tokio::test]
async fn every_recorded_field_answers_and_the_others_say_they_cannot() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let plat = project(&api, t, "PLAT").await;
    for n in 1..=3 {
        create(&api, t, "PLAT", "story", &format!("Ticket {n}")).await;
    }
    let me = api.session(t).member.account_id;
    let email = api.session(t).member.email.clone();
    let options = get(&api, t, "/api/v1/projects/PLAT/options").await;
    let points = options["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["key"] == "story_points")
        .unwrap()["fieldId"]
        .as_str()
        .unwrap()
        .to_owned();
    edit(
        &api,
        t,
        None,
        "PLAT-1",
        json!({"priority": "high", "assigneeId": me, "dueDate": "2026-11-30", "summary": "Renamed",
               "fields": {&points: 3}}),
    )
    .await;
    edit(
        &api,
        t,
        None,
        "PLAT-1",
        json!({"priority": "low", "assigneeId": null, "dueDate": "2026-12-15", "fields": {&points: 5}}),
    )
    .await;
    let version = done(
        &api,
        t,
        None,
        Method::POST,
        &format!("/api/v1/nodes/{plat}/versions"),
        json!({"name": "2.1"}),
    )
    .await;
    for versions in [json!([version["id"]]), json!([])] {
        done(
            &api,
            t,
            None,
            Method::PUT,
            "/api/v1/issues/PLAT-2/fix-versions",
            json!({"versionIds": versions}),
        )
        .await;
    }
    let was_assigned = format!("assignee WAS \"{email}\"");
    assert_found(
        &api,
        t,
        &[
            ("priority WAS high", &["PLAT-1"]),
            ("priority WAS medium", &["PLAT-1", "PLAT-2", "PLAT-3"]),
            ("priority CHANGED FROM high TO low", &["PLAT-1"]),
            ("assignee WAS currentUser()", &["PLAT-1"]),
            (&was_assigned, &["PLAT-1"]),
            ("assignee CHANGED TO currentUser()", &["PLAT-1"]),
            ("due WAS 2026-11-30", &["PLAT-1"]),
            ("due CHANGED FROM 2026-11-30 TO 2026-12-15", &["PLAT-1"]),
            ("due WAS 2026-12-01", &[]),
            ("summary CHANGED", &["PLAT-1"]),
            ("fixVersion WAS \"2.1\"", &["PLAT-2"]),
            ("fixVersion = \"2.1\"", &[]),
            ("story_points WAS 3", &["PLAT-1"]),
            ("story_points WAS 5", &["PLAT-1"]),
            ("story_points WAS 4", &[]),
            ("story_points CHANGED FROM 3 TO 5", &["PLAT-1"]),
            ("NOT story_points CHANGED", &["PLAT-2", "PLAT-3"]),
        ],
    )
    .await;

    for (query, reason, field) in [
        ("created CHANGED", "no_history", json!("created")),
        ("project WAS PLAT", "no_history", json!("project")),
        ("statusCategory WAS done", "no_history", json!("statusCategory")),
        ("linkedTo(\"PLAT-1\", likes)", "unknown_link_type", Value::Null),
        ("linkedTo()", "wrong_arguments", Value::Null),
    ] {
        let body = json!({"query": query});
        let (status, problem) =
            send(request(&api, t, None, Method::POST, "/api/v1/search").json(&body)).await;
        assert_eq!(status, 400, "{query}: {problem}");
        assert_eq!(problem["code"], "query.invalid", "{problem}");
        assert_eq!(problem["query"]["reason"], reason, "{query}: {problem}");
        if !field.is_null() {
            assert_eq!(problem["query"]["field"], field, "{problem}");
        }
    }
}

#[tokio::test]
async fn links_read_from_the_tickets_found_in_both_directions() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    project(&api, t, "PLAT").await;
    project(&api, t, "CRM").await;
    for n in 1..=5 {
        create(&api, t, "PLAT", "task", &format!("Ticket {n}")).await;
    }
    link(&api, t, "PLAT-1", "blocks", "PLAT-2").await;
    link(&api, t, "PLAT-3", "blocked_by", "PLAT-2").await;
    link(&api, t, "PLAT-4", "relates_to", "PLAT-2").await;
    assert_found(
        &api,
        t,
        &[
            ("linkedTo(\"PLAT-2\")", &["PLAT-1", "PLAT-3", "PLAT-4"]),
            ("linkedTo(\"plat-2\", blocks)", &["PLAT-1"]),
            ("linkedTo(\"PLAT-2\", blocked_by)", &["PLAT-3"]),
            ("linkedTo(\"PLAT-2\", relates_to)", &["PLAT-4"]),
            ("linkedTo(\"PLAT-4\", relates_to)", &["PLAT-2"]),
            ("linkedTo(\"PLAT-2\", duplicates)", &[]),
            ("linkedTo(\"PLAT-99\")", &[]),
            ("NOT linkedTo(\"PLAT-2\")", &["PLAT-2", "PLAT-5"]),
            ("hasLink()", &["PLAT-1", "PLAT-2", "PLAT-3", "PLAT-4"]),
            ("hasLink(blocks)", &["PLAT-1", "PLAT-2"]),
            ("hasLink(blocked_by)", &["PLAT-2", "PLAT-3"]),
            ("hasLink(relates_to)", &["PLAT-2", "PLAT-4"]),
            ("NOT hasLink()", &["PLAT-5"]),
            ("hasLink(blocks) AND linkedTo(\"PLAT-4\")", &["PLAT-2"]),
        ],
    )
    .await;

    // Moved, the ticket answers to its former key and its new one.
    done(
        &api,
        t,
        None,
        Method::POST,
        "/api/v1/issues/PLAT-2/move",
        json!({"projectKey": "CRM", "typeMappings": [], "statusMappings": []}),
    )
    .await;
    assert_found(
        &api,
        t,
        &[
            ("linkedTo(\"PLAT-2\", blocks)", &["PLAT-1"]),
            ("linkedTo(\"CRM-1\", blocks)", &["PLAT-1"]),
            ("linkedTo(\"PLAT-1\")", &["CRM-1"]),
        ],
    )
    .await;
}

#[tokio::test]
async fn a_ticket_out_of_sight_is_never_revealed() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let plat = project(&api, a, "PLAT").await;
    let secret = project(&api, a, "SECRET").await;
    done(
        &api,
        a,
        None,
        Method::PUT,
        &format!("/api/v1/nodes/{secret}/confidentiality"),
        json!({"confidential": true}),
    )
    .await;
    for n in 1..=3 {
        create(&api, a, "PLAT", "task", &format!("Ticket {n}")).await;
    }
    create(&api, a, "SECRET", "task", "Restructuring").await;
    link(&api, a, "PLAT-1", "blocks", "SECRET-1").await;
    link(&api, a, "PLAT-2", "blocks", "PLAT-3").await;
    walk(&api, a, None, "SECRET-1", &["in_progress"]).await;
    walk(&api, a, None, "PLAT-3", &["in_progress"]).await;
    let (_, reader) = member(&db, &api, a, &plat, "Reader").await;

    // What the tenant admin finds, then the reader of PLAT.
    for (query, admin, seen) in [
        ("linkedTo(\"SECRET-1\")", vec!["PLAT-1"], vec![]),
        ("linkedTo(\"SECRET-1\", blocks)", vec!["PLAT-1"], vec![]),
        ("linkedTo(\"PLAT-1\")", vec!["SECRET-1"], vec![]),
        (
            "hasLink()",
            vec!["PLAT-1", "PLAT-2", "PLAT-3", "SECRET-1"],
            vec!["PLAT-2", "PLAT-3"],
        ),
        ("hasLink(blocks)", vec!["PLAT-1", "PLAT-2"], vec!["PLAT-2"]),
        // The link to a hidden ticket does not show by its absence either.
        ("NOT hasLink()", vec![], vec!["PLAT-1"]),
        ("status CHANGED", vec!["PLAT-3", "SECRET-1"], vec!["PLAT-3"]),
        (
            "status WAS in_progress",
            vec!["PLAT-3", "SECRET-1"],
            vec!["PLAT-3"],
        ),
    ] {
        assert_eq!(found_by(&api, a, None, query).await, admin, "{query}, admin");
        assert_eq!(
            found_by(&api, a, Some(&reader), query).await,
            seen,
            "{query}, reader"
        );
    }

    // Another tenant with the same keys finds its own tickets only.
    project(&api, b, "PLAT").await;
    create(&api, b, "PLAT", "task", "Alone").await;
    for query in [
        "linkedTo(\"PLAT-1\")",
        "linkedTo(\"PLAT-3\")",
        "hasLink()",
        "status CHANGED",
    ] {
        assert_eq!(
            found_by(&api, b, None, query).await,
            Vec::<String>::new(),
            "{query}"
        );
    }
}
