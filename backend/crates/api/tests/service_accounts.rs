//! Integration tests: service accounts (L15-US04), their node roles and
//! their tokens, on a real PostgreSQL and Valkey.

#![allow(clippy::unwrap_used)]

mod common;

use common::{TestApi, json, multi, start};
use infra::accounts::TenantRole;
use infra::uuid::Uuid;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

/// A session: its token and CSRF token.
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

/// The tenant admin's session the harness opened.
fn admin(api: &TestApi, tenant: &SeedTenant) -> Session {
    let s = api.session(tenant);
    (s.token.clone(), s.csrf_token.clone())
}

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

/// A request with the API token `value` only.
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

fn in_days(days: i64) -> String {
    (time::OffsetDateTime::now_utc().date() + time::Duration::days(days)).to_string()
}

/// Creates a service account as the tenant admin; its JSON.
async fn service_account(api: &TestApi, tenant: &SeedTenant, body: Value) -> Value {
    let (status, created) = send(
        with_session(
            api,
            tenant,
            &admin(api, tenant),
            Method::POST,
            "/api/v1/tenant/service-accounts",
        )
        .json(&body),
    )
    .await;
    assert_eq!(status, 201, "{created}");
    created
}

/// Creates a token of the service account `id` as the tenant admin; its
/// value.
async fn token_of(api: &TestApi, tenant: &SeedTenant, id: &str, scopes: &[&str]) -> String {
    let body = json!({"name": "Automation", "scopes": scopes, "expiresOn": in_days(30)});
    let path = format!("/api/v1/tenant/service-accounts/{id}/tokens");
    let (status, created) =
        send(with_session(api, tenant, &admin(api, tenant), Method::POST, &path).json(&body)).await;
    assert_eq!(status, 201, "{created}");
    created["value"].as_str().unwrap().to_owned()
}

/// Sets the service account `account` (its JSON), as the tenant admin.
async fn put(api: &TestApi, tenant: &SeedTenant, account: &Value, changes: Value) -> (u16, Value) {
    let mut body = json!({
        "name": account["name"],
        "description": account["description"],
        "tenantRole": account["tenantRole"],
        "disabled": account["disabled"],
    });
    for (field, value) in changes.as_object().unwrap() {
        body[field] = value.clone();
    }
    let path = format!(
        "/api/v1/tenant/service-accounts/{}",
        account["id"].as_str().unwrap()
    );
    send(
        with_session(api, tenant, &admin(api, tenant), Method::PUT, &path)
            .header("if-match", format!("\"{}\"", account["version"]))
            .json(&body),
    )
    .await
}

/// The default role labelled `label` (English) of `tenant`.
async fn role(db: &TestDb, tenant: &SeedTenant, label: &str) -> Uuid {
    infra::sqlx::query_scalar("SELECT id FROM role WHERE tenant_id = $1 AND label ->> 'en' = $2")
        .bind(tenant.id)
        .bind(label)
        .fetch_one(&db.owner_pool)
        .await
        .unwrap()
}

/// A project `key` of `tenant`, created by its admin; its id and the id of
/// its story type.
async fn project(api: &TestApi, tenant: &SeedTenant, key: &str) -> (String, String) {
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
    let story = form["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["key"] == "story")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    (node["id"].as_str().unwrap().to_owned(), story)
}

#[tokio::test]
async fn a_service_account_acts_within_its_node_roles_and_its_token_scopes() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let session = admin(&api, t);
    let (plat, story) = project(&api, t, "PLAT").await;

    let account = service_account(
        &api,
        t,
        json!({"name": "  ERP sync ", "description": "Nightly import"}),
    )
    .await;
    let id = account["id"].as_str().unwrap().to_owned();
    assert_eq!(account["name"], "ERP sync");
    assert_eq!(account["tenantRole"], "member");
    assert_eq!(account["disabled"], false);
    assert_eq!(account["activeTokens"], 0);
    assert_eq!(account["createdByName"], "Test Member");

    // Listed with the tenant's service accounts.
    let (status, listed) = send(with_session(
        &api,
        t,
        &session,
        Method::GET,
        "/api/v1/tenant/service-accounts",
    ))
    .await;
    assert_eq!(status, 200, "{listed}");
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["id"], id.as_str());

    let value = token_of(&api, t, &id, &["tickets:write"]).await;
    assert!(value.starts_with("mlbpp_pat_"), "{value}");
    let issue = json!({"typeId": story, "summary": "Imported order 42"});

    // Without a node role, it does not see the project.
    let (status, refused) =
        send(with_token(&api, t, &value, Method::POST, "/api/v1/projects/PLAT/issues").json(&issue)).await;
    assert!(matches!(status, 403 | 404), "{status} {refused}");

    // Granted like a member, offered among the candidates.
    let (status, candidates) = send(with_session(
        &api,
        t,
        &session,
        Method::GET,
        &format!("/api/v1/nodes/{plat}/grant-candidates?search=erp"),
    ))
    .await;
    assert_eq!(status, 200, "{candidates}");
    assert!(
        candidates
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["kind"] == "service_account" && c["id"] == id.as_str()),
        "{candidates}"
    );
    let contributor = role(&db, t, "Contributor").await;
    let (status, granted) = send(
        with_session(
            &api,
            t,
            &session,
            Method::POST,
            &format!("/api/v1/nodes/{plat}/grants"),
        )
        .json(&json!({"roleId": contributor, "serviceAccountId": id})),
    )
    .await;
    assert_eq!(status, 201, "{granted}");
    assert_eq!(
        granted["holder"],
        json!({"kind": "service_account", "id": id, "name": "ERP sync"})
    );

    // Now it creates tickets, under its own name, from the API.
    let (status, created) =
        send(with_token(&api, t, &value, Method::POST, "/api/v1/projects/PLAT/issues").json(&issue)).await;
    assert_eq!(status, 201, "{created}");
    assert_eq!(created["reporter"]["id"], id.as_str());
    assert_eq!(created["reporter"]["name"], "ERP sync");
    let (status, activity) = send(with_token(
        &api,
        t,
        &value,
        Method::GET,
        "/api/v1/issues/PLAT-1/activity",
    ))
    .await;
    assert_eq!(status, 200, "{activity}");
    assert_eq!(activity["items"][0]["action"], "created");
    assert_eq!(activity["items"][0]["origin"], "api");
    assert_eq!(activity["items"][0]["actor"]["id"], id.as_str());
    assert_eq!(activity["items"][0]["actor"]["name"], "ERP sync");
    let (status, comment) = send(
        with_token(&api, t, &value, Method::POST, "/api/v1/issues/PLAT-1/comments")
            .json(&json!({"content": {"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "Synced"}]}]}})),
    )
    .await;
    assert_eq!(status, 201, "{comment}");
    assert_eq!(comment["author"]["name"], "ERP sync");

    // Never a watcher: it is not notified.
    let (status, watchers) = send(with_session(
        &api,
        t,
        &session,
        Method::GET,
        "/api/v1/issues/PLAT-1/watchers",
    ))
    .await;
    assert_eq!(status, 200, "{watchers}");
    assert!(!watchers.to_string().contains(&id), "{watchers}");

    // Within its token's scopes only.
    let (status, problem) = send(with_token(&api, t, &value, Method::GET, "/api/v1/nodes")).await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (403, Some("insufficient_scope")),
        "{problem}"
    );

    // A role beyond its tenant role is refused on the token.
    let path = format!("/api/v1/tenant/service-accounts/{id}/tokens");
    let (status, problem) = send(
        with_session(&api, t, &session, Method::POST, &path)
            .json(&json!({"name": "Admin", "scopes": ["admin"], "expiresOn": in_days(30)})),
    )
    .await;
    assert_eq!(status, 400, "{problem}");
    assert_eq!(problem["errors"][0]["field"], "scopes");
    assert_eq!(problem["errors"][0]["code"], "not_entitled");
}

#[tokio::test]
async fn a_disabled_service_account_is_refused_and_it_never_signs_in() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let session = admin(&api, t);
    let account = service_account(&api, t, json!({"name": "Backup"})).await;
    let id = account["id"].as_str().unwrap().to_owned();
    let value = token_of(&api, t, &id, &["tickets:read"]).await;

    // Any token reads who it acts as.
    let (status, me) = send(with_token(&api, t, &value, Method::GET, "/api/v1/me")).await;
    assert_eq!(status, 200, "{me}");
    assert_eq!(me["displayName"], "Backup");
    let (status, credential) = send(with_token(&api, t, &value, Method::GET, "/api/v1/me/token")).await;
    assert_eq!(status, 200, "{credential}");
    assert_eq!(credential["kind"], "service_account_token");
    assert_eq!(credential["audience"], serde_json::Value::Null);
    assert_eq!(credential["scopes"], json!(["tickets:read"]));
    assert_eq!(credential["principalId"], id.as_str());
    assert_eq!(credential["principalName"], "Backup");
    assert!(credential["expiresAt"].is_string(), "{credential}");
    // Session-only operations stay out of reach.
    let (status, problem) = send(with_token(&api, t, &value, Method::GET, "/api/v1/me/api-tokens")).await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (403, Some("session_required"))
    );

    // Disabled: its tokens are refused, and none is created.
    let (status, disabled) = put(&api, t, &account, json!({"disabled": true})).await;
    assert_eq!(status, 200, "{disabled}");
    assert_eq!(disabled["disabled"], true);
    assert!(disabled["disabledAt"].is_string());
    let (status, problem) = send(with_token(&api, t, &value, Method::GET, "/api/v1/me")).await;
    assert_eq!((status, problem["code"].as_str()), (401, Some("token.invalid")));
    let path = format!("/api/v1/tenant/service-accounts/{id}/tokens");
    let (status, problem) = send(
        with_session(&api, t, &session, Method::POST, &path)
            .json(&json!({"name": "Again", "scopes": ["tickets:read"], "expiresOn": in_days(30)})),
    )
    .await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (409, Some("service_account.disabled"))
    );

    // Enabled again: the token works again, until revoked.
    let (status, enabled) = put(&api, t, &disabled, json!({"disabled": false})).await;
    assert_eq!(status, 200, "{enabled}");
    assert_eq!(enabled["disabledAt"], Value::Null);
    let (status, _) = send(with_token(&api, t, &value, Method::GET, "/api/v1/me")).await;
    assert_eq!(status, 200);
    let (status, tokens) = send(with_session(&api, t, &session, Method::GET, &path)).await;
    assert_eq!(status, 200, "{tokens}");
    assert_eq!(tokens.as_array().unwrap().len(), 1);
    assert!(tokens[0].get("value").is_none());
    let token_id = tokens[0]["id"].as_str().unwrap();
    let response = with_session(&api, t, &session, Method::DELETE, &format!("{path}/{token_id}"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status().as_u16(), 204);
    let (status, _) = send(with_token(&api, t, &value, Method::GET, "/api/v1/me")).await;
    assert_eq!(status, 401);

    // A stale version is refused.
    let (status, _) = put(&api, t, &account, json!({"name": "Stale"})).await;
    assert_eq!(status, 412);

    // No account, hence no password, no email, no web sign-in.
    let accounts: i64 = infra::sqlx::query_scalar("SELECT count(*) FROM account WHERE id = $1::uuid")
        .bind(&id)
        .fetch_one(&db.owner_pool)
        .await
        .unwrap();
    assert_eq!(accounts, 0);
    let kind: String = infra::sqlx::query_scalar("SELECT kind FROM principal WHERE id = $1::uuid")
        .bind(&id)
        .fetch_one(&db.owner_pool)
        .await
        .unwrap();
    assert_eq!(kind, "service_account");
}

#[tokio::test]
async fn what_only_a_person_has_is_refused_to_a_service_account() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let (_, story) = project(&api, t, "PLAT").await;
    let (status, _) = send(
        with_session(
            &api,
            t,
            &admin(&api, t),
            Method::POST,
            "/api/v1/projects/PLAT/issues",
        )
        .json(&json!({"typeId": story, "summary": "Order"})),
    )
    .await;
    assert_eq!(status, 201);
    // A tenant admin sees every node.
    let account = service_account(&api, t, json!({"name": "Robot", "tenantRole": "tenant_admin"})).await;
    let id = account["id"].as_str().unwrap();
    let value = token_of(
        &api,
        t,
        id,
        &[
            "tickets:write",
            "time:write",
            "dashboards:write",
            "notifications:write",
        ],
    )
    .await;

    let refused = [
        (Method::PUT, "/api/v1/issues/PLAT-1/watch", Value::Null),
        (Method::DELETE, "/api/v1/issues/PLAT-1/watch", Value::Null),
        (
            Method::PUT,
            "/api/v1/me/notification-preferences",
            json!({"events": [], "dailyDigest": false}),
        ),
        (
            Method::POST,
            "/api/v1/saved-filters",
            json!({"name": "Mine", "icon": "person", "query": "project = PLAT"}),
        ),
        (
            Method::POST,
            "/api/v1/exports",
            json!({"query": "project = PLAT", "columns": ["key"], "name": "orders"}),
        ),
        (
            Method::POST,
            "/api/v1/issues/PLAT-1/time-entries",
            json!({"workDate": in_days(-1), "duration": "1h"}),
        ),
        (Method::POST, "/api/v1/dashboards", json!({"name": "Robot board"})),
        (
            Method::PUT,
            "/api/v1/dashboards/last-viewed",
            json!({"dashboardId": Uuid::nil()}),
        ),
        (
            Method::PUT,
            "/api/v1/dashboards/home",
            json!({"dashboardId": null}),
        ),
    ];
    for (method, path, body) in refused {
        let mut request = with_token(&api, t, &value, method.clone(), path);
        if !body.is_null() {
            request = request.json(&body);
        }
        let (status, problem) = send(request).await;
        assert_eq!(
            (status, problem["code"].as_str()),
            (403, Some("service_account.not_allowed")),
            "{method} {path}: {problem}"
        );
    }
    // Reading its own (empty) notifications is harmless.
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
async fn only_tenant_admins_manage_service_accounts_of_their_own_tenant() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let account = service_account(&api, t, json!({"name": "ERP sync"})).await;
    let id = account["id"].as_str().unwrap().to_owned();

    // Not a tenant admin: refused, whatever the operation.
    for role in [TenantRole::Member, TenantRole::ConfigurationAdmin] {
        let member = db.add_member(t, role).await;
        let session = open_session(&api, t, member.account_id).await;
        for (method, path) in [
            (Method::GET, "/api/v1/tenant/service-accounts".to_owned()),
            (Method::POST, "/api/v1/tenant/service-accounts".to_owned()),
            (Method::GET, format!("/api/v1/tenant/service-accounts/{id}")),
            (
                Method::GET,
                format!("/api/v1/tenant/service-accounts/{id}/tokens"),
            ),
        ] {
            let (status, problem) =
                send(with_session(&api, t, &session, method.clone(), &path).json(&json!({"name": "Mine"})))
                    .await;
            assert_eq!(
                (status, problem["code"].as_str()),
                (403, Some("forbidden")),
                "{role:?} {method} {path}"
            );
        }
    }

    // Names are unique whatever the case.
    let (status, problem) = send(
        with_session(
            &api,
            t,
            &admin(&api, t),
            Method::POST,
            "/api/v1/tenant/service-accounts",
        )
        .json(&json!({"name": "erp SYNC"})),
    )
    .await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (409, Some("service_account.name_taken"))
    );
    let (status, problem) = send(
        with_session(
            &api,
            t,
            &admin(&api, t),
            Method::POST,
            "/api/v1/tenant/service-accounts",
        )
        .json(&json!({"name": " "})),
    )
    .await;
    assert_eq!(status, 400, "{problem}");
    assert_eq!(problem["errors"][0]["field"], "name");

    // Another tenant neither sees it, nor grants it, nor accepts its token.
    let b = &db.tenant_b;
    let (status, _) = send(with_session(
        &api,
        b,
        &admin(&api, b),
        Method::GET,
        &format!("/api/v1/tenant/service-accounts/{id}"),
    ))
    .await;
    assert_eq!(status, 404);
    let (plat_b, _) = project(&api, b, "PLAT").await;
    let reader = role(&db, b, "Reader").await;
    let (status, problem) = send(
        with_session(
            &api,
            b,
            &admin(&api, b),
            Method::POST,
            &format!("/api/v1/nodes/{plat_b}/grants"),
        )
        .json(&json!({"roleId": reader, "serviceAccountId": id})),
    )
    .await;
    assert_eq!(status, 400, "{problem}");
    assert_eq!(problem["errors"][0]["field"], "serviceAccountId");
    let value = token_of(&api, t, &id, &["tickets:read"]).await;
    let (status, _) = send(with_token(&api, b, &value, Method::GET, "/api/v1/me")).await;
    assert_eq!(status, 401);

    // A token administers service accounts within the `admin` scope, but
    // never creates tokens.
    let admin_token = {
        let body = json!({"name": "Admin script", "scopes": ["admin"], "expiresOn": in_days(30)});
        let (status, created) =
            send(with_session(&api, t, &admin(&api, t), Method::POST, "/api/v1/me/api-tokens").json(&body))
                .await;
        assert_eq!(status, 201, "{created}");
        created["value"].as_str().unwrap().to_owned()
    };
    let (status, _) = send(with_token(
        &api,
        t,
        &admin_token,
        Method::GET,
        "/api/v1/tenant/service-accounts",
    ))
    .await;
    assert_eq!(status, 200);
    let (status, problem) = send(
        with_token(
            &api,
            t,
            &admin_token,
            Method::POST,
            &format!("/api/v1/tenant/service-accounts/{id}/tokens"),
        )
        .json(&json!({"name": "Sneaky", "scopes": ["tickets:read"], "expiresOn": in_days(30)})),
    )
    .await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (403, Some("session_required"))
    );
}

#[tokio::test]
async fn its_tenant_role_applies_like_a_members() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let account = service_account(
        &api,
        t,
        json!({"name": "Config bot", "tenantRole": "configuration_admin"}),
    )
    .await;
    let id = account["id"].as_str().unwrap();
    let (status, options) = send(with_session(
        &api,
        t,
        &admin(&api, t),
        Method::GET,
        &format!("/api/v1/tenant/service-accounts/{id}/tokens/options"),
    ))
    .await;
    assert_eq!(status, 200, "{options}");
    assert!(options["scopes"].as_array().unwrap().contains(&json!("admin")));
    assert_eq!(options["maxLifetimeDays"], 365);
    let value = token_of(&api, t, id, &["admin"]).await;

    // A configuration admin reads configurations, not members.
    let (status, _) = send(with_token(
        &api,
        t,
        &value,
        Method::GET,
        "/api/v1/project-configs",
    ))
    .await;
    assert_eq!(status, 200);
    let (status, _) = send(with_token(&api, t, &value, Method::GET, "/api/v1/tenant/members")).await;
    assert_eq!(status, 403);

    // Demoted: the token keeps its scope, the account loses the permission.
    let (status, _) = put(&api, t, &account, json!({"tenantRole": "member"})).await;
    assert_eq!(status, 200);
    let (status, _) = send(with_token(
        &api,
        t,
        &value,
        Method::GET,
        "/api/v1/project-configs",
    ))
    .await;
    assert_eq!(status, 403);
}
