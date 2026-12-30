//! Integration tests: the OAuth 2.1 authorization server of each tenant
//! (L15-US03), on a real PostgreSQL and Valkey.

#![allow(clippy::unwrap_used)]

mod common;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use common::{TestApi, json, multi, start};
use infra::accounts::TenantRole;
use infra::uuid::Uuid;
use reqwest::Method;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use testkit::{SeedTenant, TestDb};

const REDIRECT: &str = "https://app.example/callback";
const VERIFIER: &str = "a-pkce-verifier-of-the-test-client-long-enough-0123456789";

/// The `S256` challenge of `verifier`.
fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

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

fn with_token(
    api: &TestApi,
    tenant: &SeedTenant,
    token: &str,
    method: Method,
    path: &str,
) -> reqwest::RequestBuilder {
    api.anonymous(method, tenant, path)
        .header("authorization", format!("Bearer {token}"))
}

async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
    json(request.send().await.unwrap()).await
}

/// A form body.
fn form(params: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(params)
        .finish()
}

/// `POST path` with a form body on `tenant`'s host, without session.
async fn post_form(api: &TestApi, tenant: &SeedTenant, path: &str, params: &[(&str, &str)]) -> (u16, Value) {
    send(
        api.anonymous(Method::POST, tenant, path)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(form(params)),
    )
    .await
}

/// Registers a client as `tenant`'s admin; its id and secret.
async fn register(api: &TestApi, tenant: &SeedTenant, kind: &str) -> (String, Option<String>) {
    let body =
        json!({"name": "Test client", "redirectUris": [REDIRECT, "http://127.0.0.1/cb"], "kind": kind});
    let (status, created) = send(
        with_session(
            api,
            tenant,
            &admin(api, tenant),
            Method::POST,
            "/api/v1/tenant/oauth-clients",
        )
        .json(&body),
    )
    .await;
    assert_eq!(status, 201, "{created}");
    (
        created["client"]["clientId"].as_str().unwrap().to_owned(),
        created["clientSecret"].as_str().map(str::to_owned),
    )
}

/// The authorization request of `client_id` with `scope`.
fn request(client_id: &str, scope: &str) -> Value {
    json!({
        "client_id": client_id,
        "redirect_uri": REDIRECT,
        "response_type": "code",
        "scope": scope,
        "state": "state-123",
        "code_challenge": challenge(VERIFIER),
        "code_challenge_method": "S256",
    })
}

/// The query of `request`, for `GET /oauth/authorization`.
fn query(request: &Value) -> String {
    let pairs: Vec<(String, String)> = request
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
        .collect();
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish()
}

/// The parameters of the query of `url`.
fn params_of(url: &str) -> Vec<(String, String)> {
    url::Url::parse(url).unwrap().query_pairs().into_owned().collect()
}

fn param(url: &str, name: &str) -> Option<String> {
    params_of(url)
        .into_iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v)
}

/// The member of `session` answers `request`; the address the browser goes to.
async fn decide(
    api: &TestApi,
    tenant: &SeedTenant,
    session: &Session,
    request: &Value,
    approve: bool,
) -> String {
    let (status, answer) = send(
        with_session(api, tenant, session, Method::POST, "/api/v1/oauth/authorization")
            .json(&json!({"request": request, "approve": approve})),
    )
    .await;
    assert_eq!(status, 200, "{answer}");
    answer["redirectTo"].as_str().unwrap().to_owned()
}

/// Authorizes `client_id` with `scope` as the member of `session`: the code.
async fn code(api: &TestApi, tenant: &SeedTenant, session: &Session, client_id: &str, scope: &str) -> String {
    let to = decide(api, tenant, session, &request(client_id, scope), true).await;
    assert!(to.starts_with(REDIRECT), "{to}");
    assert_eq!(param(&to, "state").as_deref(), Some("state-123"));
    assert_eq!(
        param(&to, "iss"),
        Some(format!("https://{}.example.test", tenant.slug))
    );
    param(&to, "code").unwrap()
}

async fn exchange(
    api: &TestApi,
    tenant: &SeedTenant,
    client_id: &str,
    code: &str,
    verifier: &str,
) -> (u16, Value) {
    post_form(
        api,
        tenant,
        "/api/oauth/token",
        &[
            ("grant_type", "authorization_code"),
            ("client_id", client_id),
            ("code", code),
            ("redirect_uri", REDIRECT),
            ("code_verifier", verifier),
        ],
    )
    .await
}

async fn refresh(api: &TestApi, tenant: &SeedTenant, client_id: &str, token: &str) -> (u16, Value) {
    post_form(
        api,
        tenant,
        "/api/oauth/token",
        &[
            ("grant_type", "refresh_token"),
            ("client_id", client_id),
            ("refresh_token", token),
        ],
    )
    .await
}

/// The status of `GET /api/v1/me` with `token`.
async fn me_with(api: &TestApi, tenant: &SeedTenant, token: &str) -> u16 {
    send(with_token(api, tenant, token, Method::GET, "/api/v1/me"))
        .await
        .0
}

#[tokio::test]
async fn the_metadata_describes_the_server_and_its_resources() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let issuer = format!("https://{}.example.test", t.slug);
    let (status, metadata) =
        send(api.anonymous(Method::GET, t, "/.well-known/oauth-authorization-server")).await;
    assert_eq!(status, 200, "{metadata}");
    assert_eq!(metadata["issuer"], issuer);
    assert_eq!(
        metadata["authorization_endpoint"],
        format!("{issuer}/oauth/authorize")
    );
    assert_eq!(metadata["token_endpoint"], format!("{issuer}/api/oauth/token"));
    assert_eq!(
        metadata["revocation_endpoint"],
        format!("{issuer}/api/oauth/revoke")
    );
    assert_eq!(
        metadata["registration_endpoint"],
        format!("{issuer}/api/oauth/register")
    );
    assert_eq!(metadata["code_challenge_methods_supported"], json!(["S256"]));
    assert_eq!(
        metadata["grant_types_supported"],
        json!(["authorization_code", "refresh_token"])
    );
    assert!(
        metadata["scopes_supported"]
            .as_array()
            .unwrap()
            .contains(&json!("tickets:read"))
    );

    for (path, resource) in [
        (
            "/.well-known/oauth-protected-resource/mcp",
            format!("{issuer}/mcp"),
        ),
        (
            "/.well-known/oauth-protected-resource/api/v1",
            format!("{issuer}/api/v1"),
        ),
        ("/.well-known/oauth-protected-resource", issuer.clone()),
    ] {
        let (status, prm) = send(api.anonymous(Method::GET, t, path)).await;
        assert_eq!(status, 200, "{path}: {prm}");
        assert_eq!(prm["resource"], resource);
        assert_eq!(prm["authorization_servers"], json!([issuer]));
    }
    let (status, _) =
        send(api.anonymous(Method::GET, t, "/.well-known/oauth-protected-resource/other")).await;
    assert_eq!(status, 404);

    // Browser-based clients read it from another origin.
    let res = api
        .anonymous(Method::GET, t, "/.well-known/oauth-authorization-server")
        .header("origin", "https://inspector.example")
        .send()
        .await
        .unwrap();
    assert_eq!(res.headers()["access-control-allow-origin"], "*");
}

#[tokio::test]
async fn an_application_is_authorized_and_calls_the_api_within_the_granted_scopes() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let (client_id, _) = register(&api, t, "public").await;
    let member = db.add_member(t, TenantRole::Member).await;
    let session = open_session(&api, t, member.account_id).await;

    // The consent page learns what is asked; `admin` is not for a member.
    let asked = request(&client_id, "tickets:read admin");
    let (status, view) = send(with_session(
        &api,
        t,
        &session,
        Method::GET,
        &format!("/api/v1/oauth/authorization?{}", query(&asked)),
    ))
    .await;
    assert_eq!(status, 200, "{view}");
    assert_eq!(view["client"]["name"], "Test client");
    assert_eq!(view["client"]["dynamic"], false);
    assert_eq!(view["client"]["returnsTo"], "app.example");
    assert_eq!(view["tenant"]["name"], t.name);
    assert_eq!(view["tenant"]["url"], format!("https://{}.example.test", t.slug));
    assert_eq!(view["scopes"], json!(["tickets:read"]));
    assert!(view.get("redirectTo").is_none());

    let code = code(&api, t, &session, &client_id, "tickets:read admin").await;
    assert!(code.starts_with("mlbpp_oac_"), "{code}");
    let (status, tokens) = exchange(&api, t, &client_id, &code, VERIFIER).await;
    assert_eq!(status, 200, "{tokens}");
    assert_eq!(tokens["token_type"], "Bearer");
    assert_eq!(tokens["expires_in"], 3600);
    assert_eq!(tokens["scope"], "tickets:read");
    let access = tokens["access_token"].as_str().unwrap();
    assert!(access.starts_with("mlbpp_oat_"));
    assert!(
        tokens["refresh_token"]
            .as_str()
            .unwrap()
            .starts_with("mlbpp_ort_")
    );

    // In the member's name, within the scopes only.
    let (status, me) = send(with_token(&api, t, access, Method::GET, "/api/v1/me")).await;
    assert_eq!(status, 200, "{me}");
    assert_eq!(me["id"], member.account_id.to_string());
    let (status, _) =
        send(with_token(&api, t, access, Method::POST, "/api/v1/search").json(&json!({"query": ""}))).await;
    assert_eq!(status, 200);
    let (status, problem) = send(with_token(&api, t, access, Method::GET, "/api/v1/dashboards")).await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (403, Some("insufficient_scope"))
    );
    let (status, problem) = send(with_token(&api, t, access, Method::GET, "/api/v1/me/api-tokens")).await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (403, Some("session_required"))
    );

    // Listed in My account, with its organization.
    let (status, grants) = send(with_session(
        &api,
        t,
        &session,
        Method::GET,
        "/api/v1/me/oauth-grants",
    ))
    .await;
    assert_eq!(status, 200, "{grants}");
    assert_eq!(grants.as_array().unwrap().len(), 1);
    assert_eq!(grants[0]["clientName"], "Test client");
    assert_eq!(grants[0]["tenantName"], t.name);
    assert_eq!(grants[0]["scopes"], json!(["tickets:read"]));
    assert!(
        grants[0]["lastUsedAt"].is_string(),
        "the exchange counts as a use"
    );
}

#[tokio::test]
async fn wrong_verifiers_reused_codes_and_unregistered_addresses_are_refused() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let (client_id, _) = register(&api, t, "public").await;
    let session = admin(&api, t);

    // A wrong verifier: refused, and the code is spent.
    let first = code(&api, t, &session, &client_id, "tickets:read").await;
    let (status, error) = exchange(
        &api,
        t,
        &client_id,
        &first,
        "another-verifier-of-the-right-length-0123456789",
    )
    .await;
    assert_eq!(
        (status, error["error"].as_str()),
        (400, Some("invalid_grant")),
        "{error}"
    );
    let (status, error) = exchange(&api, t, &client_id, &first, VERIFIER).await;
    assert_eq!(
        (status, error["error"].as_str()),
        (400, Some("invalid_grant")),
        "{error}"
    );

    // A reused code: refused, and the tokens of its first exchange revoked.
    let second = code(&api, t, &session, &client_id, "tickets:read").await;
    let (status, tokens) = exchange(&api, t, &client_id, &second, VERIFIER).await;
    assert_eq!(status, 200, "{tokens}");
    let access = tokens["access_token"].as_str().unwrap();
    assert_eq!(me_with(&api, t, access).await, 200);
    let (status, error) = exchange(&api, t, &client_id, &second, VERIFIER).await;
    assert_eq!(
        (status, error["error"].as_str()),
        (400, Some("invalid_grant")),
        "{error}"
    );
    assert_eq!(me_with(&api, t, access).await, 401);
    let (status, _) = refresh(&api, t, &client_id, tokens["refresh_token"].as_str().unwrap()).await;
    assert_eq!(status, 400);

    // Another redirect URI at the token endpoint.
    let third = code(&api, t, &session, &client_id, "tickets:read").await;
    let (status, error) = post_form(
        &api,
        t,
        "/api/oauth/token",
        &[
            ("grant_type", "authorization_code"),
            ("client_id", &client_id),
            ("code", &third),
            ("redirect_uri", "https://app.example/other"),
            ("code_verifier", VERIFIER),
        ],
    )
    .await;
    assert_eq!(
        (status, error["error"].as_str()),
        (400, Some("invalid_grant")),
        "{error}"
    );

    // An unregistered redirect URI, or an unknown client: never sent back.
    let mut evil = request(&client_id, "tickets:read");
    evil["redirect_uri"] = json!("https://evil.example/callback");
    let (status, problem) = send(with_session(
        &api,
        t,
        &session,
        Method::GET,
        &format!("/api/v1/oauth/authorization?{}", query(&evil)),
    ))
    .await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (400, Some("oauth.invalid_redirect_uri"))
    );
    let (status, problem) = send(
        with_session(&api, t, &session, Method::POST, "/api/v1/oauth/authorization")
            .json(&json!({"request": evil, "approve": true})),
    )
    .await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (400, Some("oauth.invalid_redirect_uri"))
    );
    let unknown = request("mlbpp_client_unknownunknownunknown12", "tickets:read");
    let (status, problem) = send(with_session(
        &api,
        t,
        &session,
        Method::GET,
        &format!("/api/v1/oauth/authorization?{}", query(&unknown)),
    ))
    .await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (400, Some("oauth.invalid_client"))
    );

    // A native client's loopback address, on the port it picked.
    let mut native = request(&client_id, "tickets:read");
    native["redirect_uri"] = json!("http://127.0.0.1:51234/cb");
    let to = decide(&api, t, &session, &native, true).await;
    assert!(to.starts_with("http://127.0.0.1:51234/cb?code="), "{to}");

    // Without PKCE: the error goes back to the application.
    let mut plain = request(&client_id, "tickets:read");
    plain["code_challenge_method"] = json!("plain");
    let (status, view) = send(with_session(
        &api,
        t,
        &session,
        Method::GET,
        &format!("/api/v1/oauth/authorization?{}", query(&plain)),
    ))
    .await;
    assert_eq!(status, 200, "{view}");
    let to = view["redirectTo"].as_str().unwrap();
    assert_eq!(param(to, "error").as_deref(), Some("invalid_request"));
    assert_eq!(param(to, "state").as_deref(), Some("state-123"));
    // Of whom: the page asks first when it registered itself.
    assert_eq!(view["client"]["dynamic"], false);
    assert_eq!(view["client"]["returnsTo"], "app.example");
    assert!(view.get("tenant").is_none() && view.get("scopes").is_none());
}

#[tokio::test]
async fn a_loopback_address_never_hides_another_host() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let session = admin(&api, t);
    let (client_id, _) = register(&api, t, "public").await;
    // `http://127.0.0.1/cb` is registered: a browser sent to this address
    // goes to evil.example, 127.0.0.1:1 being user info (L17-US03).
    for evil in [
        "http://127.0.0.1:1@evil.example/cb",
        "http://[::1]:1@evil.example/cb",
    ] {
        let mut asked = request(&client_id, "tickets:read");
        asked["redirect_uri"] = json!(evil);
        let (status, problem) = send(with_session(
            &api,
            t,
            &session,
            Method::GET,
            &format!("/api/v1/oauth/authorization?{}", query(&asked)),
        ))
        .await;
        assert_eq!(
            (status, problem["code"].as_str()),
            (400, Some("oauth.invalid_redirect_uri")),
            "{evil}: {problem}"
        );
        // Nor is a malformed request sent back there.
        asked["response_type"] = json!("token");
        let (status, answer) = send(with_session(
            &api,
            t,
            &session,
            Method::GET,
            &format!("/api/v1/oauth/authorization?{}", query(&asked)),
        ))
        .await;
        assert!(
            !answer.to_string().contains("evil.example"),
            "{evil}: {status} {answer}"
        );
        asked["response_type"] = json!("code");
        let (status, problem) = send(
            with_session(&api, t, &session, Method::POST, "/api/v1/oauth/authorization")
                .json(&json!({"request": asked, "approve": true})),
        )
        .await;
        assert_eq!(
            (status, problem["code"].as_str()),
            (400, Some("oauth.invalid_redirect_uri")),
            "{evil}: {problem}"
        );
    }
    // The port of the machine itself still varies.
    let mut native = request(&client_id, "tickets:read");
    native["redirect_uri"] = json!("http://127.0.0.1:51234/cb");
    let to = decide(&api, t, &session, &native, true).await;
    assert!(to.starts_with("http://127.0.0.1:51234/cb?"), "{to}");
}

#[tokio::test]
async fn a_refusal_sends_access_denied() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let (client_id, _) = register(&api, t, "public").await;
    let to = decide(
        &api,
        t,
        &admin(&api, t),
        &request(&client_id, "tickets:read"),
        false,
    )
    .await;
    assert!(to.starts_with(REDIRECT), "{to}");
    assert_eq!(param(&to, "error").as_deref(), Some("access_denied"));
    assert_eq!(param(&to, "state").as_deref(), Some("state-123"));
    assert_eq!(param(&to, "code"), None);
    let (_, grants) = send(with_session(
        &api,
        t,
        &admin(&api, t),
        Method::GET,
        "/api/v1/me/oauth-grants",
    ))
    .await;
    assert_eq!(grants, json!([]));
}

#[tokio::test]
async fn refresh_tokens_rotate_and_a_reuse_revokes_the_family() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let (client_id, _) = register(&api, t, "public").await;
    let session = admin(&api, t);
    let code = code(&api, t, &session, &client_id, "tickets:write time:read").await;
    let (_, first) = exchange(&api, t, &client_id, &code, VERIFIER).await;
    let first_refresh = first["refresh_token"].as_str().unwrap();

    let (status, second) = refresh(&api, t, &client_id, first_refresh).await;
    assert_eq!(status, 200, "{second}");
    assert_ne!(second["refresh_token"], first["refresh_token"]);
    assert_eq!(second["scope"], "tickets:write time:read");
    let second_access = second["access_token"].as_str().unwrap();
    assert_eq!(me_with(&api, t, second_access).await, 200);

    // Narrowed, never widened.
    let (status, narrowed) = post_form(
        &api,
        t,
        "/api/oauth/token",
        &[
            ("grant_type", "refresh_token"),
            ("client_id", &client_id),
            ("refresh_token", second["refresh_token"].as_str().unwrap()),
            ("scope", "tickets:read"),
        ],
    )
    .await;
    assert_eq!(status, 200, "{narrowed}");
    assert_eq!(narrowed["scope"], "tickets:read");
    let (status, error) = post_form(
        &api,
        t,
        "/api/oauth/token",
        &[
            ("grant_type", "refresh_token"),
            ("client_id", &client_id),
            ("refresh_token", narrowed["refresh_token"].as_str().unwrap()),
            ("scope", "admin"),
        ],
    )
    .await;
    assert_eq!(
        (status, error["error"].as_str()),
        (400, Some("invalid_scope")),
        "{error}"
    );

    // The first refresh token again: stolen. Everything of the family stops.
    let (status, error) = refresh(&api, t, &client_id, first_refresh).await;
    assert_eq!(
        (status, error["error"].as_str()),
        (400, Some("invalid_grant")),
        "{error}"
    );
    assert_eq!(me_with(&api, t, second_access).await, 401);
    let (status, _) = refresh(&api, t, &client_id, narrowed["refresh_token"].as_str().unwrap()).await;
    assert_eq!(status, 400);

    // Another client cannot use them.
    let (other, _) = register(&api, t, "public").await;
    let code = self::code(&api, t, &session, &client_id, "tickets:read").await;
    let (status, error) = exchange(&api, t, &other, &code, VERIFIER).await;
    assert_eq!(
        (status, error["error"].as_str()),
        (400, Some("invalid_grant")),
        "{error}"
    );
}

#[tokio::test]
async fn authorizing_again_with_fewer_scopes_narrows_the_tokens_issued() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let a = &db.tenant_a;
    let session = admin(&api, a);
    let (client, _) = register(&api, a, "public").await;
    let wide = code(&api, a, &session, &client, "dashboards:read tickets:read").await;
    let (status, first) = exchange(&api, a, &client, &wide, VERIFIER).await;
    assert_eq!(status, 200, "{first}");
    let access = first["access_token"].as_str().unwrap();
    let dashboards = || send(with_token(&api, a, access, Method::GET, "/api/v1/dashboards"));
    assert_eq!(dashboards().await.0, 200);

    code(&api, a, &session, &client, "tickets:read").await;
    let (status, body) = dashboards().await;
    assert_eq!(status, 403, "{body}");
    let (status, renewed) = refresh(&api, a, &client, first["refresh_token"].as_str().unwrap()).await;
    assert_eq!(status, 200, "{renewed}");
    assert_eq!(renewed["scope"], "tickets:read");
}

#[tokio::test]
async fn revoking_from_my_account_or_by_the_client_stops_the_tokens_at_once() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let (client_id, _) = register(&api, t, "public").await;
    let session = admin(&api, t);
    let code = code(&api, t, &session, &client_id, "tickets:read").await;
    let (_, tokens) = exchange(&api, t, &client_id, &code, VERIFIER).await;
    let access = tokens["access_token"].as_str().unwrap();
    assert_eq!(me_with(&api, t, access).await, 200);

    let (_, grants) = send(with_session(
        &api,
        t,
        &session,
        Method::GET,
        "/api/v1/me/oauth-grants",
    ))
    .await;
    let id = grants[0]["id"].as_str().unwrap();
    let (status, _) = send(with_session(
        &api,
        t,
        &session,
        Method::DELETE,
        &format!("/api/v1/me/oauth-grants/{id}"),
    ))
    .await;
    assert_eq!(status, 204);
    let (status, problem) = send(with_token(&api, t, access, Method::GET, "/api/v1/me")).await;
    assert_eq!((status, problem["code"].as_str()), (401, Some("token.invalid")));
    let (status, error) = refresh(&api, t, &client_id, tokens["refresh_token"].as_str().unwrap()).await;
    assert_eq!((status, error["error"].as_str()), (400, Some("invalid_grant")));
    let (status, _) = send(with_session(
        &api,
        t,
        &session,
        Method::DELETE,
        &format!("/api/v1/me/oauth-grants/{id}"),
    ))
    .await;
    assert_eq!(status, 404, "already revoked");

    // RFC 7009: the client revokes its refresh token, and the family with it.
    let code = self::code(&api, t, &session, &client_id, "tickets:read").await;
    let (_, tokens) = exchange(&api, t, &client_id, &code, VERIFIER).await;
    let access = tokens["access_token"].as_str().unwrap();
    let res = api
        .anonymous(Method::POST, t, "/api/oauth/revoke")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(form(&[
            ("client_id", &client_id),
            ("token", tokens["refresh_token"].as_str().unwrap()),
        ]))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(me_with(&api, t, access).await, 401);
    // Unknown tokens too: nothing is revealed.
    let (status, _) = post_form(
        &api,
        t,
        "/api/oauth/revoke",
        &[("client_id", &client_id), ("token", "nothing")],
    )
    .await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn codes_and_tokens_work_in_their_tenant_only() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let (client_id, _) = register(&api, a, "public").await;
    let code = code(&api, a, &admin(&api, a), &client_id, "tickets:read").await;

    // The client and its code are unknown on another tenant's host.
    let (status, error) = exchange(&api, b, &client_id, &code, VERIFIER).await;
    assert_eq!(
        (status, error["error"].as_str()),
        (401, Some("invalid_client")),
        "{error}"
    );
    let (status, tokens) = exchange(&api, a, &client_id, &code, VERIFIER).await;
    assert_eq!(
        status, 200,
        "the failed attempt elsewhere did not spend it: {tokens}"
    );
    let access = tokens["access_token"].as_str().unwrap();
    assert_eq!(me_with(&api, a, access).await, 200);
    assert_eq!(me_with(&api, b, access).await, 401);
}

#[tokio::test]
async fn an_address_registers_a_bounded_number_of_applications() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let register = |ip: &'static str| {
        send(
            api.anonymous(Method::POST, t, "/api/oauth/register")
                .header("x-forwarded-for", ip)
                .json(
                    &json!({"client_name": "Assistant", "redirect_uris": ["https://assistant.example/cb"]}),
                ),
        )
    };
    // Unbounded, anyone could fill a tenant with clients (L17-US03).
    for _ in 0..domain::oauth::MAX_REGISTRATIONS_PER_ADDRESS {
        let (status, client) = register("192.0.2.70").await;
        assert_eq!(status, 201, "{client}");
    }
    let (status, refused) = register("192.0.2.70").await;
    assert_eq!(
        (status, refused["code"].as_str()),
        (429, Some("too_many_requests")),
        "{refused}"
    );
    let (status, client) = register("192.0.2.71").await;
    assert_eq!(status, 201, "another address: {client}");
}

#[tokio::test]
async fn confidential_clients_authenticate_with_their_secret() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let (client_id, secret) = register(&api, t, "confidential").await;
    let secret = secret.unwrap();
    assert!(secret.starts_with("mlbpp_ocs_"));
    let session = admin(&api, t);

    let token_with = |code: String, basic: Option<String>, body_secret: Option<String>| {
        let mut params = vec![
            ("grant_type".to_owned(), "authorization_code".to_owned()),
            ("code".to_owned(), code),
            ("code_verifier".to_owned(), VERIFIER.to_owned()),
        ];
        let mut request = api
            .anonymous(Method::POST, t, "/api/oauth/token")
            .header("content-type", "application/x-www-form-urlencoded");
        match basic {
            Some(credentials) => {
                request = request.header("authorization", format!("Basic {}", STANDARD.encode(credentials)));
            }
            None => params.push(("client_id".to_owned(), client_id.clone())),
        }
        if let Some(secret) = body_secret {
            params.push(("client_secret".to_owned(), secret));
        }
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(params)
            .finish();
        send(request.body(body))
    };

    let code = self::code(&api, t, &session, &client_id, "tickets:read").await;
    let (status, error) = token_with(code, None, None).await;
    assert_eq!(
        (status, error["error"].as_str()),
        (401, Some("invalid_client")),
        "no secret"
    );
    let code = self::code(&api, t, &session, &client_id, "tickets:read").await;
    let (status, _) = token_with(code, Some(format!("{client_id}:mlbpp_ocs_wrong")), None).await;
    assert_eq!(status, 401, "a wrong secret");
    let code = self::code(&api, t, &session, &client_id, "tickets:read").await;
    let (status, tokens) = token_with(code, Some(format!("{client_id}:{secret}")), None).await;
    assert_eq!(status, 200, "Basic: {tokens}");
    let code = self::code(&api, t, &session, &client_id, "tickets:read").await;
    let (status, tokens) = token_with(code, None, Some(secret.clone())).await;
    assert_eq!(status, 200, "in the body: {tokens}");
}

#[tokio::test]
async fn applications_register_themselves_unless_the_admin_turned_it_off() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let session = admin(&api, t);
    let metadata = json!({
        "client_name": "Claude",
        "redirect_uris": ["https://claude.ai/api/mcp/auth_callback"],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none"
    });
    let (status, registered) = send(
        api.anonymous(Method::POST, t, "/api/oauth/register")
            .json(&metadata),
    )
    .await;
    assert_eq!(status, 201, "{registered}");
    let client_id = registered["client_id"].as_str().unwrap();
    assert!(client_id.starts_with("mlbpp_client_"));
    assert_eq!(registered["token_endpoint_auth_method"], "none");
    assert_eq!(
        registered["redirect_uris"],
        json!(["https://claude.ai/api/mcp/auth_callback"])
    );

    // The consent page says it named itself; the admin sees it.
    let mut asked = request(client_id, "tickets:read");
    asked["redirect_uri"] = json!("https://claude.ai/api/mcp/auth_callback");
    asked["resource"] = json!(format!("https://{}.example.test/mcp", t.slug));
    let (status, view) = send(with_session(
        &api,
        t,
        &session,
        Method::GET,
        &format!("/api/v1/oauth/authorization?{}", query(&asked)),
    ))
    .await;
    assert_eq!(status, 200, "{view}");
    assert_eq!(
        view["client"],
        json!({"name": "Claude", "dynamic": true, "returnsTo": "claude.ai"})
    );
    let (_, clients) = send(with_session(
        &api,
        t,
        &session,
        Method::GET,
        "/api/v1/tenant/oauth-clients",
    ))
    .await;
    assert_eq!(clients[0]["dynamic"], true);

    // Confidential clients and other flows cannot register themselves.
    let (status, error) = send(
        api.anonymous(Method::POST, t, "/api/oauth/register")
            .json(&json!({"redirect_uris": ["https://a.example/cb"], "token_endpoint_auth_method": "client_secret_basic"})),
    )
    .await;
    assert_eq!(
        (status, error["error"].as_str()),
        (400, Some("invalid_client_metadata"))
    );
    let (status, error) = send(
        api.anonymous(Method::POST, t, "/api/oauth/register")
            .json(&json!({"redirect_uris": ["http://evil.example/cb"]})),
    )
    .await;
    assert_eq!(
        (status, error["error"].as_str()),
        (400, Some("invalid_redirect_uri"))
    );

    // Turned off: refused, and gone from the metadata.
    let res = with_session(&api, t, &session, Method::GET, "/api/v1/tenant/auth-policy")
        .send()
        .await
        .unwrap();
    let etag = res.headers()["etag"].to_str().unwrap().to_owned();
    let (_, mut policy) = json(res).await;
    assert_eq!(policy["oauthDynamicRegistration"], true, "on by default");
    policy["oauthDynamicRegistration"] = json!(false);
    let (status, policy) = send(
        with_session(&api, t, &session, Method::PUT, "/api/v1/tenant/auth-policy")
            .header("if-match", etag)
            .json(&policy),
    )
    .await;
    assert_eq!(status, 200, "{policy}");
    assert_eq!(policy["oauthDynamicRegistration"], false);
    let (status, error) = send(
        api.anonymous(Method::POST, t, "/api/oauth/register")
            .json(&metadata),
    )
    .await;
    assert_eq!((status, error["error"].as_str()), (403, Some("access_denied")));
    let (_, metadata) = send(api.anonymous(Method::GET, t, "/.well-known/oauth-authorization-server")).await;
    assert!(metadata.get("registration_endpoint").is_none(), "{metadata}");
}

#[tokio::test]
async fn tenant_admins_alone_manage_clients_and_deleting_one_stops_its_tokens() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let session = admin(&api, t);
    let member = db.add_member(t, TenantRole::ConfigurationAdmin).await;
    let member = open_session(&api, t, member.account_id).await;
    let (status, problem) = send(with_session(
        &api,
        t,
        &member,
        Method::GET,
        "/api/v1/tenant/oauth-clients",
    ))
    .await;
    assert_eq!((status, problem["code"].as_str()), (403, Some("forbidden")));

    let (status, problem) = send(
        with_session(&api, t, &session, Method::POST, "/api/v1/tenant/oauth-clients")
            .json(&json!({"name": " ", "redirectUris": ["http://evil.example/cb"], "kind": "public"})),
    )
    .await;
    assert_eq!(status, 400, "{problem}");
    assert_eq!(
        problem["errors"],
        json!([{"field": "name", "code": "required"}, {"field": "redirectUris[0]", "code": "insecure"}])
    );

    let (client_id, secret) = register(&api, t, "public").await;
    assert_eq!(secret, None);
    let code = code(&api, t, &session, &client_id, "tickets:read").await;
    let (_, tokens) = exchange(&api, t, &client_id, &code, VERIFIER).await;
    let access = tokens["access_token"].as_str().unwrap();
    let (_, clients) = send(with_session(
        &api,
        t,
        &session,
        Method::GET,
        "/api/v1/tenant/oauth-clients",
    ))
    .await;
    assert_eq!(clients.as_array().unwrap().len(), 1);
    assert_eq!(clients[0]["clientId"], client_id);
    assert_eq!(clients[0]["kind"], "public");
    assert!(clients[0].get("clientSecret").is_none());
    let id = clients[0]["id"].as_str().unwrap();
    let (status, _) = send(with_session(
        &api,
        t,
        &session,
        Method::DELETE,
        &format!("/api/v1/tenant/oauth-clients/{id}"),
    ))
    .await;
    assert_eq!(status, 204);
    assert_eq!(me_with(&api, t, access).await, 401);
    let (_, grants) = send(with_session(
        &api,
        t,
        &session,
        Method::GET,
        "/api/v1/me/oauth-grants",
    ))
    .await;
    assert_eq!(grants, json!([]));
}

#[tokio::test]
async fn a_member_suspended_or_turned_external_loses_the_access() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let (client_id, _) = register(&api, t, "public").await;
    let member = db.add_member(t, TenantRole::Member).await;
    let session = open_session(&api, t, member.account_id).await;
    let code = code(&api, t, &session, &client_id, "tickets:read").await;
    let (_, tokens) = exchange(&api, t, &client_id, &code, VERIFIER).await;
    let access = tokens["access_token"].as_str().unwrap();
    assert_eq!(me_with(&api, t, access).await, 200);

    db.exec_as_owner(&format!(
        "UPDATE membership SET account_type = 'external' WHERE account_id = '{}'",
        member.account_id
    ))
    .await;
    assert_eq!(me_with(&api, t, access).await, 403);
    let (status, error) = refresh(&api, t, &client_id, tokens["refresh_token"].as_str().unwrap()).await;
    assert_eq!(
        (status, error["error"].as_str()),
        (400, Some("invalid_grant")),
        "{error}"
    );
}

/// A project `key` with a story type, made by `tenant`'s admin: the type's id.
async fn project(api: &TestApi, tenant: &SeedTenant, key: &str) -> String {
    let session = admin(api, tenant);
    let (status, node) = send(
        with_session(api, tenant, &session, Method::POST, "/api/v1/nodes")
            .json(&json!({"type": "project", "name": key, "key": key})),
    )
    .await;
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
async fn a_token_issued_for_the_mcp_server_says_so_and_its_changes_are_made_through_mcp() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let t = &db.tenant_a;
    let story = project(&api, t, "PLAT").await;
    let (client_id, _) = register(&api, t, "public").await;
    let session = admin(&api, t);
    let issuer = format!("https://{}.example.test", t.slug);
    let mut asked = request(&client_id, "tickets:write");
    asked["resource"] = json!(format!("{issuer}/mcp"));

    // At the token endpoint, a `resource` must be the one authorized.
    let to = decide(&api, t, &session, &asked, true).await;
    let mcp_code = param(&to, "code").unwrap();
    let (status, error) = post_form(
        &api,
        t,
        "/api/oauth/token",
        &[
            ("grant_type", "authorization_code"),
            ("client_id", &client_id),
            ("code", &mcp_code),
            ("redirect_uri", REDIRECT),
            ("code_verifier", VERIFIER),
            ("resource", &format!("{issuer}/api/v1")),
        ],
    )
    .await;
    assert_eq!((status, error["error"].as_str()), (400, Some("invalid_target")));

    let to = decide(&api, t, &session, &asked, true).await;
    let mcp_code = param(&to, "code").unwrap();
    let (status, tokens) = post_form(
        &api,
        t,
        "/api/oauth/token",
        &[
            ("grant_type", "authorization_code"),
            ("client_id", &client_id),
            ("code", &mcp_code),
            ("redirect_uri", REDIRECT),
            ("code_verifier", VERIFIER),
            ("resource", &format!("{issuer}/mcp/")),
        ],
    )
    .await;
    assert_eq!(status, 200, "{tokens}");
    let access = tokens["access_token"].as_str().unwrap();

    // The token tells what it is for.
    let (status, credential) = send(with_token(&api, t, access, Method::GET, "/api/v1/me/token")).await;
    assert_eq!(status, 200, "{credential}");
    assert_eq!(credential["kind"], "oauth");
    assert_eq!(credential["audience"], "mcp");
    assert_eq!(credential["scopes"], json!(["tickets:write"]));
    assert_eq!(credential["tenantSlug"], t.slug);
    assert_eq!(
        credential["principalId"],
        api.session(t).member.account_id.to_string()
    );
    let expires = time::OffsetDateTime::parse(
        credential["expiresAt"].as_str().unwrap(),
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap();
    let left = (expires - time::OffsetDateTime::now_utc()).whole_seconds();
    assert!((3500..=3600).contains(&left), "{left}");

    // What it changes is recorded as done through MCP.
    let (status, issue) = send(
        with_token(&api, t, access, Method::POST, "/api/v1/projects/PLAT/issues")
            .json(&json!({"typeId": story, "summary": "Asked to an assistant"})),
    )
    .await;
    assert_eq!(status, 201, "{issue}");
    let (_, activity) = send(with_token(
        &api,
        t,
        access,
        Method::GET,
        "/api/v1/issues/PLAT-1/activity",
    ))
    .await;
    assert_eq!(activity["items"][0]["action"], "created");
    assert_eq!(activity["items"][0]["origin"], "mcp");

    // A refresh keeps the resource, and cannot move to another one.
    let refresh_token = tokens["refresh_token"].as_str().unwrap();
    let (status, error) = post_form(
        &api,
        t,
        "/api/oauth/token",
        &[
            ("grant_type", "refresh_token"),
            ("client_id", &client_id),
            ("refresh_token", refresh_token),
            ("resource", &issuer),
        ],
    )
    .await;
    assert_eq!((status, error["error"].as_str()), (400, Some("invalid_target")));
    let (status, refreshed) = refresh(&api, t, &client_id, refresh_token).await;
    assert_eq!(status, 200, "{refreshed}");
    let (_, credential) = send(with_token(
        &api,
        t,
        refreshed["access_token"].as_str().unwrap(),
        Method::GET,
        "/api/v1/me/token",
    ))
    .await;
    assert_eq!(credential["audience"], "mcp");

    // Without a resource, a token is for the organization, and its changes
    // come from the API.
    let code = code(&api, t, &session, &client_id, "tickets:write").await;
    let (_, tokens) = exchange(&api, t, &client_id, &code, VERIFIER).await;
    let plain = tokens["access_token"].as_str().unwrap();
    let (_, credential) = send(with_token(&api, t, plain, Method::GET, "/api/v1/me/token")).await;
    assert_eq!(credential["audience"], "tenant");
    send(
        with_token(&api, t, plain, Method::PATCH, "/api/v1/issues/PLAT-1")
            .header("if-match", "*")
            .json(&json!({"summary": "Asked to a script"})),
    )
    .await;
    let (_, activity) = send(with_token(
        &api,
        t,
        plain,
        Method::GET,
        "/api/v1/issues/PLAT-1/activity",
    ))
    .await;
    assert_eq!(activity["items"][0]["origin"], "api", "{activity}");

    // A session says what it is too.
    let (status, credential) = send(with_session(&api, t, &session, Method::GET, "/api/v1/me/token")).await;
    assert_eq!(status, 200, "{credential}");
    assert_eq!(credential["kind"], "session");
    assert_eq!(credential["audience"], Value::Null);
    assert_eq!(credential["scopes"], Value::Null);
    assert_eq!(credential["expiresAt"], Value::Null);
}
