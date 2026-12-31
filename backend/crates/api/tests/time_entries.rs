//! Integration tests of time logging (L10-US01) on real PostgreSQL and
//! Valkey: time logged on a ticket in any typed duration, listed with the
//! ticket's time spent, shown in its Activity tab, written to the outbox;
//! durations, dates and a person's day refused past their limits; who logs,
//! changes and deletes; the signed-in member's entries over a period;
//! archived projects; tenant isolation.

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

/// The status and the field errors of a refused request.
async fn refused(request: reqwest::RequestBuilder) -> (u16, Vec<(String, String)>) {
    let (status, body) = send(request).await;
    let errors = body["errors"]
        .as_array()
        .map(|errors| {
            errors
                .iter()
                .map(|e| {
                    (
                        e["field"].as_str().unwrap().to_owned(),
                        e["code"].as_str().unwrap().to_owned(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    (status, errors)
}

async fn code(request: reqwest::RequestBuilder) -> (u16, Value) {
    let (status, body) = send(request).await;
    (status, body["code"].clone())
}

fn errors(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(f, c)| ((*f).to_owned(), (*c).to_owned()))
        .collect()
}

/// The project `key` with the stories of `summaries` (`KEY-1`…); its id.
async fn project(api: &TestApi, tenant: &SeedTenant, key: &str, summaries: &[&str]) -> String {
    let node = ok(
        admin(api, tenant, Method::POST, "/api/v1/nodes")
            .json(&json!({"type": "project", "name": key, "key": key})),
        201,
    )
    .await;
    let form = ok(
        admin(
            api,
            tenant,
            Method::GET,
            &format!("/api/v1/projects/{key}/issue-form"),
        ),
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
            admin(
                api,
                tenant,
                Method::POST,
                &format!("/api/v1/projects/{key}/issues"),
            )
            .json(&json!({"typeId": story, "summary": summary})),
            201,
        )
        .await;
    }
    node["id"].as_str().unwrap().to_owned()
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

/// A member granted the default role `role` (English label) on `node`.
struct Member {
    account: Uuid,
    cookie: String,
    csrf: String,
}

async fn member_with(api: &TestApi, db: &TestDb, t: &SeedTenant, node: &str, role: &str) -> Member {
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
    let (cookie, csrf) = session(api, t, account).await;
    Member {
        account,
        cookie,
        csrf,
    }
}

fn as_member(
    api: &TestApi,
    t: &SeedTenant,
    member: &Member,
    method: Method,
    path: &str,
) -> reqwest::RequestBuilder {
    api.anonymous(method, t, path)
        .header("cookie", &member.cookie)
        .header("x-csrf-token", &member.csrf)
}

/// Today for the tenant admin of the tests (no time zone of their own).
async fn today(db: &TestDb, t: &SeedTenant) -> Date {
    infra::sqlx::query_scalar("SELECT (now() AT TIME ZONE time_zone)::date FROM tenant WHERE id = $1")
        .bind(t.id)
        .fetch_one(&db.owner_pool)
        .await
        .unwrap()
}

async fn events(db: &TestDb, tenant: &SeedTenant, kind: &str) -> Vec<Value> {
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let events: Vec<Value> =
        infra::sqlx::query_scalar("SELECT payload FROM outbox_event WHERE kind = $1 ORDER BY created_at, id")
            .bind(kind)
            .fetch_all(&mut *tx)
            .await
            .unwrap();
    tx.commit().await.unwrap();
    events
}

const PLAT1: &str = "/api/v1/issues/PLAT-1/time-entries";

#[tokio::test]
async fn time_logged_shows_on_the_ticket_its_activity_and_the_outbox() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    project(&api, t, "PLAT", &["Migrate to OIDC", "Directory scoping"]).await;

    let created = admin(&api, t, Method::POST, PLAT1)
        .json(&json!({
            "workDate": "2026-11-06",
            "duration": "3h",
            "comment": "  OIDC client set up in staging ",
            "billable": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(created.status(), 201);
    assert_eq!(created.headers()["etag"], "\"1\"");
    let (_, entry) = json(created).await;
    assert_eq!(
        (
            &entry["issue"]["key"],
            &entry["workDate"],
            &entry["minutes"],
            &entry["comment"],
            &entry["billable"],
            &entry["origin"],
            &entry["canChange"],
        ),
        (
            &json!("PLAT-1"),
            &json!("2026-11-06"),
            &json!(180),
            &json!("OIDC client set up in staging"),
            &json!(true),
            &json!("interface"),
            &json!(true),
        )
    );
    assert!(entry["author"]["name"].is_string());

    // Every spelling of an hour and a half is 90 minutes.
    for duration in [
        json!({"duration": "1h30"}),
        json!({"duration": "1.5"}),
        json!({"duration": "1,5"}),
        json!({"minutes": 90}),
    ] {
        let mut body = json!({"workDate": "2026-11-05"});
        body.as_object_mut()
            .unwrap()
            .extend(duration.as_object().unwrap().clone());
        let logged = ok(
            admin(&api, t, Method::POST, "/api/v1/issues/PLAT-2/time-entries").json(&body),
            201,
        )
        .await;
        assert_eq!(logged["minutes"], 90, "{duration}");
        assert_eq!(logged["billable"], false);
        assert_eq!(logged["comment"], Value::Null);
    }

    // The ticket's time spent; the other ticket's is its own.
    let listed = ok(admin(&api, t, Method::GET, PLAT1), 200).await;
    assert_eq!(listed["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        (
            &listed["totalMinutes"],
            &listed["billableMinutes"],
            &listed["canLog"]
        ),
        (&json!(180), &json!(180), &json!(true))
    );
    let other = ok(
        admin(&api, t, Method::GET, "/api/v1/issues/PLAT-2/time-entries"),
        200,
    )
    .await;
    assert_eq!(
        (&other["totalMinutes"], &other["billableMinutes"]),
        (&json!(360), &json!(0))
    );
    // Newest work date first, page by page.
    let page = ok(
        admin(&api, t, Method::GET, "/api/v1/issues/PLAT-2/time-entries?limit=3"),
        200,
    )
    .await;
    assert_eq!(page["items"].as_array().unwrap().len(), 3);
    let cursor = page["nextCursor"].as_str().unwrap();
    let rest = ok(
        admin(
            &api,
            t,
            Method::GET,
            &format!("/api/v1/issues/PLAT-2/time-entries?limit=3&cursor={cursor}"),
        ),
        200,
    )
    .await;
    assert_eq!(rest["items"].as_array().unwrap().len(), 1);
    // Every page totals the whole period.
    assert_eq!(
        (&page["totalMinutes"], &rest["totalMinutes"]),
        (&json!(360), &json!(360))
    );
    assert_eq!(rest["nextCursor"], Value::Null);
    assert_eq!(
        code(admin(&api, t, Method::GET, &format!("{PLAT1}?cursor=nope"))).await,
        (400, json!("invalid_query"))
    );

    // The Activity tab says it, with where it came from.
    let activity = ok(admin(&api, t, Method::GET, "/api/v1/issues/PLAT-1/activity"), 200).await;
    let logged = activity["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["action"] == "time_logged")
        .unwrap();
    assert_eq!(
        logged["new"],
        json!({"kind": "duration", "text": "180", "html": null})
    );
    assert_eq!(logged["origin"], "interface");

    let created = events(&db, t, "time.entry_created").await;
    assert_eq!(created.len(), 5);
    assert_eq!(
        (
            &created[0]["key"],
            &created[0]["minutes"],
            &created[0]["workDate"],
            &created[0]["billable"]
        ),
        (&json!("PLAT-1"), &json!(180), &json!("2026-11-06"), &json!(true))
    );
}

#[tokio::test]
async fn durations_dates_and_days_are_refused_past_their_limits() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    project(&api, t, "PLAT", &["Migrate to OIDC", "Directory scoping"]).await;
    let post = |body: Value| admin(&api, t, Method::POST, PLAT1).json(&body);

    for (body, expected) in [
        (
            json!({"workDate": "2026-11-06", "duration": "0"}),
            [("duration", "out_of_range")],
        ),
        (
            json!({"workDate": "2026-11-06", "minutes": 0}),
            [("minutes", "out_of_range")],
        ),
        (
            json!({"workDate": "2026-11-06", "minutes": -30}),
            [("minutes", "out_of_range")],
        ),
        (
            json!({"workDate": "2026-11-06", "duration": "-1"}),
            [("duration", "invalid")],
        ),
        (
            json!({"workDate": "2026-11-06", "duration": "25h"}),
            [("duration", "out_of_range")],
        ),
        (
            json!({"workDate": "2026-11-06", "duration": "1h90"}),
            [("duration", "invalid")],
        ),
        (
            json!({"workDate": "2026-11-06", "duration": " "}),
            [("duration", "required")],
        ),
        (json!({"workDate": "2026-11-06"}), [("duration", "required")]),
        (
            json!({"workDate": "2026-11-06", "duration": "1h", "minutes": 60}),
            [("minutes", "not_allowed")],
        ),
        (
            json!({"workDate": "2026-11-06", "duration": "1h", "comment": "x".repeat(2001)}),
            [("comment", "too_long")],
        ),
    ] {
        assert_eq!(
            refused(post(body.clone())).await,
            (400, errors(&expected)),
            "{body}"
        );
    }

    // Up to today, not ahead.
    let today = today(&db, t).await;
    let tomorrow = today.next_day().unwrap();
    assert_eq!(
        refused(post(json!({"workDate": tomorrow.to_string(), "duration": "1h"}))).await,
        (400, errors(&[("workDate", "in_future")]))
    );
    ok(
        post(json!({"workDate": today.to_string(), "duration": "1h"})),
        201,
    )
    .await;

    // A person's day: 24 h at most, every ticket together.
    ok(post(json!({"workDate": "2026-11-09", "duration": "20h"})), 201).await;
    let other = admin(&api, t, Method::POST, "/api/v1/issues/PLAT-2/time-entries");
    assert_eq!(
        refused(other.json(&json!({"workDate": "2026-11-09", "duration": "4h01"}))).await,
        (400, errors(&[("duration", "day_limit")]))
    );
    let fills = ok(
        admin(&api, t, Method::POST, "/api/v1/issues/PLAT-2/time-entries")
            .json(&json!({"workDate": "2026-11-09", "minutes": 240})),
        201,
    )
    .await;
    // Changing an entry leaves it out of its own day.
    let path = format!("/api/v1/time-entries/{}", fills["id"].as_str().unwrap());
    ok(
        admin(&api, t, Method::PUT, &path)
            .header("if-match", "\"1\"")
            .json(&json!({"workDate": "2026-11-09", "duration": "3h"})),
        200,
    )
    .await;
    assert_eq!(
        refused(
            admin(&api, t, Method::PUT, &path)
                .header("if-match", "\"2\"")
                .json(&json!({"workDate": "2026-11-09", "duration": "4h30"}))
        )
        .await,
        (400, errors(&[("duration", "day_limit")]))
    );
    // Refused requests left nothing behind.
    let listed = ok(admin(&api, t, Method::GET, PLAT1), 200).await;
    assert_eq!(listed["totalMinutes"], 60 + 20 * 60);
}

#[tokio::test]
async fn contributors_log_their_time_authors_change_it_node_admins_anyones() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let plat = project(&api, t, "PLAT", &["Migrate to OIDC"]).await;
    let reader = member_with(&api, &db, t, &plat, "Reader").await;
    let camille = member_with(&api, &db, t, &plat, "Contributor").await;
    let thomas = member_with(&api, &db, t, &plat, "Contributor").await;
    let lucas = member_with(&api, &db, t, &plat, "Node admin").await;
    let body = json!({"workDate": "2026-11-06", "duration": "2h", "comment": "Mapping"});

    // A reader sees the time spent but cannot log.
    let seen = ok(as_member(&api, t, &reader, Method::GET, PLAT1), 200).await;
    assert_eq!(
        (&seen["canLog"], &seen["totalMinutes"]),
        (&json!(false), &json!(0))
    );
    assert_eq!(
        code(as_member(&api, t, &reader, Method::POST, PLAT1).json(&body)).await,
        (403, json!("permission.denied"))
    );

    // A contributor logs for themselves, with their resource.
    let resource = ok(
        admin(&api, t, Method::POST, "/api/v1/resources")
            .json(&json!({"kind": "person", "accountId": camille.account})),
        201,
    )
    .await;
    let entry = ok(as_member(&api, t, &camille, Method::POST, PLAT1).json(&body), 201).await;
    assert_eq!(entry["author"]["id"], json!(camille.account));
    // Read in the tenant: row-level security applies to the owner too.
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    let stored: Option<Uuid> =
        infra::sqlx::query_scalar("SELECT resource_id FROM time_entry WHERE id = $1::uuid")
            .bind(entry["id"].as_str().unwrap())
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        stored.map(|r| r.to_string()),
        resource["id"].as_str().map(str::to_owned)
    );
    let path = format!("/api/v1/time-entries/{}", entry["id"].as_str().unwrap());

    // Another contributor sees it, cannot change it.
    let listed = ok(as_member(&api, t, &thomas, Method::GET, PLAT1), 200).await;
    assert_eq!(listed["items"][0]["canChange"], false);
    let change =
        json!({"workDate": "2026-11-06", "duration": "2h30", "comment": "Mapping groups", "billable": true});
    assert_eq!(
        code(
            as_member(&api, t, &thomas, Method::PUT, &path)
                .header("if-match", "*")
                .json(&change)
        )
        .await,
        (403, json!("permission.denied"))
    );
    assert_eq!(
        code(as_member(&api, t, &thomas, Method::DELETE, &path).header("if-match", "*")).await,
        (403, json!("permission.denied"))
    );

    // Its author changes it, with the version they read.
    assert_eq!(
        code(as_member(&api, t, &camille, Method::PUT, &path).json(&change)).await,
        (428, json!("precondition_required"))
    );
    assert_eq!(
        code(
            as_member(&api, t, &camille, Method::PUT, &path)
                .header("if-match", "\"7\"")
                .json(&change)
        )
        .await,
        (412, json!("precondition_failed"))
    );
    let changed = ok(
        as_member(&api, t, &camille, Method::PUT, &path)
            .header("if-match", "\"1\"")
            .json(&change),
        200,
    )
    .await;
    assert_eq!(
        (
            &changed["minutes"],
            &changed["comment"],
            &changed["billable"],
            &changed["version"]
        ),
        (&json!(150), &json!("Mapping groups"), &json!(true), &json!(2))
    );
    let updated = events(&db, t, "time.entry_updated").await;
    assert_eq!(
        (&updated[0]["minutes"], &updated[0]["before"]["minutes"]),
        (&json!(150), &json!(120))
    );
    // Changes are not in the Activity tab: only the logging is.
    let activity = ok(admin(&api, t, Method::GET, "/api/v1/issues/PLAT-1/activity"), 200).await;
    let logged: Vec<&Value> = activity["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["action"] == "time_logged")
        .collect();
    assert_eq!(logged.len(), 1);
    assert_eq!(logged[0]["new"]["text"], "120");

    // A node admin changes and deletes anyone's.
    let listed = ok(as_member(&api, t, &lucas, Method::GET, PLAT1), 200).await;
    assert_eq!(listed["items"][0]["canChange"], true);
    ok(
        as_member(&api, t, &lucas, Method::PUT, &path)
            .header("if-match", "\"2\"")
            .json(&json!({"workDate": "2026-11-06", "duration": "2h"})),
        200,
    )
    .await;
    let own = ok(as_member(&api, t, &camille, Method::POST, PLAT1).json(&body), 201).await;
    let own_path = format!("/api/v1/time-entries/{}", own["id"].as_str().unwrap());
    // Deleting takes the version read too (L15-US07).
    assert_eq!(
        code(as_member(&api, t, &camille, Method::DELETE, &own_path)).await,
        (428, json!("precondition_required"))
    );
    assert_eq!(
        code(as_member(&api, t, &camille, Method::DELETE, &own_path).header("if-match", "\"7\"")).await,
        (412, json!("precondition_failed"))
    );
    let (status, _) =
        send(as_member(&api, t, &camille, Method::DELETE, &own_path).header("if-match", "\"1\"")).await;
    assert_eq!(status, 204);
    let (status, _) = send(as_member(&api, t, &lucas, Method::DELETE, &path).header("if-match", "*")).await;
    assert_eq!(status, 204);
    assert_eq!(
        code(as_member(&api, t, &lucas, Method::DELETE, &path).header("if-match", "*")).await,
        (404, json!("not_found"))
    );
    assert_eq!(events(&db, t, "time.entry_deleted").await.len(), 2);
    let listed = ok(admin(&api, t, Method::GET, PLAT1), 200).await;
    assert_eq!(listed["totalMinutes"], 0);
}

#[tokio::test]
async fn members_read_their_time_over_a_period_on_tickets_they_see() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let plat = project(&api, t, "PLAT", &["Migrate to OIDC"]).await;
    let crm = project(&api, t, "CRM", &["Customer forms"]).await;
    let camille = member_with(&api, &db, t, &plat, "Contributor").await;
    let in_crm = member_with(&api, &db, t, &crm, "Contributor").await;
    assert_ne!(in_crm.account, camille.account);
    // Camille also contributes to CRM.
    let role: Uuid = infra::sqlx::query_scalar(
        "SELECT id FROM role WHERE tenant_id = $1 AND label ->> 'en' = 'Contributor'",
    )
    .bind(t.id)
    .fetch_one(&db.owner_pool)
    .await
    .unwrap();
    let crm_grant = ok(
        admin(&api, t, Method::POST, &format!("/api/v1/nodes/{crm}/grants"))
            .json(&json!({"roleId": role, "accountId": camille.account})),
        201,
    )
    .await;

    for (path, date, duration, billable) in [
        (PLAT1, "2026-11-02", "1h", false),
        (PLAT1, "2026-11-06", "3h", true),
        ("/api/v1/issues/CRM-1/time-entries", "2026-11-06", "2h", false),
        (PLAT1, "2026-11-09", "4h", false),
    ] {
        ok(
            as_member(&api, t, &camille, Method::POST, path)
                .json(&json!({"workDate": date, "duration": duration, "billable": billable})),
            201,
        )
        .await;
    }
    // Someone else's time is not theirs.
    ok(
        as_member(
            &api,
            t,
            &in_crm,
            Method::POST,
            "/api/v1/issues/CRM-1/time-entries",
        )
        .json(&json!({"workDate": "2026-11-06", "duration": "5h"})),
        201,
    )
    .await;

    let week = "/api/v1/me/time-entries?from=2026-11-02&to=2026-11-08";
    let mine = ok(as_member(&api, t, &camille, Method::GET, week), 200).await;
    let seen: Vec<(String, String, i64)> = mine["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["workDate"].as_str().unwrap().to_owned(),
                e["issue"]["key"].as_str().unwrap().to_owned(),
                e["minutes"].as_i64().unwrap(),
            )
        })
        .collect();
    // Oldest day first; on one day, in the order logged.
    let expected = vec![
        ("2026-11-02".to_owned(), "PLAT-1".to_owned(), 60),
        ("2026-11-06".to_owned(), "PLAT-1".to_owned(), 180),
        ("2026-11-06".to_owned(), "CRM-1".to_owned(), 120),
    ];
    assert_eq!(seen, expected);
    assert!(
        mine["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["canChange"] == true)
    );
    // Totals per day, per ISO week and over the week, billable time apart.
    assert_eq!(
        (&mine["days"], &mine["weeks"]),
        (
            &json!([
                {"date": "2026-11-02", "minutes": 60, "billableMinutes": 0},
                {"date": "2026-11-06", "minutes": 300, "billableMinutes": 180},
            ]),
            &json!([{"start": "2026-11-02", "minutes": 360, "billableMinutes": 180}])
        )
    );
    assert_eq!(
        (&mine["totalMinutes"], &mine["billableMinutes"]),
        (&json!(360), &json!(180))
    );

    // Across two weeks, each counts its days within the period only.
    let span = ok(
        as_member(
            &api,
            t,
            &camille,
            Method::GET,
            "/api/v1/me/time-entries?from=2026-11-04&to=2026-11-09",
        ),
        200,
    )
    .await;
    assert_eq!(
        span["weeks"],
        json!([
            {"start": "2026-11-02", "minutes": 300, "billableMinutes": 180},
            {"start": "2026-11-09", "minutes": 240, "billableMinutes": 0},
        ])
    );
    assert_eq!(span["totalMinutes"], json!(540));
    // Its bounds are inclusive: one day.
    let day = ok(
        as_member(
            &api,
            t,
            &camille,
            Method::GET,
            "/api/v1/me/time-entries?from=2026-11-09&to=2026-11-09",
        ),
        200,
    )
    .await;
    assert_eq!(
        (&day["days"], &day["totalMinutes"]),
        (
            &json!([{"date": "2026-11-09", "minutes": 240, "billableMinutes": 0}]),
            &json!(240)
        )
    );

    // Page by page.
    let page = ok(
        as_member(&api, t, &camille, Method::GET, &format!("{week}&limit=2")),
        200,
    )
    .await;
    let cursor = page["nextCursor"].as_str().unwrap();
    let rest = ok(
        as_member(
            &api,
            t,
            &camille,
            Method::GET,
            &format!("{week}&limit=2&cursor={cursor}"),
        ),
        200,
    )
    .await;
    assert_eq!(rest["items"].as_array().unwrap().len(), 1);

    // Once out of CRM, its tickets' time is no longer listed.
    let (status, _) = send(admin(
        &api,
        t,
        Method::DELETE,
        &format!(
            "/api/v1/nodes/{crm}/grants/{}",
            crm_grant["grantId"].as_str().unwrap()
        ),
    ))
    .await;
    assert_eq!(status, 204);
    let mine = ok(as_member(&api, t, &camille, Method::GET, week), 200).await;
    assert_eq!(mine["items"].as_array().unwrap().len(), 2);
    // Nor counted.
    assert_eq!(
        (&mine["days"][1], &mine["totalMinutes"]),
        (
            &json!({"date": "2026-11-06", "minutes": 180, "billableMinutes": 180}),
            &json!(240)
        )
    );

    // A period runs forward, a year at most.
    for query in [
        "from=2026-11-08&to=2026-11-02",
        "from=2026-01-01&to=2027-01-02",
        "from=2026-11-02",
        "from=nope&to=2026-11-02",
    ] {
        let (status, _) = send(as_member(
            &api,
            t,
            &camille,
            Method::GET,
            &format!("/api/v1/me/time-entries?{query}"),
        ))
        .await;
        assert_eq!(status, 400, "{query}");
    }
}

#[tokio::test]
async fn archived_projects_take_no_time_and_tenants_keep_theirs() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let plat = project(&api, a, "PLAT", &["Migrate to OIDC"]).await;
    project(&api, b, "PLAT", &["Someone else's"]).await;
    let entry = ok(
        admin(&api, a, Method::POST, PLAT1).json(&json!({"workDate": "2026-11-06", "duration": "1h"})),
        201,
    )
    .await;
    let path = format!("/api/v1/time-entries/{}", entry["id"].as_str().unwrap());

    // Tenant B never reaches tenant A's entry, nor lists it.
    assert_eq!(
        code(
            admin(&api, b, Method::PUT, &path)
                .header("if-match", "*")
                .json(&json!({"workDate": "2026-11-06", "duration": "2h"}))
        )
        .await,
        (404, json!("not_found"))
    );
    assert_eq!(
        code(admin(&api, b, Method::DELETE, &path).header("if-match", "*")).await,
        (404, json!("not_found"))
    );
    let theirs = ok(admin(&api, b, Method::GET, PLAT1), 200).await;
    assert_eq!(
        (&theirs["items"], &theirs["totalMinutes"]),
        (&json!([]), &json!(0))
    );
    let mine = ok(
        admin(
            &api,
            b,
            Method::GET,
            "/api/v1/me/time-entries?from=2026-11-01&to=2026-11-30",
        ),
        200,
    )
    .await;
    assert_eq!(mine["items"], json!([]));

    // An archived project takes no more time, nor changes.
    ok(
        admin(&api, a, Method::PUT, &format!("/api/v1/nodes/{plat}/archiving"))
            .header("if-match", "*")
            .json(&json!({"archived": true})),
        200,
    )
    .await;
    assert_eq!(
        code(admin(&api, a, Method::POST, PLAT1).json(&json!({"workDate": "2026-11-06", "duration": "1h"})))
            .await,
        (409, json!("node.archived"))
    );
    assert_eq!(
        code(admin(&api, a, Method::DELETE, &path).header("if-match", "*")).await,
        (409, json!("node.archived"))
    );
    let listed = ok(admin(&api, a, Method::GET, PLAT1), 200).await;
    assert_eq!(
        (&listed["canLog"], &listed["totalMinutes"]),
        (&json!(false), &json!(60))
    );
}

#[tokio::test]
async fn changing_the_entry_of_someone_does_not_tell_their_time_elsewhere() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let plat = project(&api, t, "PLAT", &["Sign in"]).await;
    let other = project(&api, t, "SECRET", &["Hidden"]).await;
    let lucas = member_with(&api, &db, t, &plat, "Node admin").await;
    let camille = member_with(&api, &db, t, &plat, "Contributor").await;
    let contributor: Uuid = infra::sqlx::query_scalar(
        "SELECT id FROM role WHERE tenant_id = $1 AND label ->> 'en' = 'Contributor'",
    )
    .bind(t.id)
    .fetch_one(&db.owner_pool)
    .await
    .unwrap();
    ok(
        admin(&api, t, Method::POST, &format!("/api/v1/nodes/{other}/grants"))
            .json(&json!({"roleId": contributor, "accountId": camille.account})),
        201,
    )
    .await;
    let entry = |duration: &str| json!({"workDate": "2026-11-06", "duration": duration});
    let logged = ok(
        as_member(&api, t, &camille, Method::POST, PLAT1).json(&entry("1h")),
        201,
    )
    .await;
    let hidden = "/api/v1/issues/SECRET-1/time-entries";
    ok(
        as_member(&api, t, &camille, Method::POST, hidden).json(&entry("8h")),
        201,
    )
    .await;
    let path = format!("/api/v1/time-entries/{}", logged["id"].as_str().unwrap());
    let change = |who| {
        as_member(&api, t, who, Method::PUT, &path)
            .header("if-match", "*")
            .json(&entry("20h"))
    };
    // Its author knows their own day.
    assert_eq!(
        refused(change(&camille)).await,
        (400, vec![("duration".to_owned(), "day_limit".to_owned())])
    );
    ok(change(&lucas), 200).await;
}

/// The insertion of an entry shares its ticket's lock (foreign key), and the
/// remaining work takes it alone: two members doing one then the other would
/// wait for each other.
#[tokio::test]
async fn time_logged_at_once_on_a_ticket_is_all_kept() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    project(&api, t, "PLAT", &["Migrate to OIDC"]).await;

    // Another transaction shares the ticket: both requests go as far as they
    // can before they need it alone.
    let mut sharing = infra::db::begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    infra::sqlx::query("SELECT id FROM issue WHERE key = 'PLAT-1' FOR KEY SHARE")
        .fetch_one(&mut *sharing)
        .await
        .unwrap();
    // On two days: the entries of one person on one day already take turns.
    let log = |day: &str| {
        let request = admin(&api, t, Method::POST, PLAT1).json(&json!({"workDate": day, "duration": "1h"}));
        tokio::spawn(send(request))
    };
    let (first, second) = (log("2026-11-05"), log("2026-11-06"));
    let mut waiting = 0;
    for _ in 0..100 {
        waiting = infra::sqlx::query_scalar::<_, i64>(
            "SELECT count(DISTINCT l.pid) FROM pg_locks l JOIN pg_stat_activity a ON a.pid = l.pid
             WHERE a.datname = current_database() AND NOT l.granted",
        )
        .fetch_one(&db.owner_pool)
        .await
        .unwrap();
        if waiting == 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(waiting, 2, "both requests should wait for the ticket");
    sharing.commit().await.unwrap();

    let ((first, a), (second, b)) = (first.await.unwrap(), second.await.unwrap());
    assert_eq!((first, second), (201, 201), "{a} {b}");
    let listed = ok(admin(&api, t, Method::GET, PLAT1), 200).await;
    assert_eq!(listed["totalMinutes"], 120);
}
