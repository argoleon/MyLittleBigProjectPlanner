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
//! in warning mode). Edits and deletions (L11-US04): this occurrence, this
//! and the following ones, or all; past, completed and detached tickets
//! untouched; dropped tickets deleted unless worked on; a ticket edited on
//! its own detached; overloads refused; history. Missed occurrences
//! (L11-US05): late on the ticket, in lists and for the query language,
//! no longer once done; the series' policy for them. Fixed time slots
//! (L11-US06): booked by each occurrence ticket in the series' time zone,
//! loading the slot's length; an overlap, booked or to come from another
//! series, shown by the preview and refusing the save; a change re-booking
//! them; a ticket moved releasing its slot; the form checked field by
//! field.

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
    // Without a fixed time (L11-US06): the daily load only, no slot booked.
    assert!(done.assignments > 0);
    assert_eq!((done.slots, done.overlapping), (0, 0));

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

/// A weekly series on Mondays of 3 h from the next Monday, of Camille, in
/// a project without public holidays; its tickets made over the window:
/// the series' id, the resource's, and the occurrence tickets by key.
async fn edited_setup(
    api: &TestApi,
    db: &TestDb,
    t: &SeedTenant,
) -> (String, String, Value, Vec<(String, String)>) {
    infra::sqlx::query("UPDATE calendar SET holiday_set = 'none' WHERE tenant_id = $1 AND kind = 'tenant'")
        .bind(t.id)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    let (run, types) = project(api, t, "RUN").await;
    let camille = resource(api, t, "Camille Martin").await;
    let start = next_monday(today(db, t).await);
    let created = ok(
        admin(api, t, Method::POST, &format!("/api/v1/nodes/{run}/recurring-series")).json(&json!({
            "summary": "Weekly on-call duty", "typeId": types["task"], "duration": "3h", "frequency": "weekly",
            "weekdays": ["mo"], "startsOn": day(start), "resourceIds": [camille]
        })),
        201,
    )
    .await;
    materialize(db, t).await;
    let id = created["id"].as_str().unwrap().to_owned();
    let tickets = upcoming(api, t, &id).await;
    (id, camille, types, tickets)
}

/// The local date `text` (`YYYY-MM-DD`).
fn date_of(text: &str) -> Date {
    let parts: Vec<u32> = text.split('-').map(|p| p.parse().unwrap()).collect();
    Date::from_calendar_date(
        i32::try_from(parts[0]).unwrap(),
        time::Month::try_from(u8::try_from(parts[1]).unwrap()).unwrap(),
        u8::try_from(parts[2]).unwrap(),
    )
    .unwrap()
}

/// The upcoming occurrence tickets of the series `id`: (key, rule date).
async fn upcoming(api: &TestApi, t: &SeedTenant, id: &str) -> Vec<(String, String)> {
    let list = ok(
        admin(
            api,
            t,
            Method::GET,
            &format!("/api/v1/recurring-series/{id}/occurrences?when=upcoming&limit=200"),
        ),
        200,
    )
    .await;
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            (
                o["key"].as_str().unwrap().to_owned(),
                o["occurrenceDate"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

async fn ticket(api: &TestApi, t: &SeedTenant, key: &str) -> (u16, Value) {
    send(admin(api, t, Method::GET, &format!("/api/v1/issues/{key}"))).await
}

/// The minutes of the assignments of the ticket `key`.
async fn assigned(api: &TestApi, t: &SeedTenant, key: &str) -> Vec<u64> {
    let list = ok(
        admin(api, t, Method::GET, &format!("/api/v1/issues/{key}/assignments")),
        200,
    )
    .await;
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["segments"][0]["value"].as_u64().unwrap())
        .collect()
}

/// Moves the ticket `key` to a done status, through its workflow.
async fn complete(api: &TestApi, t: &SeedTenant, key: &str) {
    let path = format!("/api/v1/issues/{key}/transitions");
    for _ in 0..5 {
        let (_, transitions) = send(admin(api, t, Method::GET, &path)).await;
        let list = transitions.as_array().unwrap();
        let Some(next) = list
            .iter()
            .find(|t| t["toStatus"]["category"] == "done")
            .or_else(|| list.iter().find(|t| t["toStatus"]["category"] == "in_progress"))
        else {
            return;
        };
        let done = next["toStatus"]["category"] == "done";
        ok(
            admin(api, t, Method::POST, &path)
                .header("if-match", "*")
                .json(&json!({"transitionId": next["id"]})),
            200,
        )
        .await;
        if done {
            return;
        }
    }
    panic!("{key}: no way to done");
}

async fn comment(api: &TestApi, t: &SeedTenant, key: &str) {
    let doc = json!({"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "Covered"}]}]});
    ok(
        admin(api, t, Method::POST, &format!("/api/v1/issues/{key}/comments")).json(&json!({"content": doc})),
        201,
    )
    .await;
}

fn series_form(
    types: &Value,
    camille: &str,
    summary: &str,
    duration: &str,
    weekday: &str,
    start: &str,
) -> Value {
    json!({
        "summary": summary, "typeId": types["task"], "duration": duration, "frequency": "weekly",
        "weekdays": [weekday], "startsOn": start, "resourceIds": [camille]
    })
}

#[tokio::test]
async fn a_series_changes_for_all_this_or_the_following_occurrences() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let (id, camille, types, tickets) = edited_setup(&api, &db, t).await;
    assert!(tickets.len() >= 10, "{tickets:?}");
    let start = tickets[0].1.clone();
    let path = |query: &str| format!("/api/v1/recurring-series/{id}?{query}");

    // The second one completed, the third commented, the fourth edited on
    // its own: detached, with its history saying so.
    complete(&api, t, &tickets[1].0).await;
    comment(&api, t, &tickets[2].0).await;
    let (status, _) = send(
        admin(
            &api,
            t,
            Method::PATCH,
            &format!("/api/v1/issues/{}", tickets[3].0),
        )
        .header("if-match", "*")
        .json(&json!({"summary": "Handed over to Dominique"})),
    )
    .await;
    assert_eq!(status, 200);
    let (_, fourth) = ticket(&api, t, &tickets[3].0).await;
    assert_eq!(fourth["series"]["detached"], true);
    let activity = ok(
        admin(
            &api,
            t,
            Method::GET,
            &format!("/api/v1/issues/{}/activity", tickets[3].0),
        ),
        200,
    )
    .await;
    let detached = activity["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["action"] == "series_detached")
        .unwrap();
    assert_eq!(detached["new"]["text"], "Weekly on-call duty");
    // Its description is its own: editing it detaches nothing.
    let (status, _) = send(
        admin(&api, t, Method::PATCH, &format!("/api/v1/issues/{}", tickets[4].0))
            .header("if-match", "*")
            .json(&json!({"description": {"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "Phone in drawer"}]}]}})),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(
        ticket(&api, t, &tickets[4].0).await.1["series"]["detached"],
        false
    );

    // If-Match is required and checked.
    let all = series_form(&types, &camille, "On-call duty", "2h", "mo", &start);
    let (status, _) = send(admin(&api, t, Method::PATCH, &path("scope=all")).json(&all)).await;
    assert_eq!(status, 428);
    let (status, _) = send(
        admin(&api, t, Method::PATCH, &path("scope=all"))
            .header("if-match", "\"9\"")
            .json(&all),
    )
    .await;
    assert_eq!(status, 412);
    // The scope's date: required, not in the past, an occurrence's for `this`.
    assert_eq!(
        refused(
            admin(&api, t, Method::PATCH, &path("scope=following"))
                .header("if-match", "*")
                .json(&all)
        )
        .await,
        errors(&[("occurrenceDate", "required")])
    );
    assert_eq!(
        refused(
            admin(
                &api,
                t,
                Method::PATCH,
                &path("scope=following&occurrenceDate=2020-01-06")
            )
            .header("if-match", "*")
            .json(&all)
        )
        .await,
        errors(&[("occurrenceDate", "in_the_past")])
    );
    assert_eq!(
        refused(
            admin(
                &api,
                t,
                Method::PATCH,
                &path(&format!("scope=this&occurrenceDate={}", tickets[1].1))
            )
            .header("if-match", "*")
            .json(&all)
        )
        .await,
        errors(&[("occurrenceDate", "not_changeable")])
    );

    // All: the open attached ones take the new title and duration; the
    // completed and the detached ones keep theirs.
    let changed = ok(
        admin(&api, t, Method::PATCH, &path("scope=all"))
            .header("if-match", "*")
            .json(&all),
        200,
    )
    .await;
    assert_eq!(
        (&changed["id"], &changed["summary"], &changed["durationMinutes"]),
        (&json!(id), &json!("On-call duty"), &json!(120))
    );
    for (index, (key, _)) in tickets.iter().enumerate() {
        let (_, found) = ticket(&api, t, key).await;
        let expected = match index {
            1 => "Weekly on-call duty",
            3 => "Handed over to Dominique",
            _ => "On-call duty",
        };
        assert_eq!(found["summary"], expected, "{key}");
    }
    assert_eq!(assigned(&api, t, &tickets[0].0).await, [120]);
    assert_eq!(
        assigned(&api, t, &tickets[1].0).await,
        [180],
        "completed: unchanged"
    );
    // Its history tells who changed it.
    let activity = ok(
        admin(
            &api,
            t,
            Method::GET,
            &format!("/api/v1/issues/{}/activity", tickets[0].0),
        ),
        200,
    )
    .await;
    assert!(
        activity["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "updated" && e["field"] == "summary"),
        "{activity}"
    );

    // This occurrence: its ticket only, then detached.
    let this = series_form(&types, &camille, "Special on-call", "1h", "mo", &start);
    ok(
        admin(
            &api,
            t,
            Method::PATCH,
            &path(&format!("scope=this&occurrenceDate={}", tickets[0].1)),
        )
        .header("if-match", "*")
        .json(&this),
        200,
    )
    .await;
    let (_, first) = ticket(&api, t, &tickets[0].0).await;
    assert_eq!(
        (&first["summary"], &first["series"]["detached"]),
        (&json!("Special on-call"), &json!(true))
    );
    assert_eq!(assigned(&api, t, &tickets[0].0).await, [60]);
    assert_eq!(ticket(&api, t, &tickets[5].0).await.1["summary"], "On-call duty");

    // This and following from the seventh: on Tuesdays from there. The
    // series ends the day before; a new one, split from it, takes over.
    let at = tickets[6].1.clone();
    let following = series_form(&types, &camille, "On-call duty (Tuesdays)", "2h", "tu", &start);
    let split = ok(
        admin(
            &api,
            t,
            Method::PATCH,
            &path(&format!("scope=following&occurrenceDate={at}")),
        )
        .header("if-match", "*")
        .json(&following),
        200,
    )
    .await;
    assert_ne!(split["id"], json!(id));
    assert_eq!(split["rule"], "FREQ=WEEKLY;BYDAY=TU");
    let at_date = date_of(&at);
    assert_eq!(split["startsOn"], day(at_date + time::Duration::days(1)));
    let old = ok(
        admin(&api, t, Method::GET, &format!("/api/v1/recurring-series/{id}")),
        200,
    )
    .await;
    assert_eq!(old["endsOn"], day(at_date - time::Duration::days(1)));
    // Mondays from the split, untouched, are gone; earlier ones stay.
    for (key, planned) in &tickets {
        let (status, _) = ticket(&api, t, key).await;
        assert_eq!(status, if *planned >= at { 404 } else { 200 }, "{key} {planned}");
    }
    materialize(&db, t).await;
    let new_tickets = upcoming(&api, t, split["id"].as_str().unwrap()).await;
    assert!(!new_tickets.is_empty());
    let (_, tuesday) = ticket(&api, t, &new_tickets[0].0).await;
    assert_eq!(tuesday["summary"], "On-call duty (Tuesdays)");
    assert_eq!(tuesday["series"]["id"], split["id"]);
    let events = outbox(&db, t, "series.updated").await;
    assert_eq!(events.len(), 3);
    assert_eq!(events[2]["scope"], "following");
    assert_eq!(events[2]["newSeriesId"], split["id"]);
}

#[tokio::test]
async fn a_change_that_overloads_a_resource_is_refused() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let (id, camille, types, tickets) = edited_setup(&api, &db, t).await;
    let start = tickets[0].1.clone();
    // Eight hours on a seven-hour day: refused, nothing changed.
    let (status, problem) = send(
        admin(
            &api,
            t,
            Method::PATCH,
            &format!("/api/v1/recurring-series/{id}?scope=all"),
        )
        .header("if-match", "*")
        .json(&series_form(&types, &camille, "Long duty", "8h", "mo", &start)),
    )
    .await;
    assert_eq!(
        (status, &problem["code"]),
        (409, &json!("workload.overload")),
        "{problem}"
    );
    assert_eq!(problem["overload"]["days"][0]["date"], json!(start));
    assert_eq!(
        ticket(&api, t, &tickets[0].0).await.1["summary"],
        "Weekly on-call duty"
    );
    assert_eq!(assigned(&api, t, &tickets[0].0).await, [180]);
}

#[tokio::test]
async fn a_change_is_previewed_without_counting_the_series_twice() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let (id, camille, types, tickets) = edited_setup(&api, &db, t).await;
    let start = tickets[0].1.clone();
    let longer = series_form(&types, &camille, "Long duty", "5h", "mo", &start);
    // As a new series, 5 h on top of the 3 h of each Monday ticket: over
    // a seven-hour day within the window.
    let as_new = ok(admin(&api, t, Method::POST, PREVIEW).json(&longer), 200).await;
    assert!(
        as_new["capacity"]["conflictCount"].as_u64().unwrap() >= 1,
        "{as_new}"
    );
    assert_eq!(as_new["capacity"]["conflicts"][0]["date"], json!(start));
    // As a change of the series, its tickets take the 5 h instead of their
    // 3 h, and its load beyond the window is replaced: no conflict, as the
    // save then finds.
    let as_change = ok(
        admin(&api, t, Method::POST, &format!("{PREVIEW}?seriesId={id}")).json(&longer),
        200,
    )
    .await;
    assert_eq!(as_change["capacity"]["conflictCount"], 0, "{as_change}");
    ok(
        admin(
            &api,
            t,
            Method::PATCH,
            &format!("/api/v1/recurring-series/{id}?scope=all"),
        )
        .header("if-match", "*")
        .json(&longer),
        200,
    )
    .await;
    assert_eq!(assigned(&api, t, &tickets[0].0).await, [300]);
    // Previewed again unchanged: still none.
    let again = ok(
        admin(&api, t, Method::POST, &format!("{PREVIEW}?seriesId={id}")).json(&longer),
        200,
    )
    .await;
    assert_eq!(again["capacity"]["conflictCount"], 0, "{again}");
    // A ticket detached keeps its own load, counted once: the series no
    // longer plans that day.
    let shorter = series_form(&types, &camille, "Long duty", "4h", "mo", &start);
    let (status, _) = send(
        admin(
            &api,
            t,
            Method::PATCH,
            &format!("/api/v1/issues/{}", tickets[0].0),
        )
        .header("if-match", "*")
        .json(&json!({"summary": "Kept apart"})),
    )
    .await;
    assert_eq!(status, 200);
    let detached = ok(
        admin(&api, t, Method::POST, &format!("{PREVIEW}?seriesId={id}")).json(&shorter),
        200,
    )
    .await;
    assert_eq!(detached["capacity"]["conflictCount"], 0, "{detached}");
}

/// The tickets of `t` the hierarchy counts once its job has run, and those
/// that are there.
async fn counted(db: &TestDb, t: &SeedTenant) -> (i64, i64) {
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    infra::aggregates::recompute(&mut tx).await.unwrap();
    let counts = infra::sqlx::query_as(
        "SELECT (SELECT sum(tickets_todo + tickets_in_progress + tickets_done)::bigint FROM project_figure),
                (SELECT count(*) FROM issue)",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    counts
}

#[tokio::test]
async fn a_series_is_deleted_for_this_the_following_or_all_occurrences() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let (id, _, _, tickets) = edited_setup(&api, &db, t).await;
    let path = |query: &str| format!("/api/v1/recurring-series/{id}?{query}");
    let remove = |query: String| admin(&api, t, Method::DELETE, &path(&query)).header("if-match", "*");

    // This one: its ticket goes, its date leaves the series, never made again.
    let (status, _) = send(remove(format!("scope=this&occurrenceDate={}", tickets[0].1))).await;
    assert_eq!(status, 204);
    assert_eq!(ticket(&api, t, &tickets[0].0).await.0, 404);
    let series = ok(
        admin(&api, t, Method::GET, &format!("/api/v1/recurring-series/{id}")),
        200,
    )
    .await;
    assert_eq!(series["exceptions"], json!([tickets[0].1]));
    materialize(&db, t).await;
    assert_eq!(upcoming(&api, t, &id).await.len(), tickets.len() - 1);

    // This and following from the fifth: the commented one is kept,
    // detached; the others go; the series ends the day before.
    comment(&api, t, &tickets[6].0).await;
    complete(&api, t, &tickets[7].0).await;
    let (status, _) = send(remove(format!("scope=following&occurrenceDate={}", tickets[4].1))).await;
    assert_eq!(status, 204);
    for (index, (key, _)) in tickets.iter().enumerate().skip(1) {
        let (status, found) = ticket(&api, t, key).await;
        match index {
            1..=3 => assert_eq!(
                (status, &found["series"]["detached"]),
                (200, &json!(false)),
                "{key}"
            ),
            6 => assert_eq!(
                (status, &found["series"]["detached"]),
                (200, &json!(true)),
                "{key}"
            ),
            7 => assert_eq!(
                (status, &found["series"]["detached"]),
                (200, &json!(false)),
                "{key}: completed"
            ),
            _ => assert_eq!(status, 404, "{key}"),
        }
    }
    let series = ok(
        admin(&api, t, Method::GET, &format!("/api/v1/recurring-series/{id}")),
        200,
    )
    .await;
    let at = date_of(&tickets[4].1);
    assert_eq!(series["endsOn"], day(at - time::Duration::days(1)));

    // All: the series goes; the open untouched tickets too; the others stay.
    // The hierarchy counts the tickets left.
    let (before, there) = counted(&db, t).await;
    assert_eq!(before, there);
    let (status, _) = send(remove("scope=all".to_owned())).await;
    assert_eq!(status, 204);
    let (after, there) = counted(&db, t).await;
    assert_eq!(after, there);
    assert!(after < before, "{after} of {before}");
    assert_eq!(
        send(admin(
            &api,
            t,
            Method::GET,
            &format!("/api/v1/recurring-series/{id}")
        ))
        .await
        .0,
        404
    );
    for (index, (key, _)) in tickets.iter().enumerate().skip(1) {
        let (status, found) = ticket(&api, t, key).await;
        match index {
            6 | 7 => assert_eq!((status, &found["series"]), (200, &Value::Null), "{key}"),
            _ => assert_eq!(status, 404, "{key}"),
        }
    }
    let events = outbox(&db, t, "series.deleted").await;
    assert_eq!(
        events
            .iter()
            .map(|e| e["scope"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["this", "following", "all"]
    );
}

/// Moves the occurrence `key` of `t` to `days` ago, then runs the missed
/// detection as the worker does.
async fn missed(db: &TestDb, t: &SeedTenant, key: &str, days: i64) {
    let day = today(db, t).await - time::Duration::days(days);
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    infra::sqlx::query(
        "UPDATE issue SET start_date = $2, due_date = $2, occurrence_date = $2 WHERE key = $1",
    )
    .bind(key)
    .bind(day)
    .execute(&mut *tx)
    .await
    .unwrap();
    infra::missed::run(&mut tx).await.unwrap();
    tx.commit().await.unwrap();
}

/// The keys `query` finds in `t`.
async fn found(api: &TestApi, t: &SeedTenant, query: &str) -> Vec<String> {
    let page = ok(
        admin(api, t, Method::POST, "/api/v1/search")
            .json(&json!({"query": query, "fields": ["key", "late"]})),
        200,
    )
    .await;
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["key"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn missed_occurrences_are_late_on_tickets_in_lists_and_for_the_query_language() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let (id, _, _, tickets) = edited_setup(&api, &db, t).await;
    let key = tickets[0].0.clone();
    missed(&db, t, &key, 6).await;

    // The ticket says it.
    let (_, late) = ticket(&api, t, &key).await;
    assert_eq!(
        (&late["series"]["late"], &late["series"]["notDone"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(ticket(&api, t, &tickets[1].0).await.1["series"]["late"], false);
    // The query language finds it, its results and the series' past
    // occurrences tell it.
    assert_eq!(found(&api, t, "late = true").await, std::slice::from_ref(&key));
    assert_eq!(
        found(&api, t, "project = RUN AND late = TRUE").await,
        std::slice::from_ref(&key)
    );
    assert!(!found(&api, t, "late = false").await.contains(&key));
    assert!(found(&api, t, "late != true").await.contains(&tickets[1].0));
    let page = ok(
        admin(&api, t, Method::POST, "/api/v1/search").json(&json!({"query": "late = true"})),
        200,
    )
    .await;
    assert_eq!(page["items"][0]["late"], true);
    let past = ok(
        admin(
            &api,
            t,
            Method::GET,
            &format!("/api/v1/recurring-series/{id}/occurrences?when=past"),
        ),
        200,
    )
    .await;
    assert_eq!(
        (&past["items"][0]["key"], &past["items"][0]["late"]),
        (&json!(key), &json!(true))
    );
    // A value it does not take.
    let (status, problem) =
        send(admin(&api, t, Method::POST, "/api/v1/search").json(&json!({"query": "late = maybe"}))).await;
    assert_eq!(status, 400, "{problem}");
    // Another tenant finds none of it.
    assert!(found(&api, &db.tenant_b, "late = true").await.is_empty());

    // Done: no longer late, at once.
    complete(&api, t, &key).await;
    assert_eq!(ticket(&api, t, &key).await.1["series"]["late"], false);
    assert!(found(&api, t, "late = true").await.is_empty());
}

#[tokio::test]
async fn a_series_says_what_happens_to_its_missed_occurrences() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let (run, types) = project(&api, t, "RUN").await;
    let start = day(next_monday(today(&db, t).await));
    let form = |missed: Option<&str>| {
        let mut body = json!({
            "summary": "Weekly backup check", "typeId": types["task"], "duration": "1h", "frequency": "weekly",
            "startsOn": start
        });
        if let Some(missed) = missed {
            body["missed"] = json!(missed);
        }
        body
    };
    let path = format!("/api/v1/nodes/{run}/recurring-series");
    // By default it stays open.
    let kept = ok(admin(&api, t, Method::POST, &path).json(&form(None)), 201).await;
    assert_eq!(kept["missed"], "stay_open");
    let closing = ok(
        admin(&api, t, Method::POST, &path).json(&form(Some("close"))),
        201,
    )
    .await;
    assert_eq!(closing["missed"], "close");
    // Changed for all.
    let id = closing["id"].as_str().unwrap();
    let changed = ok(
        admin(
            &api,
            t,
            Method::PATCH,
            &format!("/api/v1/recurring-series/{id}?scope=all"),
        )
        .header("if-match", "*")
        .json(&form(Some("stay_open"))),
        200,
    )
    .await;
    assert_eq!(changed["missed"], "stay_open");
    let (status, problem) = send(admin(&api, t, Method::POST, &path).json(&form(Some("drop")))).await;
    assert_eq!(status, 400, "{problem}");
}

/// The slots booked for the ticket `key` of `t`: their day, start and end
/// as local times of Paris (`HH:MM`).
async fn slots_of(db: &TestDb, t: &SeedTenant, key: &str) -> Vec<(String, String, String)> {
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    let found: Vec<(String, String, String)> = infra::sqlx::query_as(
        "SELECT to_char(lower(s.period) AT TIME ZONE 'Europe/Paris', 'YYYY-MM-DD'),
                to_char(lower(s.period) AT TIME ZONE 'Europe/Paris', 'HH24:MI'),
                to_char(upper(s.period) AT TIME ZONE 'Europe/Paris', 'HH24:MI')
         FROM time_slot s JOIN issue i ON i.id = s.issue_id WHERE i.key = $1 ORDER BY lower(s.period)",
    )
    .bind(key)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    found
}

/// The instant `time` (`HH:MM`) of Paris on `date`, as the API writes it.
async fn paris(db: &TestDb, date: Date, time: &str) -> String {
    infra::sqlx::query_scalar(
        "SELECT to_char((($1::date + $2::time) AT TIME ZONE 'Europe/Paris') AT TIME ZONE 'UTC',
                        'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')",
    )
    .bind(date)
    .bind(time)
    .fetch_one(&db.owner_pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn fixed_time_slots_are_booked_and_an_overlap_refuses_the_series() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    // No public holiday: every day keeps its occurrence.
    infra::sqlx::query("UPDATE calendar SET holiday_set = 'none' WHERE tenant_id = $1 AND kind = 'tenant'")
        .bind(t.id)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    let (run, types) = project(&api, t, "RUN").await;
    let camille = resource(&api, t, "Camille Martin").await;
    let monday = next_monday(today(&db, t).await);
    let thursday = monday + time::Duration::days(3);
    let path = format!("/api/v1/nodes/{run}/recurring-series");

    // An architecture review every Thursday 14:00–15:00 in Paris: no
    // duration, the slot gives it; its tickets book the slot.
    let review = ok(
        admin(&api, t, Method::POST, &path).json(&json!({
            "summary": "Architecture review", "typeId": types["task"], "frequency": "weekly",
            "weekdays": ["th"], "startsOn": day(monday), "timeZone": "Europe/Paris", "resourceIds": [camille],
            "fixedTime": [{"weekday": "th", "start": "14:00", "end": "15:00"}]
        })),
        201,
    )
    .await;
    assert_eq!(
        review["fixedTime"],
        json!([{"weekday": "th", "start": "14:00", "end": "15:00"}])
    );
    assert_eq!(review["durationMinutes"], 60);
    let done = materialize(&db, t).await;
    assert!(done.slots > 0, "{done:?}");
    assert_eq!((done.slots, done.overlapping), (done.assignments, 0));
    let review_id = review["id"].as_str().unwrap();
    let tickets = upcoming(&api, t, review_id).await;
    let first_review = &tickets[0].0;
    assert_eq!(tickets[0].1, day(thursday));
    assert_eq!(
        slots_of(&db, t, first_review).await,
        [(day(thursday), "14:00".to_owned(), "15:00".to_owned())]
    );
    // The slot counts 1 h in the daily load.
    assert_eq!(assigned(&api, t, first_review).await, [60]);

    // An on-call duty Monday 9:00–12:00 and Thursday 14:00–18:00: each
    // occurrence shows its slot; every Thursday overlaps the review, booked
    // within the window, to come beyond it.
    let mut duty = json!({
        "summary": "On-call duty", "typeId": types["task"], "frequency": "weekly", "weekdays": ["mo", "th"],
        "startsOn": day(monday), "timeZone": "Europe/Paris", "resourceIds": [camille],
        "fixedTime": [
            {"weekday": "mo", "start": "09:00", "end": "12:00"},
            {"weekday": "th", "start": "14:00", "end": "18:00"}
        ]
    });
    let preview = ok(
        admin(&api, t, Method::POST, &format!("{PREVIEW}?limit=4")).json(&duty),
        200,
    )
    .await;
    let shown = preview["occurrences"].as_array().unwrap();
    assert_eq!(
        (
            &shown[0]["date"],
            &shown[0]["start"],
            &shown[0]["end"],
            &shown[0]["overlaps"]
        ),
        (
            &json!(day(monday)),
            &json!("09:00"),
            &json!("12:00"),
            &Value::Null
        )
    );
    let overlap = &shown[1]["overlaps"];
    assert_eq!(
        (&shown[1]["date"], &shown[1]["start"], &shown[1]["end"]),
        (&json!(day(thursday)), &json!("14:00"), &json!("18:00"))
    );
    assert_eq!(overlap["withSummary"], "Architecture review");
    assert_eq!(overlap["withIssueKey"], json!(first_review));
    assert_eq!(overlap["resourceName"], "Camille Martin");
    assert_eq!(overlap["withStartsAt"], paris(&db, thursday, "14:00").await);
    assert_eq!(overlap["withEndsAt"], paris(&db, thursday, "15:00").await);
    // The load of 3 h and 4 h fits: no capacity conflict, only slots.
    assert_eq!(preview["capacity"]["conflictCount"], 0);
    let slots = &preview["slots"];
    let count = slots["conflictCount"].as_u64().unwrap();
    assert!(count >= 52, "{slots}");
    let conflicts = slots["conflicts"].as_array().unwrap();
    assert_eq!(conflicts.len() as u64, count.min(100));
    let last = conflicts.last().unwrap();
    assert_eq!(
        (&last["withIssueKey"], &last["withSeriesId"]),
        (&Value::Null, &json!(review_id))
    );

    // Saving it is refused, the slots listed; never forced.
    let mut forced = duty.clone();
    forced["force"] = json!(true);
    let (status, problem) = send(admin(&api, t, Method::POST, &path).json(&forced)).await;
    assert_eq!(status, 409, "{problem}");
    assert_eq!(problem["code"], "time_slot.conflict");
    assert_eq!(problem["slots"]["conflictCount"], json!(count));
    assert_eq!(problem["slots"]["conflicts"][0]["date"], day(thursday));

    // Thursday 15:00–18:00 no longer overlaps: created, 3 h at most.
    duty["fixedTime"][1]["start"] = json!("15:00");
    let checked = ok(admin(&api, t, Method::POST, PREVIEW).json(&duty), 200).await;
    assert_eq!(checked["slots"]["conflictCount"], 0);
    let created = ok(admin(&api, t, Method::POST, &path).json(&duty), 201).await;
    assert_eq!(created["durationMinutes"], 180);
    let done = materialize(&db, t).await;
    assert_eq!(done.overlapping, 0, "{done:?}");
    let duty_id = created["id"].as_str().unwrap();
    let tickets = upcoming(&api, t, duty_id).await;
    let (on_monday, on_thursday) = (&tickets[0].0, &tickets[1].0);
    assert_eq!(
        slots_of(&db, t, on_monday).await,
        [(day(monday), "09:00".to_owned(), "12:00".to_owned())]
    );
    assert_eq!(
        slots_of(&db, t, on_thursday).await,
        [(day(thursday), "15:00".to_owned(), "18:00".to_owned())]
    );
    assert_eq!(assigned(&api, t, on_monday).await, [180]);
    assert_eq!(assigned(&api, t, on_thursday).await, [180]);

    // Changed for all, Monday 10:00–12:00: its tickets take the new slot
    // and 2 h of load.
    duty["fixedTime"][0]["start"] = json!("10:00");
    let all = format!("/api/v1/recurring-series/{duty_id}?scope=all");
    ok(
        admin(&api, t, Method::PATCH, &all)
            .header("if-match", "*")
            .json(&duty),
        200,
    )
    .await;
    assert_eq!(
        slots_of(&db, t, on_monday).await,
        [(day(monday), "10:00".to_owned(), "12:00".to_owned())]
    );
    assert_eq!(assigned(&api, t, on_monday).await, [120]);
    // Previewed as a change of the series (`seriesId`), its own tickets and
    // slots to come are no overlap; as a new series, they are.
    duty["fixedTime"][0]["start"] = json!("11:00");
    let as_change = ok(
        admin(&api, t, Method::POST, &format!("{PREVIEW}?seriesId={duty_id}")).json(&duty),
        200,
    )
    .await;
    assert_eq!(as_change["slots"]["conflictCount"], 0, "{as_change}");
    let as_new = ok(admin(&api, t, Method::POST, PREVIEW).json(&duty), 200).await;
    let own = &as_new["slots"]["conflicts"][0];
    assert_eq!(
        (&own["withSummary"], &own["withIssueKey"]),
        (&json!("On-call duty"), &json!(on_monday))
    );
    duty["fixedTime"][0]["start"] = json!("10:00");
    // Thursdays 14:00–16:00 overlap the review: refused, nothing changed.
    let mut overlapping = duty.clone();
    overlapping["fixedTime"][1] = json!({"weekday": "th", "start": "14:00", "end": "16:00"});
    let (status, problem) = send(
        admin(&api, t, Method::PATCH, &all)
            .header("if-match", "*")
            .json(&overlapping),
    )
    .await;
    assert_eq!(
        (status, &problem["code"]),
        (409, &json!("time_slot.conflict")),
        "{problem}"
    );
    assert_eq!(
        slots_of(&db, t, on_thursday).await,
        [(day(thursday), "15:00".to_owned(), "18:00".to_owned())]
    );

    // A ticket moved to another day is no longer at the series' time: its
    // slot is released.
    let next_day = day(thursday + time::Duration::days(1));
    ok(
        admin(&api, t, Method::PATCH, &format!("/api/v1/issues/{on_thursday}"))
            .header("if-match", "*")
            .json(&json!({"startDate": next_day, "dueDate": next_day})),
        200,
    )
    .await;
    assert_eq!(slots_of(&db, t, on_thursday).await, []);

    // The series reads back with its fixed time.
    let read = ok(
        admin(
            &api,
            t,
            Method::GET,
            &format!("/api/v1/recurring-series/{duty_id}"),
        ),
        200,
    )
    .await;
    assert_eq!(read["fixedTime"], duty["fixedTime"]);
}

#[tokio::test]
async fn a_slot_of_a_project_the_member_does_not_see_is_only_busy() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    infra::sqlx::query("UPDATE calendar SET holiday_set = 'none' WHERE tenant_id = $1 AND kind = 'tenant'")
        .bind(t.id)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    let (run, types) = project(&api, t, "RUN").await;
    let camille = resource(&api, t, "Camille Martin").await;
    let monday = next_monday(today(&db, t).await);
    let form = json!({
        "summary": "Secret merger", "typeId": types["task"], "frequency": "weekly",
        "weekdays": ["th"], "startsOn": day(monday), "timeZone": "Europe/Paris", "resourceIds": [camille],
        "fixedTime": [{"weekday": "th", "start": "14:00", "end": "15:00"}]
    });
    let path = format!("/api/v1/nodes/{run}/recurring-series");
    let secret = ok(admin(&api, t, Method::POST, &path).json(&form), 201).await;
    assert!(materialize(&db, t).await.slots > 0);

    // A member without any role on RUN previews a slot at the same time.
    let member = db.add_member(t, TenantRole::Member).await.account_id;
    let (cookie, csrf) = session(&api, t, member).await;
    let outsider = Member { cookie, csrf };
    let mut other = form.clone();
    other["summary"] = json!("Anything");
    let preview = ok(
        as_member(&api, t, &outsider, Method::POST, PREVIEW).json(&other),
        200,
    )
    .await;
    let conflicts = preview["slots"]["conflicts"].as_array().unwrap();
    assert!(!conflicts.is_empty(), "{preview}");
    for conflict in conflicts {
        assert_eq!(conflict["busy"], true, "{conflict}");
        assert_eq!(conflict["withSummary"], "", "{conflict}");
        for id in ["withIssueId", "withIssueKey", "withSeriesId"] {
            assert_eq!(conflict[id], Value::Null, "{id}: {conflict}");
        }
        assert!(conflict["withStartsAt"].is_string(), "its times stay: {conflict}");
    }
    assert!(!preview.to_string().contains("Secret merger"), "{preview}");
    assert_eq!(preview["occurrences"][0]["overlaps"]["busy"], true);

    // Naming the unseen series does not take its slots out either.
    let id = secret["id"].as_str().unwrap();
    let named = ok(
        as_member(
            &api,
            t,
            &outsider,
            Method::POST,
            &format!("{PREVIEW}?seriesId={id}"),
        )
        .json(&other),
        200,
    )
    .await;
    assert_eq!(
        named["slots"]["conflictCount"], preview["slots"]["conflictCount"],
        "{named}"
    );
}

#[tokio::test]
async fn a_fixed_time_is_checked_field_by_field() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let (run, types) = project(&api, t, "RUN").await;
    let start = day(next_monday(today(&db, t).await));
    let weekly = |fixed: Value| {
        json!({
            "summary": "On-call duty", "typeId": types["task"], "frequency": "weekly", "weekdays": ["mo", "th"],
            "startsOn": start, "fixedTime": fixed
        })
    };
    let monday = json!({"weekday": "mo", "start": "09:00", "end": "12:00"});
    // A day of the series without its slot; one not of the series; a slot
    // ending before it starts; a time that is none.
    assert_eq!(
        refused(admin(&api, t, Method::POST, PREVIEW).json(&weekly(json!([monday])))).await,
        errors(&[("fixedTime", "required")])
    );
    assert_eq!(
        refused(admin(&api, t, Method::POST, PREVIEW).json(&weekly(json!([
            monday,
            {"weekday": "fr", "start": "09:00", "end": "10:00"}
        ]))))
        .await,
        errors(&[("fixedTime", "not_allowed")])
    );
    assert_eq!(
        refused(admin(&api, t, Method::POST, PREVIEW).json(&weekly(json!([
            monday,
            {"weekday": "th", "start": "18:00", "end": "14:00"}
        ]))))
        .await,
        errors(&[("fixedTime[1].end", "before_start")])
    );
    assert_eq!(
        refused(admin(&api, t, Method::POST, PREVIEW).json(&weekly(json!([
            {"weekday": "mo", "start": "25:00", "end": "12:00"},
            {"weekday": "th", "start": "14:00", "end": "noon"}
        ]))))
        .await,
        errors(&[("fixedTime[0].start", "invalid"), ("fixedTime[1].end", "invalid")])
    );
    // A duration on top of a fixed time.
    let path = format!("/api/v1/nodes/{run}/recurring-series");
    let mut both = weekly(json!([monday, {"weekday": "th", "start": "14:00", "end": "18:00"}]));
    both["duration"] = json!("3h");
    assert_eq!(
        refused(admin(&api, t, Method::POST, &path).json(&both)).await,
        errors(&[("duration", "not_allowed")])
    );
    // Daily: one slot for every occurrence, without a day.
    let daily = |fixed: Value| json!({"summary": "Stand-up", "typeId": types["task"], "frequency": "daily", "startsOn": start, "fixedTime": fixed});
    assert_eq!(
        refused(admin(&api, t, Method::POST, PREVIEW).json(&daily(json!([monday])))).await,
        errors(&[("fixedTime", "not_allowed")])
    );
    let standup = json!([{"start": "09:30", "end": "09:45"}]);
    let preview = ok(
        admin(&api, t, Method::POST, PREVIEW).json(&daily(standup.clone())),
        200,
    )
    .await;
    let first = &preview["occurrences"][0];
    assert_eq!(
        (&first["start"], &first["end"]),
        (&json!("09:30"), &json!("09:45"))
    );
    // Without resources, nothing to check.
    assert_eq!(preview["slots"], Value::Null);
    let created = ok(admin(&api, t, Method::POST, &path).json(&daily(standup)), 201).await;
    assert_eq!(
        (&created["fixedTime"], &created["durationMinutes"]),
        (
            &json!([{"weekday": null, "start": "09:30", "end": "09:45"}]),
            &json!(15)
        )
    );
    // Without a fixed time, none is shown.
    let plain = ok(
        admin(&api, t, Method::POST, PREVIEW).json(&json!({
            "frequency": "weekly", "startsOn": start, "duration": "1h"
        })),
        200,
    )
    .await;
    assert_eq!(
        (&plain["occurrences"][0]["start"], &plain["slots"]),
        (&Value::Null, &Value::Null)
    );
}

/// L15-US07: creating a series again with the same `Idempotency-Key`
/// answers the first creation, without a second series or second load.
#[tokio::test]
async fn a_series_created_again_with_its_key_is_not_duplicated() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let (run, types) = project(&api, t, "RUN").await;
    let camille = resource(&api, t, "Camille Martin").await;
    let path = format!("/api/v1/nodes/{run}/recurring-series");
    let body = json!({
        "summary": "Weekly on-call duty", "typeId": types["task"], "duration": "1h",
        "frequency": "weekly", "weekdays": ["mo"], "startsOn": "2026-11-09", "resourceIds": [camille]
    });
    let first = admin(&api, t, Method::POST, &path)
        .header("idempotency-key", "on-call")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(first.status(), 201);
    let (_, created) = common::json(first).await;
    let again = admin(&api, t, Method::POST, &path)
        .header("idempotency-key", "on-call")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(again.status(), 201);
    assert_eq!(again.headers()["idempotent-replayed"], "true");
    let (_, replayed) = common::json(again).await;
    assert_eq!(replayed["id"], created["id"]);
    let series: i64 = infra::sqlx::query_scalar("SELECT count(*) FROM recurring_series WHERE tenant_id = $1")
        .bind(t.id)
        .fetch_one(&db.owner_pool)
        .await
        .unwrap();
    assert_eq!(series, 1);
}
