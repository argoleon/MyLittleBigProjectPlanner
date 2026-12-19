//! Integration tests: rate limits of the API per token, person, address and
//! tenant (L15-US06), on a real PostgreSQL and Valkey.

#![allow(clippy::unwrap_used)]

mod common;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::{TestApi, json, multi};
use domain::api_quota::ApiLimits;
use infra::accounts::TenantRole;
use reqwest::Method;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use testkit::{SeedTenant, TestDb};

/// Limits high enough not to get in the way.
const ROOMY: ApiLimits = ApiLimits {
    token: 1_000,
    user: 1_000,
    address: 1_000,
    tenant: 1_000,
};

/// An API with the limits `limits`.
async fn start(db: &TestDb, limits: ApiLimits) -> TestApi {
    common::start_with(db, multi(), move |state, settings| {
        api::app(state.with_api_limits(limits), settings)
    })
    .await
}

/// Another instance of `first`, with the same limits.
async fn another(db: &TestDb, first: &TestApi, limits: ApiLimits) -> TestApi {
    common::start_on(
        db,
        multi(),
        first.valkey.clone(),
        first.key_prefix.clone(),
        move |state, settings| api::app(state.with_api_limits(limits), settings),
    )
    .await
}

fn with_token(api: &TestApi, tenant: &SeedTenant, value: &str, path: &str) -> reqwest::RequestBuilder {
    api.anonymous(Method::GET, tenant, path)
        .header("authorization", format!("Bearer {value}"))
}

/// A token of the tenant admin of `tenant` with `scopes`, created through
/// their session; its value.
async fn token(api: &TestApi, tenant: &SeedTenant, scopes: &[&str]) -> String {
    let expires = time::OffsetDateTime::now_utc().date() + time::Duration::days(30);
    let body = json!({"name": "Script", "scopes": scopes, "expiresOn": expires.to_string()});
    let res = api
        .request(Method::POST, tenant, "/api/v1/me/api-tokens")
        .json(&body)
        .send()
        .await
        .unwrap();
    let (status, created) = json(res).await;
    assert_eq!(status, 201, "{created}");
    created["value"].as_str().unwrap().to_owned()
}

/// The `RateLimit-*` headers of `res`: limit, remaining, reset.
fn rate_limit(res: &reqwest::Response) -> Option<(u32, u32, u64)> {
    let header = |name: &str| res.headers().get(name)?.to_str().ok()?.parse::<u64>().ok();
    Some((
        u32::try_from(header("ratelimit-limit")?).ok()?,
        u32::try_from(header("ratelimit-remaining")?).ok()?,
        header("ratelimit-reset")?,
    ))
}

/// Asserts `res` is a 429 `too_many_requests` with `Retry-After` and the
/// headers of `limit`, nothing left.
async fn assert_refused(res: reqwest::Response, limit: u32) {
    let headers = rate_limit(&res).expect("RateLimit headers");
    let retry: u64 = res.headers()["retry-after"].to_str().unwrap().parse().unwrap();
    assert!((1..=120).contains(&retry), "{retry}");
    assert_eq!((headers.0, headers.1), (limit, 0));
    assert_eq!(headers.2, retry, "the reset is the delay to retry");
    let (status, body) = json(res).await;
    assert_eq!(status, 429, "{body}");
    assert_eq!(body["code"], "too_many_requests");
}

#[tokio::test]
async fn a_token_sees_its_limit_and_gets_429_with_retry_after_beyond_it() {
    let db = TestDb::new().await;
    let api = start(&db, ApiLimits { token: 3, ..ROOMY }).await;
    let t = &db.tenant_a;
    let value = token(&api, t, &["tickets:read"]).await;

    for left in [2, 1, 0] {
        let res = with_token(&api, t, &value, "/api/v1/me").send().await.unwrap();
        assert_eq!(res.status(), 200);
        let (limit, remaining, reset) = rate_limit(&res).expect("RateLimit headers");
        assert_eq!((limit, remaining), (3, left));
        assert!((1..=60).contains(&reset), "{reset}");
    }
    let res = with_token(&api, t, &value, "/api/v1/me").send().await.unwrap();
    assert_refused(res, 3).await;
    // Refused on any route: the token, not the operation, is limited.
    let res = with_token(&api, t, &value, "/api/v1/nodes").send().await.unwrap();
    assert_refused(res, 3).await;

    // Another token of the same owner has its own counter.
    let other = token(&api, t, &["tickets:read"]).await;
    let res = with_token(&api, t, &other, "/api/v1/me").send().await.unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(rate_limit(&res).map(|h| h.1), Some(2));
}

#[tokio::test]
async fn a_tenant_over_its_quota_is_limited_while_other_tenants_carry_on() {
    let db = TestDb::new().await;
    let api = start(
        &db,
        ApiLimits {
            token: 3,
            tenant: 100,
            ..ROOMY
        },
    )
    .await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    // Tenant A's own quota, set by the platform super admin: 4 a minute.
    infra::sqlx::query("UPDATE tenant SET api_rate_limit_per_minute = 4 WHERE id = $1")
        .bind(a.id)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    let (first, second) = (token(&api, a, &["admin"]).await, token(&api, a, &["admin"]).await);

    for _ in 0..3 {
        let res = with_token(&api, a, &first, "/api/v1/me").send().await.unwrap();
        assert_eq!(res.status(), 200);
    }
    // The second token is far from its own limit, but the tenant has one
    // request left: the headers tell of the tighter counter.
    let res = with_token(&api, a, &second, "/api/v1/me").send().await.unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(rate_limit(&res).map(|h| (h.0, h.1)), Some((4, 0)));
    let res = with_token(&api, a, &second, "/api/v1/me").send().await.unwrap();
    assert_refused(res, 4).await;

    // Tenant B is not affected.
    let other = token(&api, b, &["tickets:read"]).await;
    let res = with_token(&api, b, &other, "/api/v1/me").send().await.unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(rate_limit(&res).map(|h| (h.0, h.1)), Some((3, 2)));

    // Tenant A's web sessions do not count in its quota, and carry on.
    let res = api.request(Method::GET, a, "/api/v1/me").send().await.unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(rate_limit(&res).map(|h| h.0), Some(1_000), "the person's limit");
}

#[tokio::test]
async fn the_limit_of_a_token_is_shared_by_every_api_instance() {
    let db = TestDb::new().await;
    let limits = ApiLimits { token: 4, ..ROOMY };
    let one = start(&db, limits).await;
    let two = another(&db, &one, limits).await;
    let t = &db.tenant_a;
    let value = token(&one, t, &["tickets:read"]).await;

    for api in [&one, &two, &one, &two] {
        let res = with_token(api, t, &value, "/api/v1/me").send().await.unwrap();
        assert_eq!(res.status(), 200);
    }
    let res = with_token(&two, t, &value, "/api/v1/me").send().await.unwrap();
    assert_refused(res, 4).await;
    let res = with_token(&one, t, &value, "/api/v1/me").send().await.unwrap();
    assert_refused(res, 4).await;
}

#[tokio::test]
async fn web_sessions_are_limited_per_person() {
    let db = TestDb::new().await;
    let api = start(&db, ApiLimits { user: 3, ..ROOMY }).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);

    for left in [2, 1, 0] {
        let res = api.request(Method::GET, a, "/api/v1/me").send().await.unwrap();
        assert_eq!(res.status(), 200);
        assert_eq!(rate_limit(&res).map(|h| (h.0, h.1)), Some((3, left)));
    }
    let res = api.request(Method::GET, a, "/api/v1/me").send().await.unwrap();
    assert_refused(res, 3).await;
    // Another person (tenant B's admin) carries on.
    let res = api.request(Method::GET, b, "/api/v1/me").send().await.unwrap();
    assert_eq!(res.status(), 200);
}

#[tokio::test]
async fn requests_without_a_valid_credential_are_limited_per_address() {
    let db = TestDb::new().await;
    let api = start(&db, ApiLimits { address: 3, ..ROOMY }).await;
    let t = &db.tenant_a;

    // A public route, without credential: counted before it is served.
    let res = api
        .anonymous(Method::GET, t, "/api/v1/ping")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(rate_limit(&res).map(|h| (h.0, h.1)), Some((3, 2)));
    // A made-up token: refused, and counted as no credential.
    let made_up = "mlbpp_pat_aaaaaaaaaaaa_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let res = with_token(&api, t, made_up, "/api/v1/me").send().await.unwrap();
    assert_eq!(res.status(), 401);
    assert_eq!(rate_limit(&res).map(|h| (h.0, h.1)), Some((3, 1)));
    let res = api.anonymous(Method::GET, t, "/api/v1/me").send().await.unwrap();
    assert_eq!(res.status(), 401);
    assert_eq!(rate_limit(&res).map(|h| h.1), Some(0));
    let res = api
        .anonymous(Method::GET, t, "/api/v1/ping")
        .send()
        .await
        .unwrap();
    assert_refused(res, 3).await;

    // A signed-in member from the same address carries on.
    let res = api.request(Method::GET, t, "/api/v1/me").send().await.unwrap();
    assert_eq!(res.status(), 200);
    // Portals and technical routes keep their own rules.
    let res = api
        .anonymous(Method::GET, t, "/health/live")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    assert!(rate_limit(&res).is_none());
}

#[tokio::test]
async fn a_made_up_credential_on_a_public_route_is_counted_per_address() {
    let db = TestDb::new().await;
    let api = start(&db, ApiLimits { address: 3, ..ROOMY }).await;
    let t = &db.tenant_a;
    // Any Authorization header or session cookie used to leave the address
    // uncounted, and public routes never check one (L17-US03).
    let register = |credential: (&'static str, &'static str)| {
        api.anonymous(Method::POST, t, "/api/oauth/register")
            .header(credential.0, credential.1)
            .header("x-forwarded-for", "192.0.2.90")
            .json(&json!({"client_name": "Flood", "redirect_uris": ["https://flood.example/cb"]}))
    };
    let mut statuses = Vec::new();
    for credential in [
        ("authorization", "Bearer made-up"),
        ("cookie", "mlbpp_session=made-up"),
        ("authorization", "Bearer made-up"),
        ("authorization", "Bearer made-up"),
    ] {
        statuses.push(register(credential).send().await.unwrap().status().as_u16());
    }
    assert_eq!(statuses, [201, 201, 201, 429]);
    // A signed-in member from the same address carries on.
    let res = api
        .request(Method::GET, t, "/api/v1/me")
        .header("x-forwarded-for", "192.0.2.90")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
}

#[tokio::test]
async fn an_oauth_application_is_limited_per_grant_across_its_access_tokens() {
    const REDIRECT: &str = "https://app.example/callback";
    const VERIFIER: &str = "a-pkce-verifier-of-the-test-client-long-enough-0123456789";
    let db = TestDb::new().await;
    let api = start(&db, ApiLimits { token: 3, ..ROOMY }).await;
    let t = &db.tenant_a;

    let res = api
        .request(Method::POST, t, "/api/v1/tenant/oauth-clients")
        .json(&json!({"name": "Test client", "redirectUris": [REDIRECT], "kind": "public"}))
        .send()
        .await
        .unwrap();
    let (status, created) = json(res).await;
    assert_eq!(status, 201, "{created}");
    let client_id = created["client"]["clientId"].as_str().unwrap().to_owned();
    let request = json!({
        "client_id": client_id, "redirect_uri": REDIRECT, "response_type": "code",
        "scope": "tickets:read", "state": "s",
        "code_challenge": URL_SAFE_NO_PAD.encode(Sha256::digest(VERIFIER.as_bytes())),
        "code_challenge_method": "S256",
    });
    let res = api
        .request(Method::POST, t, "/api/v1/oauth/authorization")
        .json(&json!({"request": request, "approve": true}))
        .send()
        .await
        .unwrap();
    let (_, answer) = json(res).await;
    let to = url::Url::parse(answer["redirectTo"].as_str().unwrap()).unwrap();
    let code = to
        .query_pairs()
        .find(|(n, _)| n == "code")
        .unwrap()
        .1
        .into_owned();
    let token_request = |params: Vec<(&'static str, String)>| {
        api.anonymous(Method::POST, t, "/api/oauth/token")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(
                url::form_urlencoded::Serializer::new(String::new())
                    .extend_pairs(params)
                    .finish(),
            )
    };
    let (status, tokens) = json(
        token_request(vec![
            ("grant_type", "authorization_code".to_owned()),
            ("client_id", client_id.clone()),
            ("code", code),
            ("redirect_uri", REDIRECT.to_owned()),
            ("code_verifier", VERIFIER.to_owned()),
        ])
        .send()
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, 200, "{tokens}");
    let access = tokens["access_token"].as_str().unwrap().to_owned();

    for _ in 0..2 {
        let res = with_token(&api, t, &access, "/api/v1/me").send().await.unwrap();
        assert_eq!(res.status(), 200);
    }
    // A refreshed access token of the same grant shares its counter.
    let (status, refreshed) = json(
        token_request(vec![
            ("grant_type", "refresh_token".to_owned()),
            ("client_id", client_id),
            (
                "refresh_token",
                tokens["refresh_token"].as_str().unwrap().to_owned(),
            ),
        ])
        .send()
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, 200, "{refreshed}");
    let renewed = refreshed["access_token"].as_str().unwrap();
    let res = with_token(&api, t, renewed, "/api/v1/me").send().await.unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(rate_limit(&res).map(|h| h.1), Some(0));
    let res = with_token(&api, t, renewed, "/api/v1/me").send().await.unwrap();
    assert_refused(res, 3).await;
}

#[tokio::test]
async fn tenant_admins_read_the_quotas_and_the_super_admin_alone_sets_them() {
    let db = TestDb::new().await;
    let limits = ApiLimits {
        token: 600,
        user: 1_200,
        address: 300,
        tenant: 6_000,
    };
    let api = start(&db, limits).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);

    let (status, quotas) = json(
        api.request(Method::GET, b, "/api/v1/tenant/quotas")
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, 200, "{quotas}");
    assert_eq!(
        quotas,
        json!({
            "api": {
                "tenantPerMinute": 6000, "tenantSource": "default",
                "tokenPerMinute": 600, "userPerMinute": 1200, "addressPerMinute": 300
            },
            "storage": {"quotaBytes": null, "usedBytes": 0}
        })
    );

    // Tenant B's admin cannot set them: only the platform super admin can.
    let item = format!("/api/v1/platform/tenants/{}", b.id);
    let (status, _) = json(api.request(Method::GET, b, &item).send().await.unwrap()).await;
    assert_eq!(status, 403);
    db.make_platform_admin(api.session(a).member.account_id).await;
    let (status, tenant) = json(api.request(Method::GET, a, &item).send().await.unwrap()).await;
    assert_eq!(status, 200, "{tenant}");
    let settings = json!({
        "name": tenant["name"], "defaultLocale": tenant["defaultLocale"],
        "timeZone": tenant["timeZone"],
        "defaultCapacityMinutes": tenant["defaultCapacityMinutes"],
        "overloadTolerancePercent": tenant["overloadTolerancePercent"],
        "overloadMode": tenant["overloadMode"],
        "storageQuotaBytes": 5_368_709_120_i64, "apiRateLimitPerMinute": 900
    });
    let res = api
        .request(Method::PUT, a, &item)
        .header("if-match", "*")
        .json(&settings)
        .send()
        .await
        .unwrap();
    let (status, body) = json(res).await;
    assert_eq!(status, 200, "{body}");

    let (_, quotas) = json(
        api.request(Method::GET, b, "/api/v1/tenant/quotas")
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(quotas["api"]["tenantPerMinute"], 900);
    assert_eq!(quotas["api"]["tenantSource"], "tenant");
    assert_eq!(quotas["storage"]["quotaBytes"], 5_368_709_120_i64);

    // A member who is not a tenant admin may not read them.
    let member = db.add_member(b, TenantRole::Member).await;
    let session = infra::sessions::SessionStore::new(
        api.valkey.clone(),
        api.key_prefix.clone(),
        infra::sessions::SessionLifetime {
            idle: common::session_settings().idle,
            max_age: common::session_settings().max_age,
        },
    )
    .create(member.account_id, b.id)
    .await
    .unwrap();
    let res = api
        .anonymous(Method::GET, b, "/api/v1/tenant/quotas")
        .header("cookie", format!("mlbpp_session={}", session.token))
        .send()
        .await
        .unwrap();
    let (status, body) = json(res).await;
    assert_eq!((status, body["code"].clone()), (403, Value::from("forbidden")));

    // A token needs the admin scope.
    let reader = token(&api, b, &["tickets:read"]).await;
    let (status, body) = json(
        with_token(&api, b, &reader, "/api/v1/tenant/quotas")
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(
        (status, body["code"].clone()),
        (403, Value::from("insufficient_scope"))
    );
    let admin = token(&api, b, &["admin"]).await;
    let res = with_token(&api, b, &admin, "/api/v1/tenant/quotas")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
}
