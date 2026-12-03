//! Integration tests of recurring series (L11-US01) on real PostgreSQL and
//! Valkey: the preview of a form (its RRULE, weekly, monthly on the nth
//! weekday, an end after N, exceptions, public holidays and a part-timer's
//! days off per non-working day policy), its refusals; creating a series
//! with its resources and next occurrences, reading and listing it; who
//! creates; archived projects; tenant isolation. Its occurrences as tickets
//! (L11-US02): queued on save, listed upcoming and past, linked from their
//! ticket, listed on their resources; the tenant's window. Their future
//! load (L11-US03): in the heatmap and its cells months ahead, in the
//! overload check of later assignments, and the capacity checked over a
//! series' horizon in its preview and on save (refused, forced, or saved
//! in warning mode).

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

/// The field errors of a refused request, sorted.
async fn refused(request: reqwest::RequestBuilder) -> Vec<(String, String)> {
    let (status, body) = send(request).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["code"], "validation_failed", "{body}");
    let mut errors: Vec<(String, String)> = body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["field"].as_str().unwrap().to_owned(),
                e["code"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    errors.sort();
    errors
}

fn errors(list: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut errors: Vec<(String, String)> = list
        .iter()
        .map(|(f, c)| ((*f).to_owned(), (*c).to_owned()))
        .collect();
    errors.sort();
    errors
}

/// The project `key`: its id, and the ids of its types by key.
async fn project(api: &TestApi, tenant: &SeedTenant, key: &str) -> (String, Value) {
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
    let mut types = serde_json::Map::new();
    for t in form["types"].as_array().unwrap() {
        types.insert(t["key"].as_str().unwrap().to_owned(), t["id"].clone());
    }
    (node["id"].as_str().unwrap().to_owned(), Value::Object(types))
}

async fn resource(api: &TestApi, tenant: &SeedTenant, name: &str) -> String {
    let created = ok(
        admin(api, tenant, Method::POST, "/api/v1/resources")
            .json(&json!({"kind": "generic", "displayName": name})),
        201,
    )
    .await;
    created["id"].as_str().unwrap().to_owned()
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

struct Member {
    cookie: String,
    csrf: String,
}

/// A member granted the default role `role` (English label) on `node`.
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
    Member { cookie, csrf }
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

const PREVIEW: &str = "/api/v1/recurring-series/preview";

/// The `(date, plannedDate)` of the occurrences of a preview or a series.
fn dates(occurrences: &Value) -> Vec<(String, String)> {
    occurrences
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            (
                o["date"].as_str().unwrap().to_owned(),
                o["plannedDate"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn same(days: &[&str]) -> Vec<(String, String)> {
    days.iter().map(|d| ((*d).to_owned(), (*d).to_owned())).collect()
}

#[tokio::test]
async fn the_preview_gives_the_rule_and_its_occurrences() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let preview = |body: Value, limit: usize| {
        admin(&api, t, Method::POST, &format!("{PREVIEW}?limit={limit}")).json(&body)
    };

    // Weekly on Monday and Thursday from 9 November 2026.
    let weekly = ok(
        preview(
            json!({"frequency": "weekly", "weekdays": ["th", "mo"], "startsOn": "2026-11-09"}),
            6,
        ),
        200,
    )
    .await;
    assert_eq!(weekly["rule"], "FREQ=WEEKLY;BYDAY=MO,TH");
    assert_eq!(
        dates(&weekly["occurrences"]),
        same(&[
            "2026-11-09",
            "2026-11-12",
            "2026-11-16",
            "2026-11-19",
            "2026-11-23",
            "2026-11-26"
        ])
    );
    assert_eq!(weekly["more"], true);

    // Monthly on the 2nd Tuesday.
    let monthly = ok(
        preview(
            json!({"frequency": "monthly", "monthWeek": 2, "monthWeekday": "tu", "startsOn": "2026-11-01"}),
            3,
        ),
        200,
    )
    .await;
    assert_eq!(monthly["rule"], "FREQ=MONTHLY;BYDAY=2TU");
    assert_eq!(
        dates(&monthly["occurrences"]),
        same(&["2026-11-10", "2026-12-08", "2027-01-12"])
    );

    // After 10 occurrences: exactly 10; one removed leaves 9.
    let ten = json!({"frequency": "weekly", "startsOn": "2026-11-09", "count": 10});
    let all = ok(preview(ten.clone(), 50), 200).await;
    assert_eq!(all["rule"], "FREQ=WEEKLY;COUNT=10");
    assert_eq!(
        (all["occurrences"].as_array().unwrap().len(), &all["more"]),
        (10, &json!(false))
    );
    let mut fewer = ten;
    fewer["exceptions"] = json!(["2026-11-16"]);
    let fewer = ok(preview(fewer, 50), 200).await;
    assert_eq!(fewer["occurrences"].as_array().unwrap().len(), 9);
    assert!(
        dates(&fewer["occurrences"])
            .iter()
            .all(|(d, _)| d != "2026-11-16")
    );

    // Fridays over Christmas and New Year's Day (French public holidays of
    // the tenant calendar): moved forward, back, or dropped.
    let fridays = |policy: &str| json!({"frequency": "weekly", "startsOn": "2026-12-18", "endsOn": "2027-01-08", "nonWorkingDay": policy});
    let next = ok(preview(fridays("next"), 10), 200).await;
    assert_eq!(
        dates(&next["occurrences"]),
        vec![
            ("2026-12-18".to_owned(), "2026-12-18".to_owned()),
            ("2026-12-28".to_owned(), "2026-12-25".to_owned()),
            ("2027-01-04".to_owned(), "2027-01-01".to_owned()),
            ("2027-01-08".to_owned(), "2027-01-08".to_owned()),
        ]
    );
    let previous = ok(preview(fridays("previous"), 10), 200).await;
    assert_eq!(
        dates(&previous["occurrences"])
            .into_iter()
            .map(|(d, _)| d)
            .collect::<Vec<_>>(),
        ["2026-12-18", "2026-12-24", "2026-12-31", "2027-01-08"]
    );
    let skip = ok(preview(fridays("skip"), 10), 200).await;
    assert_eq!(dates(&skip["occurrences"]), same(&["2026-12-18", "2027-01-08"]));

    // The first resource's calendar: a part-timer off on Wednesdays, and a
    // day off of their own; the second resource changes nothing.
    let part_timer = resource(&api, t, "Camille Martin").await;
    let other = resource(&api, t, "Dominique Bernard").await;
    ok(
        admin(
            &api,
            t,
            Method::POST,
            &format!("/api/v1/resources/{part_timer}/capacity-patterns"),
        )
        .json(&json!({"effectiveFrom": "2026-01-01", "minutes": [420, 420, 0, 420, 420, 0, 0]})),
        201,
    )
    .await;
    ok(
        admin(
            &api,
            t,
            Method::POST,
            &format!("/api/v1/resources/{part_timer}/exceptions"),
        )
        .json(&json!({"day": "2026-11-13", "kind": "non_working"})),
        201,
    )
    .await;
    let daily = ok(
        preview(
            json!({"frequency": "daily", "startsOn": "2026-11-09", "endsOn": "2026-11-15",
                   "resourceIds": [part_timer, other]}),
            10,
        ),
        200,
    )
    .await;
    assert_eq!(
        dates(&daily["occurrences"])
            .into_iter()
            .map(|(d, _)| d)
            .collect::<Vec<_>>(),
        // Wednesday 11 November is also a holiday; Friday 13 is their day off.
        ["2026-11-09", "2026-11-10", "2026-11-12", "2026-11-16"]
    );
    // Without resources: the tenant calendar only.
    let tenant_only = ok(
        preview(
            json!({"frequency": "daily", "startsOn": "2026-11-09", "endsOn": "2026-11-15"}),
            10,
        ),
        200,
    )
    .await;
    assert_eq!(
        dates(&tenant_only["occurrences"])
            .into_iter()
            .map(|(d, _)| d)
            .collect::<Vec<_>>(),
        [
            "2026-11-09",
            "2026-11-10",
            "2026-11-12",
            "2026-11-13",
            "2026-11-16"
        ]
    );

    // Any member previews.
    let member = db.add_member(t, TenantRole::Member).await.account_id;
    let (cookie, csrf) = session(&api, t, member).await;
    let (status, _) = send(
        api.anonymous(Method::POST, t, PREVIEW)
            .header("cookie", cookie)
            .header("x-csrf-token", csrf)
            .json(&json!({"frequency": "daily", "startsOn": "2026-11-09"})),
    )
    .await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn the_preview_refuses_what_the_form_cannot_be() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let gone = resource(&api, t, "Former contractor").await;
    ok(
        admin(&api, t, Method::PUT, &format!("/api/v1/resources/{gone}"))
            .header("if-match", "*")
            .json(&json!({"kind": "generic", "displayName": "Former contractor", "active": false})),
        200,
    )
    .await;
    let kept = resource(&api, t, "Camille Martin").await;
    let cases = [
        (
            json!({"frequency": "daily", "interval": 0, "weekdays": ["mo"], "startsOn": "2026-11-09",
                   "endsOn": "2026-11-01"}),
            vec![
                ("interval", "out_of_range"),
                ("weekdays", "not_allowed"),
                ("endsOn", "before_start"),
            ],
        ),
        (
            json!({"frequency": "monthly", "monthWeek": 2, "startsOn": "2026-11-09", "count": 3,
                   "endsOn": "2027-01-01"}),
            vec![("monthWeekday", "required"), ("count", "not_allowed")],
        ),
        (
            json!({"frequency": "monthly", "monthDay": 32, "startsOn": "2026-11-09", "count": 1001}),
            vec![("monthDay", "out_of_range"), ("count", "out_of_range")],
        ),
        (
            json!({"frequency": "monthly", "monthDay": 3, "monthWeek": 1, "monthWeekday": "mo",
                   "startsOn": "2026-11-09"}),
            vec![("monthWeek", "not_allowed")],
        ),
        (
            json!({"frequency": "weekly", "startsOn": "2026-11-09", "resourceIds": [kept, kept]}),
            vec![("resourceIds", "duplicate")],
        ),
        (
            json!({"frequency": "weekly", "startsOn": "2026-11-09", "resourceIds": [kept, gone]}),
            vec![("resourceIds", "unknown_resource")],
        ),
        (
            json!({"frequency": "weekly", "startsOn": "2026-11-09", "resourceIds": [Uuid::nil()]}),
            vec![("resourceIds", "unknown_resource")],
        ),
    ];
    for (body, expected) in cases {
        assert_eq!(
            refused(admin(&api, t, Method::POST, PREVIEW).json(&body)).await,
            errors(&expected),
            "{body}"
        );
    }
    let body = json!({"frequency": "daily", "startsOn": "2026-11-09"});
    for limit in ["0", "51", "x"] {
        let (status, problem) =
            send(admin(&api, t, Method::POST, &format!("{PREVIEW}?limit={limit}")).json(&body)).await;
        assert_eq!(
            (status, &problem["code"]),
            (400, &json!("invalid_query")),
            "{limit}"
        );
    }
    let (status, _) = send(
        admin(&api, t, Method::POST, PREVIEW).json(&json!({"frequency": "hourly", "startsOn": "2026-11-09"})),
    )
    .await;
    assert_eq!(status, 400);
}

async fn outbox(db: &TestDb, tenant: &SeedTenant, kind: &str) -> Vec<Value> {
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

async fn today(db: &TestDb, t: &SeedTenant) -> Date {
    infra::sqlx::query_scalar("SELECT (now() AT TIME ZONE time_zone)::date FROM tenant WHERE id = $1")
        .bind(t.id)
        .fetch_one(&db.owner_pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn project_managers_create_series_and_members_read_them() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let (run, types) = project(&api, t, "RUN").await;
    let camille = resource(&api, t, "Camille Martin").await;
    let dominique = resource(&api, t, "Dominique Bernard").await;
    let series_path = format!("/api/v1/nodes/{run}/recurring-series");
    let body = json!({
        "summary": "  Weekly on-call duty ", "typeId": types["task"], "priority": "high", "duration": "3h",
        "frequency": "weekly", "weekdays": ["mo", "th"], "startsOn": "2026-11-09",
        "exceptions": ["2026-11-19", "2026-11-19"], "nonWorkingDay": "next",
        "resourceIds": [dominique, camille]
    });

    // A project manager creates it.
    let manager = member_with(&api, &db, t, &run, "Project manager").await;
    let (status, created) = send(as_member(&api, t, &manager, Method::POST, &series_path).json(&body)).await;
    assert_eq!(status, 201, "{created}");
    let id = created["id"].as_str().unwrap().to_owned();
    assert_eq!(created["summary"], "Weekly on-call duty");
    assert_eq!(created["typeId"], types["task"]);
    assert_eq!(created["priority"], "high");
    assert_eq!(created["durationMinutes"], 180);
    assert_eq!(created["rule"], "FREQ=WEEKLY;BYDAY=MO,TH");
    assert_eq!(
        (&created["frequency"], &created["interval"], &created["weekdays"]),
        (&json!("weekly"), &json!(1), &json!(["mo", "th"]))
    );
    assert_eq!(
        (&created["endsOn"], &created["count"], &created["monthDay"]),
        (&Value::Null, &Value::Null, &Value::Null)
    );
    assert_eq!(created["exceptions"], json!(["2026-11-19"]));
    assert_eq!(created["nonWorkingDay"], "next");
    // The member has no time zone of their own: the tenant's.
    assert_eq!(created["timeZone"], "Europe/Paris");
    assert_eq!(
        created["resources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["Dominique Bernard", "Camille Martin"]
    );
    // Its next 10 occurrences, from today, on Mondays and Thursdays.
    let today = today(&db, t).await;
    let next = dates(&created["nextOccurrences"]);
    assert_eq!(next.len(), 10);
    for (date, _) in &next {
        let parts: Vec<u32> = date.split('-').map(|p| p.parse().unwrap()).collect();
        let day = Date::from_calendar_date(
            i32::try_from(parts[0]).unwrap(),
            time::Month::try_from(u8::try_from(parts[1]).unwrap()).unwrap(),
            u8::try_from(parts[2]).unwrap(),
        )
        .unwrap();
        assert!(day >= today, "{date}");
        // Mondays and Thursdays, a day later off a public holiday.
        assert!(
            matches!(
                day.weekday(),
                time::Weekday::Monday
                    | time::Weekday::Tuesday
                    | time::Weekday::Thursday
                    | time::Weekday::Friday
            ),
            "{date}"
        );
    }

    // Read back, alone and with the project's.
    let (status, read) = send(admin(
        &api,
        t,
        Method::GET,
        &format!("/api/v1/recurring-series/{id}"),
    ))
    .await;
    assert_eq!(status, 200);
    assert_eq!(read, created);
    let reader = member_with(&api, &db, t, &run, "Reader").await;
    let listed = ok(as_member(&api, t, &reader, Method::GET, &series_path), 200).await;
    assert_eq!(listed["items"].as_array().unwrap().len(), 1);
    assert_eq!(listed["items"][0]["id"], json!(id));
    assert_eq!(listed["items"][0]["nextOccurrences"], json!([]));
    assert_eq!(listed["canCreate"], false);
    let listed = ok(as_member(&api, t, &manager, Method::GET, &series_path), 200).await;
    assert_eq!(listed["canCreate"], true);

    // Written to the outbox.
    let events = outbox(&db, t, "series.created").await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["seriesId"], json!(id));
    assert_eq!(events[0]["rule"], "FREQ=WEEKLY;BYDAY=MO,TH");

    // Contributors create tickets but assign no resources: refused.
    let contributor = member_with(&api, &db, t, &run, "Contributor").await;
    let (status, problem) =
        send(as_member(&api, t, &contributor, Method::POST, &series_path).json(&body)).await;
    assert_eq!((status, &problem["code"]), (403, &json!("permission.denied")));
    let (status, _) = send(as_member(&api, t, &reader, Method::POST, &series_path).json(&body)).await;
    assert_eq!(status, 403);

    // A time zone of its own, kept.
    let mut in_new_york = body.clone();
    in_new_york["timeZone"] = json!("America/New_York");
    let created = ok(admin(&api, t, Method::POST, &series_path).json(&in_new_york), 201).await;
    assert_eq!(created["timeZone"], "America/New_York");
}

#[tokio::test]
async fn a_series_is_refused_field_by_field_and_on_archived_projects() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let (run, types) = project(&api, t, "RUN").await;
    let series_path = format!("/api/v1/nodes/{run}/recurring-series");
    let base = json!({"frequency": "weekly", "startsOn": "2026-11-09"});
    let with = |extra: Value| {
        let mut body = base.clone();
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        admin(&api, t, Method::POST, &series_path).json(&body)
    };
    assert_eq!(
        refused(with(json!({"summary": " ", "interval": 100}))).await,
        errors(&[
            ("summary", "required"),
            ("typeId", "required"),
            ("duration", "required"),
            ("interval", "out_of_range"),
        ])
    );
    assert_eq!(
        refused(with(
            json!({"summary": "x".repeat(256), "typeId": types["subtask"], "duration": "soon",
                            "timeZone": "Mars/Olympus"})
        ))
        .await,
        errors(&[
            ("summary", "too_long"),
            ("typeId", "not_allowed"),
            ("duration", "invalid"),
            ("timeZone", "invalid"),
        ])
    );
    assert_eq!(
        refused(with(
            json!({"summary": "On call", "typeId": types["epic"], "durationMinutes": 1441})
        ))
        .await,
        errors(&[("typeId", "not_allowed"), ("durationMinutes", "out_of_range")])
    );
    assert_eq!(
        refused(with(
            json!({"summary": "On call", "typeId": Uuid::nil(), "duration": "1h",
                            "durationMinutes": 60})
        ))
        .await,
        errors(&[("typeId", "not_found"), ("durationMinutes", "not_allowed")])
    );

    // An archived project takes no series.
    let valid = json!({"summary": "On call", "typeId": types["task"], "duration": "1h",
                       "frequency": "daily", "startsOn": "2026-11-09"});
    ok(
        admin(&api, t, Method::PUT, &format!("/api/v1/nodes/{run}/archiving"))
            .header("if-match", "*")
            .json(&json!({"archived": true})),
        200,
    )
    .await;
    let (status, problem) = send(admin(&api, t, Method::POST, &series_path).json(&valid)).await;
    assert_eq!((status, &problem["code"]), (409, &json!("node.archived")));
    let listed = ok(admin(&api, t, Method::GET, &series_path), 200).await;
    assert_eq!(listed["canCreate"], false);
}

#[tokio::test]
async fn series_stay_in_their_tenant() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let (run, types) = project(&api, a, "RUN").await;
    let theirs = resource(&api, b, "Someone else").await;
    let created = ok(
        admin(
            &api,
            a,
            Method::POST,
            &format!("/api/v1/nodes/{run}/recurring-series"),
        )
        .json(
            &json!({"summary": "On call", "typeId": types["task"], "duration": "1h",
                      "frequency": "daily", "startsOn": "2026-11-09"}),
        ),
        201,
    )
    .await;
    let id = created["id"].as_str().unwrap();
    let (status, _) = send(admin(
        &api,
        b,
        Method::GET,
        &format!("/api/v1/recurring-series/{id}"),
    ))
    .await;
    assert_eq!(status, 404);
    let (status, _) = send(admin(
        &api,
        b,
        Method::GET,
        &format!("/api/v1/nodes/{run}/recurring-series"),
    ))
    .await;
    assert_eq!(status, 404);
    // Another tenant's resource is unknown.
    assert_eq!(
        refused(
            admin(&api, a, Method::POST, PREVIEW)
                .json(&json!({"frequency": "daily", "startsOn": "2026-11-09", "resourceIds": [theirs]}))
        )
        .await,
        errors(&[("resourceIds", "unknown_resource")])
    );
}

/// Runs the occurrences' creation in `t`, as the worker does.
async fn materialize(db: &TestDb, t: &SeedTenant) -> infra::occurrences::Materialized {
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    let done = infra::occurrences::materialize(&mut tx, None).await.unwrap();
    tx.commit().await.unwrap();
    done
}

async fn queued(db: &TestDb, t: &SeedTenant) -> Vec<Value> {
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    let jobs: Vec<Value> = infra::sqlx::query_scalar(
        "SELECT payload FROM job WHERE kind = 'series.materialize' ORDER BY created_at, id",
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    jobs
}

#[tokio::test]
async fn occurrences_are_queued_on_save_listed_and_linked_from_their_tickets() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (t, b) = (&db.tenant_a, &db.tenant_b);
    let (run, types) = project(&api, t, "RUN").await;
    let camille = resource(&api, t, "Camille Martin").await;
    let created = ok(
        admin(
            &api,
            t,
            Method::POST,
            &format!("/api/v1/nodes/{run}/recurring-series"),
        )
        .json(&json!({
            "summary": "Daily stand-up", "typeId": types["task"], "duration": "15m",
            "frequency": "daily", "startsOn": "2026-11-02", "resourceIds": [camille]
        })),
        201,
    )
    .await;
    let id = created["id"].as_str().unwrap().to_owned();
    assert_eq!(created["project"]["key"], "RUN");
    // Its creation queued, for this series.
    assert_eq!(queued(&db, t).await, [json!({"seriesId": id})]);
    let done = materialize(&db, t).await;
    assert!(done.tickets > 0);

    // Upcoming: from today on, soonest first, with their status; none past.
    let today = today(&db, t).await.to_string();
    let path = format!("/api/v1/recurring-series/{id}/occurrences");
    let upcoming = ok(admin(&api, t, Method::GET, &path), 200).await;
    let items = upcoming["items"].as_array().unwrap();
    assert_eq!(items.len(), done.tickets.min(50));
    assert!(items[0]["date"].as_str().unwrap() >= today.as_str());
    assert!(
        items
            .windows(2)
            .all(|w| w[0]["date"].as_str() < w[1]["date"].as_str())
    );
    assert_eq!(items[0]["status"]["category"], "todo");
    assert_eq!(items[0]["summary"], "Daily stand-up");
    let past = ok(admin(&api, t, Method::GET, &format!("{path}?when=past")), 200).await;
    assert_eq!(past["items"], json!([]));
    let few = ok(admin(&api, t, Method::GET, &format!("{path}?limit=2")), 200).await;
    assert_eq!(few["items"].as_array().unwrap().len(), 2);
    for query in ["limit=0", "limit=201", "when=soon"] {
        let (status, _) = send(admin(&api, t, Method::GET, &format!("{path}?{query}"))).await;
        assert_eq!(status, 400, "{query}");
    }

    // The ticket links back to its series.
    let ticket = items[0]["key"].as_str().unwrap();
    let issue = ok(
        admin(&api, t, Method::GET, &format!("/api/v1/issues/{ticket}")),
        200,
    )
    .await;
    assert_eq!(issue["series"]["id"], json!(id));
    assert_eq!(issue["series"]["summary"], "Daily stand-up");
    assert_eq!(issue["series"]["occurrenceDate"], items[0]["occurrenceDate"]);
    // Other tickets have none.
    let one_off = ok(
        admin(&api, t, Method::POST, "/api/v1/projects/RUN/issues")
            .json(&json!({"typeId": types["task"], "summary": "One-off"})),
        201,
    )
    .await;
    assert_eq!(one_off["summary"], "One-off");
    assert!(one_off.get("series").is_none(), "{one_off}");

    // The resource's series.
    let mine = ok(
        admin(
            &api,
            t,
            Method::GET,
            &format!("/api/v1/resources/{camille}/recurring-series"),
        ),
        200,
    )
    .await;
    assert_eq!(mine["items"].as_array().unwrap().len(), 1);
    assert_eq!(mine["items"][0]["project"]["name"], "RUN");

    // Another tenant sees none of it.
    let (status, _) = send(admin(&api, b, Method::GET, &path)).await;
    assert_eq!(status, 404);
    let (status, _) = send(admin(
        &api,
        b,
        Method::GET,
        &format!("/api/v1/resources/{camille}/recurring-series"),
    ))
    .await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn the_window_is_a_workload_setting_and_a_new_one_queues_the_occurrences() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let settings = ok(
        admin(&api, t, Method::GET, "/api/v1/tenant/workload-settings"),
        200,
    )
    .await;
    assert_eq!(settings["occurrenceWindowDays"], 90);
    let body = |days: Value| {
        json!({"defaultCapacityMinutes": [420, 420, 420, 420, 420, 0, 0], "overloadTolerancePercent": 0,
               "overloadMode": "blocking", "occurrenceWindowDays": days})
    };
    for days in [6, 366] {
        assert_eq!(
            refused(
                admin(&api, t, Method::PUT, "/api/v1/tenant/workload-settings")
                    .header("if-match", "*")
                    .json(&body(json!(days)))
            )
            .await,
            errors(&[("occurrenceWindowDays", "out_of_range")]),
            "{days}"
        );
    }
    let changed = ok(
        admin(&api, t, Method::PUT, "/api/v1/tenant/workload-settings")
            .header("if-match", "*")
            .json(&body(json!(30))),
        200,
    )
    .await;
    assert_eq!(changed["occurrenceWindowDays"], 30);
    assert_eq!(queued(&db, t).await, [json!({"seriesId": null})]);
    // Left out: unchanged, nothing queued.
    let mut same = body(Value::Null);
    same.as_object_mut().unwrap().remove("occurrenceWindowDays");
    let kept = ok(
        admin(&api, t, Method::PUT, "/api/v1/tenant/workload-settings")
            .header("if-match", "*")
            .json(&same),
        200,
    )
    .await;
    assert_eq!(kept["occurrenceWindowDays"], 30);
    assert_eq!(queued(&db, t).await.len(), 1);
}

/// `date` as the API writes it.
fn day(date: Date) -> String {
    date.to_string()
}

/// The first Monday after `date`.
fn next_monday(date: Date) -> Date {
    date + time::Duration::days(7 - i64::from(date.weekday().number_days_from_monday()))
}

#[tokio::test]
async fn future_load_counts_in_the_workload_and_the_capacity_is_checked_over_the_horizon() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    // No public holiday: every Monday is a working day of 7 h.
    infra::sqlx::query("UPDATE calendar SET holiday_set = 'none' WHERE tenant_id = $1 AND kind = 'tenant'")
        .bind(t.id)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    let (run, types) = project(&api, t, "RUN").await;
    let camille = resource(&api, t, "Camille Martin").await;
    let today = today(&db, t).await;
    let start = next_monday(today);
    let series_path = format!("/api/v1/nodes/{run}/recurring-series");
    let weekly = |summary: &str| {
        json!({
            "summary": summary, "typeId": types["task"], "duration": "3h", "frequency": "weekly",
            "weekdays": ["mo"], "startsOn": day(start), "resourceIds": [camille]
        })
    };

    // An endless weekly series of 3 h: checked over 12 months from its
    // start, no conflict.
    let preview = ok(
        admin(&api, t, Method::POST, PREVIEW).json(&weekly("Weekly on-call duty")),
        200,
    )
    .await;
    let capacity = &preview["capacity"];
    assert_eq!(capacity["from"], day(start));
    let year_on = Date::from_calendar_date(start.year() + 1, start.month(), start.day()).unwrap();
    assert_eq!(capacity["through"], day(year_on - time::Duration::days(1)));
    assert_eq!(
        (&capacity["endless"], &capacity["occurrences"], &capacity["mode"]),
        (&json!(true), &json!(53), &json!("blocking"))
    );
    assert_eq!(
        (&capacity["conflictCount"], &capacity["conflicts"]),
        (&json!(0), &json!([]))
    );
    assert!(
        preview["occurrences"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["conflict"] == false)
    );
    // Without a duration or a resource: not checked.
    let mut bare = weekly("Weekly on-call duty");
    bare.as_object_mut().unwrap().remove("duration");
    assert_eq!(
        ok(admin(&api, t, Method::POST, PREVIEW).json(&bare), 200).await["capacity"],
        Value::Null
    );
    ok(
        admin(&api, t, Method::POST, &series_path).json(&weekly("Weekly on-call duty")),
        201,
    )
    .await;

    // Five months ahead, far beyond the 90-day window: 3 h on each Monday.
    let later = start + time::Duration::weeks(21);
    let heatmap = ok(
        admin(
            &api,
            t,
            Method::GET,
            &format!(
                "/api/v1/workload/heatmap?scale=week&from={}&to={}",
                day(later),
                day(later + time::Duration::days(13))
            ),
        ),
        200,
    )
    .await;
    let row = heatmap["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["resource"]["displayName"] == "Camille Martin")
        .unwrap();
    assert_eq!(row["load"], json!([180, 180]));
    // Its cell tells the series apart from tickets.
    let cell = ok(
        admin(
            &api,
            t,
            Method::GET,
            &format!(
                "/api/v1/workload/cell?resourceId={camille}&from={}&to={}",
                day(later),
                day(later + time::Duration::days(13))
            ),
        ),
        200,
    )
    .await;
    let items = cell["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{cell}");
    assert_eq!(items[0]["issue"], Value::Null);
    assert_eq!(items[0]["series"]["summary"], "Weekly on-call duty");
    assert_eq!(items[0]["series"]["project"]["key"], "RUN");
    assert_eq!(items[0]["minutes"], 360);

    // An assignment in month 6 on a Monday the series loads: its 3 h count.
    let monday = start + time::Duration::weeks(26);
    ok(
        admin(&api, t, Method::POST, "/api/v1/projects/RUN/issues")
            .json(&json!({"typeId": types["story"], "summary": "Migration"})),
        201,
    )
    .await;
    let five_hours = json!({"resourceId": camille, "segments": [
        {"start": day(monday), "end": day(monday), "mode": "hours_per_day", "value": 300}
    ]});
    let (status, problem) =
        send(admin(&api, t, Method::POST, "/api/v1/issues/RUN-1/assignments").json(&five_hours)).await;
    assert_eq!(status, 409, "{problem}");
    assert_eq!(problem["code"], "workload.overload");
    assert_eq!(problem["overload"]["days"][0]["date"], day(monday));
    assert_eq!(problem["overload"]["days"][0]["plannedMinutes"], 480);
    let mut forced = five_hours;
    forced["force"] = json!(true);
    ok(
        admin(&api, t, Method::POST, "/api/v1/issues/RUN-1/assignments").json(&forced),
        201,
    )
    .await;

    // A second series over the same Mondays: 3 + 3 h fit, except on that
    // Monday (3 + 5 + 3 h). The preview tells it, the occurrence marked…
    let second = weekly("Weekly backup check");
    let preview = ok(
        admin(&api, t, Method::POST, &format!("{PREVIEW}?limit=50")).json(&second),
        200,
    )
    .await;
    let capacity = &preview["capacity"];
    assert_eq!(capacity["conflictCount"], 1);
    let conflict = &capacity["conflicts"][0];
    assert_eq!(conflict["date"], day(monday));
    assert_eq!(conflict["resourceId"], json!(camille));
    assert_eq!(conflict["resourceName"], "Camille Martin");
    assert_eq!(
        (
            &conflict["plannedMinutes"],
            &conflict["availableMinutes"],
            &conflict["limitMinutes"]
        ),
        (&json!(660), &json!(420), &json!(420))
    );
    let marked: Vec<&str> = preview["occurrences"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["conflict"] == true)
        .map(|o| o["date"].as_str().unwrap())
        .collect();
    assert_eq!(marked, [day(monday)]);
    // …saving it is refused in blocking mode, the day listed…
    let (status, problem) = send(admin(&api, t, Method::POST, &series_path).json(&second)).await;
    assert_eq!(status, 409, "{problem}");
    assert_eq!(problem["code"], "workload.overload");
    assert_eq!(problem["overload"]["forceable"], true);
    let days = problem["overload"]["days"].as_array().unwrap();
    assert_eq!(days.len(), 1);
    assert_eq!(
        (&days[0]["date"], &days[0]["resourceName"]),
        (&json!(day(monday)), &json!("Camille Martin"))
    );
    // …unless forced, traced in its event.
    let mut forced = second;
    forced["force"] = json!(true);
    ok(admin(&api, t, Method::POST, &series_path).json(&forced), 201).await;
    let events = outbox(&db, t, "series.created").await;
    assert_eq!(events[0]["forcedOverloads"], Value::Null);
    assert_eq!(events[1]["forcedOverloads"][0]["date"], day(monday));
    assert_eq!(events[1]["forcedOverloads"][0]["plannedMinutes"], 660);

    // In warning mode, a series overloading a day is saved.
    infra::sqlx::query("UPDATE tenant SET overload_mode = 'warning' WHERE id = $1")
        .bind(t.id)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    let preview = ok(
        admin(&api, t, Method::POST, PREVIEW).json(&weekly("Weekly audit")),
        200,
    )
    .await;
    assert_eq!(preview["capacity"]["mode"], "warning");
    assert!(preview["capacity"]["conflictCount"].as_u64().unwrap() >= 1);
    ok(
        admin(&api, t, Method::POST, &series_path).json(&weekly("Weekly audit")),
        201,
    )
    .await;

    // A bounded series is checked up to its end, even beyond 12 months.
    let mut bounded = weekly("Quarterly review");
    let until = start + time::Duration::weeks(80);
    bounded["endsOn"] = json!(day(until));
    let preview = ok(admin(&api, t, Method::POST, PREVIEW).json(&bounded), 200).await;
    assert_eq!(preview["capacity"]["endless"], false);
    assert_eq!(
        preview["capacity"]["through"],
        day(until + time::Duration::days(31))
    );
    assert_eq!(preview["capacity"]["occurrences"], 81);
}
