//! Integration tests: personal API tokens (L15-US01) and the scopes every
//! operation declares (L15-US02), on a real PostgreSQL and Valkey.

#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use common::{TestApi, json, multi, start};
use infra::accounts::TenantRole;
use infra::uuid::Uuid;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

/// A session of a member: its token and CSRF token.
type Session = (String, String);

async fn open_session(api: &TestApi, tenant: &SeedTenant, account_id: Uuid) -> Session {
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
    (opened.token, opened.session.csrf_token)
}

/// Makes the account of `email` a member of `tenant` too.
async fn join(db: &TestDb, tenant: &SeedTenant, email: &str) {
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    infra::accounts::add_member(
        &mut tx,
        &infra::accounts::NewMember {
            email,
            display_name: "Test Member",
            password_hash: None,
            account_type: infra::accounts::AccountType::Internal,
            tenant_role: TenantRole::Member,
            local_account: false,
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

/// A request with the session `session`.
fn with_session(
    api: &TestApi,
    tenant: &SeedTenant,
    session: &Session,
    method: Method,
    path: &str,
) -> reqwest::RequestBuilder {
    api.anonymous(method, tenant, path)
        .header("cookie", format!("mlbpp_session={}", session.0))
        .header("x-csrf-token", &session.1)
}

/// A request with the API token `value`, and nothing else: no cookie, no
/// CSRF token.
fn with_token(
    api: &TestApi,
    tenant: &SeedTenant,
    value: &str,
    method: Method,
    path: &str,
) -> reqwest::RequestBuilder {
    api.anonymous(method, tenant, path)
        .header("authorization", format!("Bearer {value}"))
}

async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
    json(request.send().await.unwrap()).await
}

/// A date `days` from today (UTC: the seeded tenants and members are in
/// Europe/Paris, whose date only differs at night; tests keep a margin).
fn in_days(days: i64) -> String {
    (time::OffsetDateTime::now_utc().date() + time::Duration::days(days)).to_string()
}

/// Creates a token through the session; its JSON and value.
async fn create(api: &TestApi, tenant: &SeedTenant, session: &Session, scopes: &[&str]) -> (Value, String) {
    let body = json!({"name": "Script", "scopes": scopes, "expiresOn": in_days(30)});
    let (status, created) =
        send(with_session(api, tenant, session, Method::POST, "/api/v1/me/api-tokens").json(&body)).await;
    assert_eq!(status, 201, "{created}");
    let value = created["value"].as_str().unwrap().to_owned();
    (created["token"].clone(), value)
}

/// The tenant admin's session the harness opened.
fn admin(api: &TestApi, tenant: &SeedTenant) -> Session {
    let s = api.session(tenant);
    (s.token.clone(), s.csrf_token.clone())
}

/// A project `key` of `tenant`, created by its admin; the id of its story type.
async fn project(api: &TestApi, tenant: &SeedTenant, key: &str) -> String {
    let session = admin(api, tenant);
    let body = json!({"type": "project", "name": format!("Project {key}"), "key": key});
    let (status, node) =
        send(with_session(api, tenant, &session, Method::POST, "/api/v1/nodes").json(&body)).await;
    assert_eq!(status, 201, "{node}");
    let (_, form) = send(with_session(
        api,
        tenant,
        &session,
        Method::GET,
        &format!("/api/v1/projects/{key}/issue-form"),
    ))
    .await;
    form["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["key"] == "story")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn a_token_is_shown_once_and_calls_the_api_within_its_scopes() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let story = project(&api, t, "PLAT").await;
    let session = admin(&api, t);

    let (token, value) = create(&api, t, &session, &["tickets:write", "time:read"]).await;
    assert!(value.starts_with("mlbpp_pat_"), "{value}");
    assert_eq!(token["tenantId"], t.id.to_string());
    assert_eq!(token["tenantSlug"], t.slug);
    assert_eq!(token["scopes"], json!(["tickets:write", "time:read"]));
    assert_eq!(token["lastUsedAt"], Value::Null);
    assert_eq!(token["expired"], false);

    // Without cookie nor CSRF token: a ticket created, in the API's name.
    let body = json!({"typeId": story, "summary": "Created by a script"});
    let (status, issue) =
        send(with_token(&api, t, &value, Method::POST, "/api/v1/projects/PLAT/issues").json(&body)).await;
    assert_eq!(status, 201, "{issue}");
    // Write implies read.
    let (status, read) = send(with_token(&api, t, &value, Method::GET, "/api/v1/issues/PLAT-1")).await;
    assert_eq!(status, 200, "{read}");
    assert_eq!(read["summary"], "Created by a script");
    let (_, activity) = send(with_token(
        &api,
        t,
        &value,
        Method::GET,
        "/api/v1/issues/PLAT-1/activity",
    ))
    .await;
    assert_eq!(activity["items"][0]["action"], "created");
    assert_eq!(activity["items"][0]["origin"], "api");
    assert_eq!(
        activity["items"][0]["actor"]["id"],
        api.session(t).member.account_id.to_string()
    );
    // Any token reads who it is.
    let (status, me) = send(with_token(&api, t, &value, Method::GET, "/api/v1/me")).await;
    assert_eq!(status, 200, "{me}");
    let (status, credential) = send(with_token(&api, t, &value, Method::GET, "/api/v1/me/token")).await;
    assert_eq!(status, 200, "{credential}");
    assert_eq!(credential["kind"], "personal_token");
    assert_eq!(credential["audience"], Value::Null);
    assert_eq!(credential["scopes"], json!(["tickets:write", "time:read"]));
    assert_eq!(credential["expiresAt"], token["expiresAt"]);

    // The value is never listed again; the last use is.
    let mut listed = Value::Null;
    for _ in 0..50 {
        let (status, list) = send(with_session(
            &api,
            t,
            &session,
            Method::GET,
            "/api/v1/me/api-tokens",
        ))
        .await;
        assert_eq!(status, 200, "{list}");
        listed = list;
        if listed[0]["lastUsedAt"].is_string() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert!(listed[0]["lastUsedAt"].is_string(), "{listed}");
    assert_eq!(listed[0]["name"], "Script");
    assert_eq!(listed[0]["tenantName"], t.name);
    assert_eq!(listed[0]["expiresOn"], in_days(30));
    assert!(listed[0].get("value").is_none());
    assert!(!listed.to_string().contains(&value[10..]));
}

#[tokio::test]
async fn a_missing_scope_is_refused_with_insufficient_scope() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let story = project(&api, t, "PLAT").await;
    let (_, value) = create(&api, t, &admin(&api, t), &["tickets:read"]).await;

    let body = json!({"typeId": story, "summary": "Refused"});
    let (status, problem) =
        send(with_token(&api, t, &value, Method::POST, "/api/v1/projects/PLAT/issues").json(&body)).await;
    assert_eq!(status, 403, "{problem}");
    assert_eq!(problem["code"], "insufficient_scope");
    // Another family, read or written.
    for (method, path) in [
        (Method::GET, "/api/v1/resources"),
        (Method::GET, "/api/v1/me/time-entries"),
        (Method::GET, "/api/v1/dashboards"),
        (Method::GET, "/api/v1/tenant/members"),
        (Method::GET, "/api/v1/hierarchy"),
    ] {
        let (status, problem) = send(with_token(&api, t, &value, method.clone(), path)).await;
        assert_eq!(
            (status, problem["code"].as_str()),
            (403, Some("insufficient_scope")),
            "{method} {path}"
        );
    }
    // Its own family, read.
    let (status, found) =
        send(with_token(&api, t, &value, Method::POST, "/api/v1/search").json(&json!({"query": ""}))).await;
    assert_eq!(status, 200, "{found}");
}

#[tokio::test]
async fn account_security_and_tokens_themselves_are_for_the_web_front_end_only() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let (token, value) = create(
        &api,
        t,
        &admin(&api, t),
        &["admin", "tickets:write", "notifications:write"],
    )
    .await;

    for (method, path, body) in [
        (Method::GET, "/api/v1/me/api-tokens".to_owned(), Value::Null),
        (
            Method::POST,
            "/api/v1/me/api-tokens".to_owned(),
            json!({"name": "Escalated", "scopes": ["admin"], "expiresOn": in_days(1)}),
        ),
        (
            Method::DELETE,
            format!("/api/v1/me/api-tokens/{}", token["id"].as_str().unwrap()),
            Value::Null,
        ),
        (Method::GET, "/api/v1/me/sessions".to_owned(), Value::Null),
        (
            Method::POST,
            "/api/v1/me/password".to_owned(),
            json!({"currentPassword": "x", "newPassword": "a new password, long enough"}),
        ),
        (
            Method::PUT,
            "/api/v1/me/preferences".to_owned(),
            json!({"locale": "en"}),
        ),
        (Method::GET, "/api/v1/account/mfa".to_owned(), Value::Null),
        (Method::POST, "/api/v1/me/erasure".to_owned(), json!({})),
        (Method::GET, "/api/v1/auth/session".to_owned(), Value::Null),
        (Method::GET, "/api/v1/events".to_owned(), Value::Null),
    ] {
        let mut request = with_token(&api, t, &value, method.clone(), &path);
        if !body.is_null() {
            request = request.json(&body);
        }
        let (status, problem) = send(request).await;
        assert_eq!(
            (status, problem["code"].as_str()),
            (403, Some("session_required")),
            "{method} {path}: {problem}"
        );
    }
    // The token still works: nothing was revoked.
    let (status, _) = send(with_token(
        &api,
        t,
        &value,
        Method::GET,
        "/api/v1/me/notifications",
    ))
    .await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn invalid_expired_and_revoked_tokens_are_refused_with_401() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let session = admin(&api, t);
    let (expired, expired_value) = create(&api, t, &session, &["tickets:read"]).await;
    let (revoked, revoked_value) = create(&api, t, &session, &["tickets:read"]).await;
    db.exec_as_owner(&format!(
        "UPDATE api_token SET expires_at = now() - interval '1 second' WHERE id = '{}'",
        expired["id"].as_str().unwrap()
    ))
    .await;
    let path = format!("/api/v1/me/api-tokens/{}", revoked["id"].as_str().unwrap());
    let (status, _) = send(with_session(&api, t, &session, Method::DELETE, &path)).await;
    assert_eq!(status, 204);
    let (status, problem) = send(with_session(&api, t, &session, Method::DELETE, &path)).await;
    assert_eq!(status, 404, "already revoked: {problem}");

    let mut tampered = revoked_value.clone();
    let last = tampered.pop().unwrap();
    tampered.push(if last == 'A' { 'B' } else { 'A' });
    let (lookup_of_live, _) = domain::api_tokens::parse_token(&expired_value).unwrap();
    let wrong_secret = format!("mlbpp_pat_{lookup_of_live}{}", "x".repeat(43));
    for value in [
        expired_value.as_str(),
        revoked_value.as_str(),
        tampered.as_str(),
        wrong_secret.as_str(),
        "mlbpp_pat_short",
        "not a token",
    ] {
        let (status, problem) = send(with_token(&api, t, value, Method::GET, "/api/v1/issues")).await;
        assert_eq!(
            (status, problem["code"].as_str()),
            (401, Some("token.invalid")),
            "{value}"
        );
    }
    // Another scheme is refused too, even with a valid session cookie.
    let res = with_session(&api, t, &session, Method::GET, "/api/v1/issues")
        .header("authorization", "Basic dXNlcjpwYXNz")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 401);

    // The expired one stays listed, marked expired; the revoked one is gone.
    let (_, list) = send(with_session(
        &api,
        t,
        &session,
        Method::GET,
        "/api/v1/me/api-tokens",
    ))
    .await;
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list[0]["id"], expired["id"]);
    assert_eq!(list[0]["expired"], true);
}

#[tokio::test]
async fn a_token_works_in_its_tenant_only() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let (_, value) = create(&api, &db.tenant_a, &admin(&api, &db.tenant_a), &["tickets:read"]).await;

    let (status, _) = send(with_token(
        &api,
        &db.tenant_a,
        &value,
        Method::GET,
        "/api/v1/issues",
    ))
    .await;
    assert_eq!(status, 200);
    let (status, problem) = send(with_token(
        &api,
        &db.tenant_b,
        &value,
        Method::GET,
        "/api/v1/issues",
    ))
    .await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (401, Some("token.invalid")),
        "{problem}"
    );
}

#[tokio::test]
async fn a_token_acts_with_its_owners_permissions_too() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let config_admin = db.add_member(t, TenantRole::ConfigurationAdmin).await;
    let session = open_session(&api, t, config_admin.account_id).await;
    let (_, value) = create(&api, t, &session, &["admin"]).await;

    // A configuration admin reads configurations, not members, whatever the scope.
    let (status, _) = send(with_token(
        &api,
        t,
        &value,
        Method::GET,
        "/api/v1/project-configs",
    ))
    .await;
    assert_eq!(status, 200);
    let (status, problem) = send(with_token(&api, t, &value, Method::GET, "/api/v1/tenant/members")).await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (403, Some("forbidden")),
        "{problem}"
    );

    // Demoted: the token keeps its scope, the member loses the permission.
    db.exec_as_owner(&format!(
        "UPDATE membership SET tenant_role = 'member' WHERE account_id = '{}'",
        config_admin.account_id
    ))
    .await;
    let (status, problem) = send(with_token(
        &api,
        t,
        &value,
        Method::GET,
        "/api/v1/project-configs",
    ))
    .await;
    assert_eq!(status, 403, "{problem}");

    // Suspended: the token no longer works at all.
    db.exec_as_owner(&format!(
        "UPDATE membership SET status = 'suspended' WHERE account_id = '{}'",
        config_admin.account_id
    ))
    .await;
    let (status, problem) = send(with_token(
        &api,
        t,
        &value,
        Method::GET,
        "/api/v1/project-configs",
    ))
    .await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (401, Some("token.invalid")),
        "{problem}"
    );
}

#[tokio::test]
async fn a_member_gets_the_scopes_and_expiry_their_tenant_allows() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let member = db.add_member(t, TenantRole::ResourceManager).await;
    let session = open_session(&api, t, member.account_id).await;

    let (status, options) = send(with_session(
        &api,
        t,
        &session,
        Method::GET,
        "/api/v1/me/api-tokens/options",
    ))
    .await;
    assert_eq!(status, 200, "{options}");
    assert_eq!(options["maxLifetimeDays"], 365);
    let scopes = options["scopes"].as_array().unwrap();
    assert_eq!(scopes.len(), 12);
    assert!(!scopes.contains(&json!("admin")));
    let (_, admin_options) = send(with_session(
        &api,
        t,
        &admin(&api, t),
        Method::GET,
        "/api/v1/me/api-tokens/options",
    ))
    .await;
    assert!(
        admin_options["scopes"]
            .as_array()
            .unwrap()
            .contains(&json!("admin"))
    );

    let post =
        |body: Value| with_session(&api, t, &session, Method::POST, "/api/v1/me/api-tokens").json(&body);
    let (status, problem) = send(post(
        json!({"name": "Admin", "scopes": ["admin"], "expiresOn": in_days(10)}),
    ))
    .await;
    assert_eq!(status, 400, "{problem}");
    assert_eq!(
        problem["errors"],
        json!([{"field": "scopes", "code": "not_entitled"}])
    );
    let (status, problem) = send(post(json!({"name": "", "scopes": [], "expiresOn": in_days(-2)}))).await;
    assert_eq!(status, 400, "{problem}");
    let codes: Vec<&str> = problem["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["code"].as_str().unwrap())
        .collect();
    assert_eq!(codes, vec!["required", "required", "in_past"]);
    let (status, problem) = send(post(
        json!({"name": "x", "scopes": ["tickets:delete"], "expiresOn": in_days(1)}),
    ))
    .await;
    assert_eq!(status, 400, "unknown scope: {problem}");
    let (status, problem) = send(post(json!({"name": "x", "scopes": ["tickets:read"]}))).await;
    assert_eq!(status, 400, "expiry is mandatory: {problem}");

    // The tenant admin shortens the maximum to 30 days.
    let admin_session = admin(&api, t);
    let res = with_session(&api, t, &admin_session, Method::GET, "/api/v1/tenant/auth-policy")
        .send()
        .await
        .unwrap();
    let etag = res.headers()["etag"].to_str().unwrap().to_owned();
    let (_, policy) = json(res).await;
    assert_eq!(policy["apiTokenMaxLifetimeDays"], 365);
    let mut changed = policy.clone();
    changed["apiTokenMaxLifetimeDays"] = json!(30);
    let (status, saved) = send(
        with_session(&api, t, &admin_session, Method::PUT, "/api/v1/tenant/auth-policy")
            .header("if-match", &etag)
            .json(&changed),
    )
    .await;
    assert_eq!(status, 200, "{saved}");
    assert_eq!(saved["apiTokenMaxLifetimeDays"], 30);

    let (status, problem) = send(post(
        json!({"name": "x", "scopes": ["tickets:read"], "expiresOn": in_days(33)}),
    ))
    .await;
    assert_eq!(status, 400, "{problem}");
    assert_eq!(
        problem["errors"],
        json!([{"field": "expiresOn", "code": "too_far"}])
    );
    let (status, created) = send(post(
        json!({"name": "x", "scopes": ["tickets:read"], "expiresOn": in_days(28)}),
    ))
    .await;
    assert_eq!(status, 201, "{created}");
}

#[tokio::test]
async fn the_maximum_lifetime_is_kept_when_absent_and_checked() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let get_policy = || api.request(Method::GET, t, "/api/v1/tenant/auth-policy");
    let put = |etag: &str, body: &Value| {
        api.request(Method::PUT, t, "/api/v1/tenant/auth-policy")
            .header("if-match", etag)
            .json(body)
    };
    let res = get_policy().send().await.unwrap();
    let etag = res.headers()["etag"].to_str().unwrap().to_owned();
    let (_, mut policy) = json(res).await;
    policy["apiTokenMaxLifetimeDays"] = json!(90);
    let res = put(&etag, &policy).send().await.unwrap();
    let etag = res.headers()["etag"].to_str().unwrap().to_owned();
    assert_eq!(res.status(), 200);

    // Absent: unchanged.
    let without = json!({
        "localAccountsRequireMfa": false,
        "internalAccountsRequireSso": false,
        "portalPasswordEnabled": true,
        "portalMagicLinkEnabled": true,
    });
    let res = put(&etag, &without).send().await.unwrap();
    let etag = res.headers()["etag"].to_str().unwrap().to_owned();
    let (status, saved) = json(res).await;
    assert_eq!(status, 200, "{saved}");
    assert_eq!(saved["apiTokenMaxLifetimeDays"], 90);

    for days in [0, 366] {
        let mut body = without.clone();
        body["apiTokenMaxLifetimeDays"] = json!(days);
        let (status, problem) = send(put(&etag, &body)).await;
        assert_eq!(status, 400, "{days}: {problem}");
        assert_eq!(
            problem["errors"],
            json!([{"field": "apiTokenMaxLifetimeDays", "code": "out_of_range"}])
        );
    }
}

#[tokio::test]
async fn a_member_holds_fifty_active_tokens_per_tenant_at_most() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let account = api.session(t).member.account_id;
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    let new = domain::api_tokens::NewToken {
        name: "Bulk".to_owned(),
        scopes: vec![domain::api_tokens::Scope::TicketsRead],
        expires_on: domain::dates::Date::from_ymd(2099, 1, 1).unwrap(),
    };
    for _ in 0..domain::api_tokens::MAX_ACTIVE_TOKENS {
        infra::api_tokens::create(&mut tx, infra::api_tokens::Owner::Account(account), &new)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();

    let body = json!({"name": "One more", "scopes": ["tickets:read"], "expiresOn": in_days(1)});
    let (status, problem) = send(api.request(Method::POST, t, "/api/v1/me/api-tokens").json(&body)).await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (409, Some("api_token.limit")),
        "{problem}"
    );

    // In another tenant, the count starts again.
    let (status, created) = send(
        api.request(Method::POST, &db.tenant_b, "/api/v1/me/api-tokens")
            .json(&body),
    )
    .await;
    assert_eq!(status, 201, "{created}");
}

#[tokio::test]
async fn the_owner_lists_and_revokes_their_tokens_of_every_tenant() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let member = db.add_member(&db.tenant_a, TenantRole::Member).await;
    join(&db, &db.tenant_b, &member.email).await;
    let in_a = open_session(&api, &db.tenant_a, member.account_id).await;
    let in_b = open_session(&api, &db.tenant_b, member.account_id).await;
    let (token_a, value_a) = create(&api, &db.tenant_a, &in_a, &["tickets:read"]).await;
    let (token_b, value_b) = create(&api, &db.tenant_b, &in_b, &["time:write"]).await;
    // Someone else's token, in the same tenant.
    let (theirs, _) = create(&api, &db.tenant_a, &admin(&api, &db.tenant_a), &["tickets:read"]).await;

    let (status, list) = send(with_session(
        &api,
        &db.tenant_a,
        &in_a,
        Method::GET,
        "/api/v1/me/api-tokens",
    ))
    .await;
    assert_eq!(status, 200, "{list}");
    let ids: Vec<&Value> = list.as_array().unwrap().iter().map(|t| &t["id"]).collect();
    assert_eq!(
        ids,
        vec![&token_b["id"], &token_a["id"]],
        "both tenants, newest first"
    );
    assert_eq!(list[0]["tenantSlug"], db.tenant_b.slug);

    let path = |token: &Value| format!("/api/v1/me/api-tokens/{}", token["id"].as_str().unwrap());
    let (status, _) = send(with_session(
        &api,
        &db.tenant_a,
        &in_a,
        Method::DELETE,
        &path(&theirs),
    ))
    .await;
    assert_eq!(status, 404, "someone else's");
    let (status, _) = send(with_session(
        &api,
        &db.tenant_a,
        &in_a,
        Method::DELETE,
        &path(&token_b),
    ))
    .await;
    assert_eq!(status, 204, "its own, of tenant B, from tenant A");
    let (status, _) = send(with_token(
        &api,
        &db.tenant_b,
        &value_b,
        Method::GET,
        "/api/v1/me/time-entries",
    ))
    .await;
    assert_eq!(status, 401);
    let (status, _) = send(with_token(
        &api,
        &db.tenant_a,
        &value_a,
        Method::GET,
        "/api/v1/issues",
    ))
    .await;
    assert_eq!(status, 200);
    // A state change without CSRF token is still refused to the session.
    let res = api
        .anonymous(Method::DELETE, &db.tenant_a, &path(&token_a))
        .header("cookie", format!("mlbpp_session={}", in_a.0))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 403);
}

#[tokio::test]
async fn an_external_member_never_gets_a_token() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let external = db
        .add_member_with(t, TenantRole::Member, infra::accounts::AccountType::External)
        .await;
    let session = open_session(&api, t, external.account_id).await;
    let body = json!({"name": "Portal script", "scopes": ["tickets:read"], "expiresOn": in_days(30)});
    for (method, path, body) in [
        (Method::GET, "/api/v1/me/api-tokens/options", Value::Null),
        (Method::POST, "/api/v1/me/api-tokens", body),
    ] {
        let mut request = with_session(&api, t, &session, method.clone(), path);
        if !body.is_null() {
            request = request.json(&body);
        }
        let (status, problem) = send(request).await;
        assert_eq!(
            (status, problem["code"].as_str()),
            (403, Some("forbidden")),
            "{method} {path}: {problem}"
        );
    }

    // An internal member's token stops working once the member is external.
    let member = db.add_member(t, TenantRole::Member).await;
    let session = open_session(&api, t, member.account_id).await;
    let (_, value) = create(&api, t, &session, &["tickets:read"]).await;
    let (status, _) =
        send(with_token(&api, t, &value, Method::POST, "/api/v1/search").json(&json!({"query": ""}))).await;
    assert_eq!(status, 200);
    db.exec_as_owner(&format!(
        "UPDATE membership SET account_type = 'external' WHERE account_id = '{}'",
        member.account_id
    ))
    .await;
    let (status, problem) =
        send(with_token(&api, t, &value, Method::POST, "/api/v1/search").json(&json!({"query": ""}))).await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (403, Some("forbidden")),
        "{problem}"
    );
}

/// A family of the scope catalog: what reads it and what writes it, the
/// write building a fresh body for each call (`n`).
struct Family {
    read_scope: &'static str,
    write_scope: &'static str,
    read: (Method, &'static str, Value),
    write: fn(usize) -> (Method, String, Value),
}

fn families() -> Vec<Family> {
    vec![
        Family {
            read_scope: "tickets:read",
            write_scope: "tickets:write",
            read: (Method::GET, "/api/v1/issues/PLAT-1", Value::Null),
            write: |n| {
                (
                    Method::POST,
                    "/api/v1/issues/PLAT-1/comments".to_owned(),
                    json!({"content": {"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": format!("Comment {n}")}]}]}}),
                )
            },
        },
        Family {
            read_scope: "projects:read",
            write_scope: "projects:write",
            read: (Method::GET, "/api/v1/hierarchy", Value::Null),
            write: |n| {
                (
                    Method::POST,
                    "/api/v1/nodes".to_owned(),
                    json!({"type": "project", "name": format!("Scoped {n}"), "key": format!("SC{n}")}),
                )
            },
        },
        Family {
            read_scope: "workload:read",
            write_scope: "workload:write",
            read: (Method::GET, "/api/v1/calendars", Value::Null),
            write: |n| {
                (
                    Method::POST,
                    "/api/v1/calendars".to_owned(),
                    json!({"nameTranslations": {"fr": format!("Calendrier {n}")}, "holidaySet": "fr"}),
                )
            },
        },
        Family {
            read_scope: "time:read",
            write_scope: "time:write",
            read: (Method::GET, "/api/v1/issues/PLAT-1/time-entries", Value::Null),
            write: |n| {
                (
                    Method::POST,
                    "/api/v1/issues/PLAT-1/time-entries".to_owned(),
                    json!({"workDate": in_days(-1), "duration": "1h", "comment": format!("Entry {n}")}),
                )
            },
        },
        Family {
            read_scope: "dashboards:read",
            write_scope: "dashboards:write",
            read: (Method::GET, "/api/v1/dashboards", Value::Null),
            write: |n| {
                (
                    Method::POST,
                    "/api/v1/dashboards".to_owned(),
                    json!({"name": format!("Dashboard {n}")}),
                )
            },
        },
        Family {
            read_scope: "notifications:read",
            write_scope: "notifications:write",
            read: (Method::GET, "/api/v1/me/notifications", Value::Null),
            write: |_| {
                (
                    Method::POST,
                    "/api/v1/me/notifications/read".to_owned(),
                    json!({}),
                )
            },
        },
        Family {
            read_scope: "admin",
            write_scope: "admin",
            read: (Method::GET, "/api/v1/tenant/groups", Value::Null),
            write: |n| {
                (
                    Method::POST,
                    "/api/v1/tenant/groups".to_owned(),
                    json!({"name": format!("Group {n}")}),
                )
            },
        },
    ]
}

/// Sends `call` with the token `value`, or with the admin's session.
async fn call(
    api: &TestApi,
    tenant: &SeedTenant,
    credential: Result<&str, &Session>,
    (method, path, body): (Method, &str, &Value),
) -> (u16, Value) {
    let request = match credential {
        Ok(value) => with_token(api, tenant, value, method, path),
        Err(session) => with_session(api, tenant, session, method, path),
    };
    send(if body.is_null() {
        request
    } else {
        request.json(body)
    })
    .await
}

/// L15-US02: one route per family of the catalog, read and written, with
/// tokens of each scope and with a session, which scopes never restrict.
#[tokio::test]
async fn every_family_of_the_catalog_is_enforced_on_its_routes() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let story = project(&api, t, "PLAT").await;
    let session = admin(&api, t);
    let (status, issue) = send(
        with_session(&api, t, &session, Method::POST, "/api/v1/projects/PLAT/issues")
            .json(&json!({"typeId": story, "summary": "Scoped"})),
    )
    .await;
    assert_eq!(status, 201, "{issue}");

    let mut n = 0;
    for family in families() {
        let (method, path, body) = &family.read;
        let read = (method.clone(), *path, body);
        let fam = family.write_scope;
        // Another family's scope: refused, read or written.
        let other = if family.read_scope == "tickets:read" {
            "dashboards:write"
        } else {
            "tickets:write"
        };
        let (_, other) = create(&api, t, &session, &[other]).await;
        let (status, problem) = call(&api, t, Ok(&other), read.clone()).await;
        assert_eq!(
            (status, problem["code"].as_str()),
            (403, Some("insufficient_scope")),
            "{fam}: read"
        );
        n += 1;
        let (method, path, body) = (family.write)(n);
        let (status, problem) = call(&api, t, Ok(&other), (method, &path, &body)).await;
        assert_eq!(
            (status, problem["code"].as_str()),
            (403, Some("insufficient_scope")),
            "{fam}: write"
        );

        // The read scope reads, and writes only when it is the write scope.
        let (_, reader) = create(&api, t, &session, &[family.read_scope]).await;
        let (status, found) = call(&api, t, Ok(&reader), read.clone()).await;
        assert_eq!(status, 200, "{fam}: read with {}: {found}", family.read_scope);
        if family.read_scope != family.write_scope {
            n += 1;
            let (method, path, body) = (family.write)(n);
            let (status, problem) = call(&api, t, Ok(&reader), (method, &path, &body)).await;
            assert_eq!(
                (status, problem["code"].as_str()),
                (403, Some("insufficient_scope")),
                "{fam}: write with {}",
                family.read_scope
            );
        }

        // The write scope reads and writes.
        let (_, writer) = create(&api, t, &session, &[family.write_scope]).await;
        let (status, found) = call(&api, t, Ok(&writer), read.clone()).await;
        assert_eq!(status, 200, "{fam}: read with the write scope: {found}");
        n += 1;
        let (method, path, body) = (family.write)(n);
        let (status, written) = call(&api, t, Ok(&writer), (method, &path, &body)).await;
        assert!(
            (200..300).contains(&status),
            "{fam}: write {path}: {status} {written}"
        );

        // A session, without any scope: permissions alone apply.
        let (status, found) = call(&api, t, Err(&session), read.clone()).await;
        assert_eq!(status, 200, "{fam}: read with a session: {found}");
        n += 1;
        let (method, path, body) = (family.write)(n);
        let (status, written) = call(&api, t, Err(&session), (method, &path, &body)).await;
        assert!(
            (200..300).contains(&status),
            "{fam}: write {path} with a session: {status} {written}"
        );
    }
}
