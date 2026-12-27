//! Integration tests of custom themes on real PostgreSQL and Valkey: the
//! organization's themes and default, an account's own themes across its
//! organizations, what each member chose, readable colors only, limits,
//! versions, tenant isolation.

#![allow(clippy::unwrap_used)]

mod common;

use common::{TestApi, json, multi};
use infra::accounts::TenantRole;
use infra::uuid::Uuid;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

const THEMES: &str = "/api/v1/themes";
const DEFAULT: &str = "/api/v1/theme-default";
const MINE: &str = "/api/v1/me/themes";
const CHOICE: &str = "/api/v1/me/theme-choice";

type Session = (String, String);

/// A session opened for `account` in `tenant`: its cookie and CSRF token.
async fn session_of(api: &TestApi, tenant: &SeedTenant, account: Uuid) -> Session {
    let settings = common::session_settings();
    let opened = infra::sessions::SessionStore::new(
        api.valkey.clone(),
        api.key_prefix.clone(),
        infra::sessions::SessionLifetime {
            idle: settings.idle,
            max_age: settings.max_age,
        },
    )
    .create(account, tenant.id)
    .await
    .unwrap();
    (opened.token, opened.session.csrf_token)
}

/// What `session` gets from `method path` in `tenant`, with `body` if any
/// and `If-Match: *` on writes of a theme.
async fn call(
    api: &TestApi,
    tenant: &SeedTenant,
    session: &Session,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (u16, Value) {
    let mut request = api
        .anonymous(method, tenant, path)
        .header("cookie", format!("mlbpp_session={}", session.0))
        .header("x-csrf-token", &session.1)
        .header("if-match", "*");
    if let Some(body) = body {
        request = request.json(&body);
    }
    json(request.send().await.unwrap()).await
}

async fn member(db: &TestDb, api: &TestApi, tenant: &SeedTenant, role: TenantRole) -> Session {
    let account = db.add_member(tenant, role).await.account_id;
    session_of(api, tenant, account).await
}

fn simple(name: &str) -> Value {
    json!({"name": name, "mode": "simple", "corners": "sharp", "primaryColor": "#2E7D32", "accentColor": "#FF8F00"})
}

fn palette(dark: bool) -> Value {
    if dark {
        json!({
            "background": "#111318", "panel": "#1d2024", "navigation": "#191c20",
            "text": "#e2e2e9", "mutedText": "#c4c6d0", "outline": "#8e9099",
            "primary": "#aac7ff", "onPrimary": "#0a305f",
            "highlight": "#284777", "onHighlight": "#d6e3ff",
            "selection": "#3e4759", "onSelection": "#dae2f9",
            "accent": "#573e5c", "onAccent": "#fad8fd"
        })
    } else {
        json!({
            "background": "#f9f9ff", "panel": "#ededf4", "navigation": "#f3f3fa",
            "text": "#191c20", "mutedText": "#44474e", "outline": "#74777f",
            "primary": "#415f91", "onPrimary": "#ffffff",
            "highlight": "#d6e3ff", "onHighlight": "#284777",
            "selection": "#dae2f9", "onSelection": "#3e4759",
            "accent": "#fad8fd", "onAccent": "#573e5c"
        })
    }
}

fn advanced(name: &str) -> Value {
    json!({
        "name": name, "mode": "advanced", "corners": "round", "primaryColor": "#415f91",
        "colors": {"light": palette(false), "dark": palette(true)}
    })
}

/// The id of a theme created at `path`.
async fn created(api: &TestApi, tenant: &SeedTenant, session: &Session, path: &str, body: Value) -> String {
    let (status, theme) = call(api, tenant, session, Method::POST, path, Some(body)).await;
    assert_eq!(status, 201, "{theme}");
    theme["id"].as_str().unwrap().to_owned()
}

/// The choice of `session`: its kind and theme.
async fn choice(api: &TestApi, tenant: &SeedTenant, session: &Session) -> Value {
    call(api, tenant, session, Method::GET, MINE, None).await.1["choice"].clone()
}

#[tokio::test]
async fn admins_make_the_themes_every_member_reads() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let admin = member(&db, &api, a, TenantRole::TenantAdmin).await;
    let reader = member(&db, &api, a, TenantRole::Member).await;

    let id = created(&api, a, &admin, THEMES, simple(" Forest ")).await;
    created(&api, a, &admin, THEMES, advanced("autumn")).await;

    let (status, list) = call(&api, a, &reader, Method::GET, THEMES, None).await;
    assert_eq!(status, 200);
    assert_eq!(list["canManage"], false);
    assert_eq!(list["default"], json!({"kind": "standard"}));
    assert_eq!(list["items"][0]["name"], "autumn", "by name");
    assert_eq!(list["items"][0]["colors"]["dark"], palette(true));
    let forest = &list["items"][1];
    assert_eq!(forest["name"], "Forest");
    assert_eq!(forest["primaryColor"], "#2e7d32");
    assert_eq!(forest["accentColor"], "#ff8f00");
    assert_eq!(forest["corners"], "sharp");
    assert!(forest.get("colors").is_none());
    assert_eq!(
        call(&api, a, &admin, Method::GET, THEMES, None).await.1["canManage"],
        true
    );

    // Members read only, configuration admins included.
    let configuration = member(&db, &api, a, TenantRole::ConfigurationAdmin).await;
    let one = format!("{THEMES}/{id}");
    for session in [&reader, &configuration] {
        for (method, path, body) in [
            (Method::POST, THEMES, Some(simple("Mine"))),
            (Method::PUT, one.as_str(), Some(simple("Mine"))),
            (Method::DELETE, one.as_str(), None),
            (Method::PUT, DEFAULT, Some(json!({"kind": "sharp"}))),
        ] {
            let (status, problem) = call(&api, a, session, method, path, body).await;
            assert_eq!((status, &problem["code"]), (403, &json!("forbidden")), "{path}");
        }
    }

    // Another organization sees none of it.
    let other = member(&db, &api, &db.tenant_b, TenantRole::TenantAdmin).await;
    let (_, list) = call(&api, &db.tenant_b, &other, Method::GET, THEMES, None).await;
    assert_eq!(list["items"], json!([]));
    for (method, body) in [(Method::PUT, Some(simple("Taken over"))), (Method::DELETE, None)] {
        assert_eq!(call(&api, &db.tenant_b, &other, method, &one, body).await.0, 404);
    }
    let foreign = json!({"kind": "organization", "themeId": id});
    for path in [DEFAULT, CHOICE] {
        let (status, problem) = call(
            &api,
            &db.tenant_b,
            &other,
            Method::PUT,
            path,
            Some(foreign.clone()),
        )
        .await;
        assert_eq!(status, 400);
        assert_eq!(problem["errors"][0]["code"], "not_found", "{path}");
    }
}

#[tokio::test]
async fn names_are_unique_and_versions_checked() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let admin = member(&db, &api, a, TenantRole::TenantAdmin).await;
    for path in [THEMES, MINE] {
        let id = created(&api, a, &admin, path, simple("Forest")).await;
        let other = created(&api, a, &admin, path, simple("Ocean")).await;
        for (method, target) in [
            (Method::POST, path.to_owned()),
            (Method::PUT, format!("{path}/{other}")),
        ] {
            let (status, problem) = call(&api, a, &admin, method, &target, Some(simple("FOREST"))).await;
            assert_eq!((status, &problem["code"]), (409, &json!("theme.name_taken")));
            assert_eq!(problem["errors"][0]["field"], "name");
        }

        let write = |method: Method, etag: Option<&str>| {
            let mut request = api
                .anonymous(method, a, &format!("{path}/{id}"))
                .header("cookie", format!("mlbpp_session={}", admin.0))
                .header("x-csrf-token", &admin.1);
            if let Some(etag) = etag {
                request = request.header("if-match", etag);
            }
            request
        };
        let missing = write(Method::PUT, None)
            .json(&simple("Moss"))
            .send()
            .await
            .unwrap();
        assert_eq!(missing.status(), 428);
        let changed = write(Method::PUT, Some("\"1\""))
            .json(&advanced("Moss"))
            .send()
            .await
            .unwrap();
        assert_eq!(changed.status(), 200);
        assert_eq!(changed.headers()["etag"], "\"2\"");
        let changed: Value = changed.json().await.unwrap();
        assert_eq!(
            (&changed["name"], &changed["mode"]),
            (&json!("Moss"), &json!("advanced"))
        );
        for method in [Method::PUT, Method::DELETE] {
            let stale = write(method, Some("\"1\""))
                .json(&simple("Late"))
                .send()
                .await
                .unwrap();
            assert_eq!(stale.status(), 412);
        }
        assert_eq!(
            write(Method::DELETE, Some("\"2\""))
                .send()
                .await
                .unwrap()
                .status(),
            204
        );
        assert_eq!(
            write(Method::DELETE, Some("*")).send().await.unwrap().status(),
            404
        );
    }
}

#[tokio::test]
async fn unreadable_colors_are_refused() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let admin = member(&db, &api, a, TenantRole::TenantAdmin).await;
    let mut faint = advanced("Faint");
    faint["colors"]["light"]["text"] = json!("#cccccc");
    faint["colors"]["dark"]["background"] = json!("#ffffff");
    let mut both = simple("Both");
    both["colors"] = advanced("x")["colors"].clone();
    let mut unknown = advanced("Unknown");
    unknown["colors"]["light"]["shadow"] = json!("#000000");
    for path in [THEMES, MINE] {
        let (status, problem) = call(&api, a, &admin, Method::POST, path, Some(faint.clone())).await;
        assert_eq!((status, &problem["code"]), (400, &json!("validation_failed")));
        let errors = problem["errors"].as_array().unwrap();
        for (field, code) in [
            ("colors.light.text", "low_contrast"),
            ("colors.dark.background", "too_light"),
        ] {
            assert!(
                errors.iter().any(|e| e["field"] == field && e["code"] == code),
                "{field}: {problem}"
            );
        }
        let (status, problem) = call(&api, a, &admin, Method::POST, path, Some(both.clone())).await;
        assert_eq!(
            (status, &problem["errors"][0]["code"]),
            (400, &json!("not_allowed"))
        );
        assert_eq!(
            call(&api, a, &admin, Method::POST, path, Some(unknown.clone()))
                .await
                .0,
            400
        );
    }
}

#[tokio::test]
async fn the_default_falls_back_when_its_theme_goes() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let admin = member(&db, &api, a, TenantRole::TenantAdmin).await;
    let chooser = member(&db, &api, a, TenantRole::Member).await;
    let id = created(&api, a, &admin, THEMES, simple("Forest")).await;
    let named = json!({"kind": "organization", "themeId": id});

    for (body, code) in [
        (json!({"kind": "organization"}), "required"),
        (json!({"kind": "sharp", "themeId": id}), "not_allowed"),
        (
            json!({"kind": "organization", "themeId": Uuid::nil()}),
            "not_found",
        ),
    ] {
        let (status, problem) = call(&api, a, &admin, Method::PUT, DEFAULT, Some(body)).await;
        assert_eq!((status, &problem["errors"][0]["code"]), (400, &json!(code)));
    }
    for body in [json!({"kind": "sharp"}), named.clone()] {
        let (status, saved) = call(&api, a, &admin, Method::PUT, DEFAULT, Some(body.clone())).await;
        assert_eq!((status, &saved), (200, &body));
        let (_, list) = call(&api, a, &chooser, Method::GET, THEMES, None).await;
        assert_eq!(list["default"], body);
    }
    assert_eq!(
        call(&api, a, &chooser, Method::PUT, CHOICE, Some(named.clone()))
            .await
            .0,
        200
    );
    assert_eq!(choice(&api, a, &chooser).await, named);

    let (status, _) = call(&api, a, &admin, Method::DELETE, &format!("{THEMES}/{id}"), None).await;
    assert_eq!(status, 204);
    let (_, list) = call(&api, a, &chooser, Method::GET, THEMES, None).await;
    assert_eq!(list["default"], json!({"kind": "standard"}));
    assert_eq!(choice(&api, a, &chooser).await, json!({"kind": "default"}));
}

#[tokio::test]
async fn personal_themes_follow_the_account_and_stay_its_own() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let person = db.add_member(a, TenantRole::Member).await;
    {
        let mut tx = infra::db::begin_tenant_tx(&db.app_pool, b.id).await.unwrap();
        infra::accounts::add_member(
            &mut tx,
            &infra::accounts::NewMember {
                email: &person.email,
                display_name: "Two organizations",
                local_account: false,
                account_type: infra::accounts::AccountType::Internal,
                tenant_role: TenantRole::Member,
                password_hash: None,
            },
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }
    let in_a = session_of(&api, a, person.account_id).await;
    let in_b = session_of(&api, b, person.account_id).await;
    let neighbor = member(&db, &api, a, TenantRole::TenantAdmin).await;

    let id = created(&api, a, &in_a, MINE, simple("Mine")).await;
    let mine = json!({"kind": "personal", "themeId": id});
    let (_, list) = call(&api, b, &in_b, Method::GET, MINE, None).await;
    assert_eq!(list["items"][0]["id"], id.as_str(), "in every organization");
    assert_eq!(list["limit"], 10);

    // Chosen in one organization, not in the other.
    assert_eq!(
        call(&api, a, &in_a, Method::PUT, CHOICE, Some(mine.clone()))
            .await
            .0,
        200
    );
    assert_eq!(choice(&api, a, &in_a).await, mine);
    assert_eq!(choice(&api, b, &in_b).await, json!({"kind": "default"}));

    // An admin of the same organization neither sees nor uses it.
    let (_, list) = call(&api, a, &neighbor, Method::GET, MINE, None).await;
    assert_eq!(list["items"], json!([]));
    let one = format!("{MINE}/{id}");
    for (method, body) in [(Method::PUT, Some(simple("Yours"))), (Method::DELETE, None)] {
        assert_eq!(call(&api, a, &neighbor, method, &one, body).await.0, 404);
    }
    let (status, problem) = call(&api, a, &neighbor, Method::PUT, CHOICE, Some(mine.clone())).await;
    assert_eq!(
        (status, &problem["errors"][0]["code"]),
        (400, &json!("not_found"))
    );
    // Nor is it a theme of the organization.
    let as_organization = json!({"kind": "organization", "themeId": id});
    assert_eq!(
        call(&api, a, &in_a, Method::PUT, CHOICE, Some(as_organization))
            .await
            .0,
        400
    );

    // Back to the default, then deleted from the other organization.
    assert_eq!(
        call(
            &api,
            a,
            &in_a,
            Method::PUT,
            CHOICE,
            Some(json!({"kind": "default"}))
        )
        .await
        .0,
        200
    );
    assert_eq!(choice(&api, a, &in_a).await, json!({"kind": "default"}));
    call(&api, a, &in_a, Method::PUT, CHOICE, Some(mine)).await;
    assert_eq!(call(&api, b, &in_b, Method::DELETE, &one, None).await.0, 204);
    assert_eq!(choice(&api, a, &in_a).await, json!({"kind": "default"}));
}

#[tokio::test]
async fn an_account_keeps_ten_themes_and_a_replay_creates_nothing() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let person = member(&db, &api, a, TenantRole::Member).await;
    let keyed = || {
        api.anonymous(Method::POST, a, MINE)
            .header("cookie", format!("mlbpp_session={}", person.0))
            .header("x-csrf-token", &person.1)
            .header("idempotency-key", "theme-0")
            .json(&simple("Theme 0"))
            .send()
    };
    let first = keyed().await.unwrap();
    assert_eq!(
        (first.status().as_u16(), &first.headers()["etag"]),
        (201, &"\"1\"".parse().unwrap())
    );
    let first: Value = first.json().await.unwrap();
    let again: Value = keyed().await.unwrap().json().await.unwrap();
    assert_eq!(first["id"], again["id"]);

    for n in 1..10 {
        created(&api, a, &person, MINE, simple(&format!("Theme {n}"))).await;
    }
    let (status, problem) = call(&api, a, &person, Method::POST, MINE, Some(simple("One more"))).await;
    assert_eq!((status, &problem["code"]), (409, &json!("theme.limit_reached")));
    let (_, list) = call(&api, a, &person, Method::GET, MINE, None).await;
    assert_eq!(list["items"].as_array().unwrap().len(), 10);
}
