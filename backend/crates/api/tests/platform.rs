//! Integration tests of the platform endpoints (L02-US01) on real
//! PostgreSQL and Valkey: tenant creation, search, settings and quotas,
//! deletion with its background purge, invitation of a first admin, lookup
//! of an account by its email (L18-US04), and access for platform super admins only.

#![allow(clippy::unwrap_used)]

mod common;
mod emails;

use common::{TestApi, json, multi, set_cookie, start};
use domain::tenancy::Tenancy;
use emails::{emailed_token, run_jobs};
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

const PATH: &str = "/api/v1/platform/tenants";
const LOOKUP: &str = "/api/v1/platform/accounts/lookup";

/// The API, with the signed-in administrator of tenant alpha made platform
/// super admin (the one of beta stays a mere tenant admin).
async fn start_as_super_admin(db: &TestDb, tenancy: Tenancy) -> TestApi {
    let api = start(db, tenancy).await;
    db.make_platform_admin(api.session(&db.tenant_a).member.account_id)
        .await;
    api
}

fn acme() -> Value {
    json!({"slug": "acme", "name": "Acme Industrie", "defaultLocale": "en", "timeZone": "America/New_York"})
}

async fn send(
    api: &TestApi,
    tenant: &SeedTenant,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (u16, Value) {
    let mut request = api.request(method, tenant, path);
    if let Some(body) = body {
        request = request.json(&body);
    }
    json(request.send().await.unwrap()).await
}

async fn create(api: &TestApi, db: &TestDb, body: Value) -> (u16, Value) {
    send(api, &db.tenant_a, Method::POST, PATH, Some(body)).await
}

fn assert_problem(status: u16, body: &Value, expected_status: u16, code: &str) {
    assert_eq!(status, expected_status, "{body}");
    assert_eq!(body["code"], code, "{body}");
}

/// Status of `GET /api/v1/tenant` on the host of `slug`.
async fn resolves(api: &TestApi, slug: &str) -> u16 {
    api.client
        .get(format!("{}/api/v1/tenant", api.base))
        .header("host", format!("{slug}.example.test"))
        .send()
        .await
        .unwrap()
        .status()
        .as_u16()
}

#[tokio::test]
async fn a_super_admin_creates_a_tenant_reachable_at_its_subdomain() {
    let db = TestDb::new().await;
    let api = start_as_super_admin(&db, multi()).await;
    assert_eq!(resolves(&api, "acme").await, 404);

    let res = api
        .request(Method::POST, &db.tenant_a, PATH)
        .json(&json!({
            "slug": "acme", "name": "Acme Industrie", "defaultLocale": "en", "timeZone": "America/New_York",
            "defaultCapacityMinutes": [480, 480, 480, 480, 240, 0, 0],
            "overloadTolerancePercent": 10, "overloadMode": "warning"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 201);
    assert_eq!(res.headers()["etag"], "\"1\"");
    let location = res.headers()["location"].to_str().unwrap().to_owned();
    let (_, tenant) = json(res).await;
    assert_eq!(location, format!("{PATH}/{}", tenant["id"].as_str().unwrap()));
    assert_eq!(tenant["slug"], "acme");
    assert_eq!(tenant["url"], "https://acme.example.test");
    assert_eq!(tenant["defaultLocale"], "en");
    assert_eq!(tenant["timeZone"], "America/New_York");
    assert_eq!(
        tenant["defaultCapacityMinutes"],
        json!([480, 480, 480, 480, 240, 0, 0])
    );
    assert_eq!(tenant["overloadTolerancePercent"], 10);
    assert_eq!(tenant["overloadMode"], "warning");
    assert_eq!(tenant["storageQuotaBytes"], Value::Null);
    assert_eq!(tenant["status"], "active");

    assert_eq!(resolves(&api, "acme").await, 200, "reachable at acme.<domain>");
    let (status, current) = json(
        api.client
            .get(format!("{}/api/v1/tenant", api.base))
            .header("host", "acme.example.test")
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!((status, current["name"].as_str()), (200, Some("Acme Industrie")));
    assert_eq!(current["timeZone"], "America/New_York");
}

#[tokio::test]
async fn new_tenants_get_the_specified_defaults() {
    let db = TestDb::new().await;
    let api = start_as_super_admin(&db, multi()).await;
    let (status, tenant) = create(
        &api,
        &db,
        json!({"slug": "acme", "name": "Acme", "defaultLocale": "fr", "timeZone": "Europe/Paris"}),
    )
    .await;
    assert_eq!(status, 201, "{tenant}");
    assert_eq!(
        tenant["defaultCapacityMinutes"],
        json!([420, 420, 420, 420, 420, 0, 0])
    );
    assert_eq!(tenant["overloadTolerancePercent"], 0);
    assert_eq!(tenant["overloadMode"], "blocking");
    assert_eq!(tenant["apiRateLimitPerMinute"], Value::Null);
}

#[tokio::test]
async fn invalid_settings_are_reported_field_by_field() {
    let db = TestDb::new().await;
    let api = start_as_super_admin(&db, multi()).await;
    let (status, body) = create(
        &api,
        &db,
        json!({
            "slug": "Acme Corp", "name": "", "defaultLocale": "de", "timeZone": "Mars/Olympus_Mons",
            "defaultCapacityMinutes": [420, 420, 1500, 420, 420, 0, 0],
            "overloadTolerancePercent": 150, "overloadMode": "lenient",
            "storageQuotaBytes": 0, "apiRateLimitPerMinute": -5
        }),
    )
    .await;
    assert_problem(status, &body, 400, "validation_failed");
    let mut errors: Vec<String> = body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| format!("{}:{}", e["field"].as_str().unwrap(), e["code"].as_str().unwrap()))
        .collect();
    errors.sort();
    assert_eq!(
        errors,
        [
            "apiRateLimitPerMinute:out_of_range",
            "defaultCapacityMinutes.2:out_of_range",
            "defaultLocale:unsupported_locale",
            "name:required",
            "overloadMode:format",
            "overloadTolerancePercent:out_of_range",
            "slug:format",
            "storageQuotaBytes:out_of_range",
            "timeZone:unknown_time_zone",
        ]
    );

    let (status, body) = create(
        &api,
        &db,
        json!({"slug": "beta", "name": "B", "defaultLocale": "fr", "timeZone": "UTC"}),
    )
    .await;
    assert_problem(status, &body, 409, "tenant.slug_taken");
    assert_eq!(body["errors"][0], json!({"field": "slug", "code": "taken"}));

    let (status, body) = create(
        &api,
        &db,
        json!({"slug": "acme", "name": "A", "defaultLocale": "fr", "timeZone": "UTC", "colour": "red"}),
    )
    .await;
    assert_problem(status, &body, 400, "invalid_json");
}

#[tokio::test]
async fn creation_is_idempotent_with_a_key() {
    let db = TestDb::new().await;
    let api = start_as_super_admin(&db, multi()).await;
    let post = || {
        api.request(Method::POST, &db.tenant_a, PATH)
            .header("idempotency-key", "create-acme")
            .json(&acme())
    };
    let first = post().send().await.unwrap();
    assert_eq!(first.status(), 201);
    let (_, created) = json(first).await;
    let replay = post().send().await.unwrap();
    assert_eq!(replay.status(), 201);
    assert_eq!(replay.headers()["idempotent-replayed"], "true");
    let (_, replayed) = json(replay).await;
    assert_eq!(replayed["id"], created["id"]);
}

#[tokio::test]
async fn single_tenant_mode_only_creates_its_default_tenant() {
    let db = TestDb::new().await;
    let api = start_as_super_admin(
        &db,
        Tenancy::Single {
            default_slug: "alpha".to_owned(),
        },
    )
    .await;
    let (status, body) = create(&api, &db, acme()).await;
    assert_problem(status, &body, 400, "validation_failed");
    assert_eq!(
        body["errors"][0],
        json!({"field": "slug", "code": "not_default_slug"})
    );
}

#[tokio::test]
async fn settings_and_quotas_are_updated_with_if_match() {
    let db = TestDb::new().await;
    let api = start_as_super_admin(&db, multi()).await;
    let (_, tenant) = create(&api, &db, acme()).await;
    let item = format!("{PATH}/{}", tenant["id"].as_str().unwrap());
    let settings = json!({
        "name": "Acme Industrie SA", "defaultLocale": "fr", "timeZone": "Europe/Paris",
        "defaultCapacityMinutes": [420, 420, 420, 420, 210, 0, 0],
        "overloadTolerancePercent": 5, "overloadMode": "blocking",
        "storageQuotaBytes": 10_737_418_240_i64, "apiRateLimitPerMinute": 600
    });

    let missing = api
        .request(Method::PUT, &db.tenant_a, &item)
        .json(&settings)
        .send()
        .await
        .unwrap();
    let (status, body) = json(missing).await;
    assert_problem(status, &body, 428, "precondition_required");

    let res = api
        .request(Method::PUT, &db.tenant_a, &item)
        .header("if-match", "\"1\"")
        .json(&settings)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(res.headers()["etag"], "\"2\"");
    let (_, updated) = json(res).await;
    assert_eq!(updated["name"], "Acme Industrie SA");
    assert_eq!(updated["storageQuotaBytes"], 10_737_418_240_i64);
    assert_eq!(updated["apiRateLimitPerMinute"], 600);
    assert_eq!(updated["slug"], "acme", "the slug never changes");

    // Exposed to the services that enforce them.
    let mut conn = db.app_pool.acquire().await.unwrap();
    let quotas = infra::db::resolve_tenant(&mut conn, "acme")
        .await
        .unwrap()
        .unwrap()
        .quotas;
    assert_eq!(quotas.storage_bytes, Some(10_737_418_240));
    assert_eq!(quotas.api_requests_per_minute, Some(600));

    let stale = api
        .request(Method::PUT, &db.tenant_a, &item)
        .header("if-match", "\"1\"")
        .json(&settings)
        .send()
        .await
        .unwrap();
    let (status, body) = json(stale).await;
    assert_problem(status, &body, 412, "precondition_failed");

    let (status, read) = send(&api, &db.tenant_a, Method::GET, &item, None).await;
    assert_eq!((status, read["version"].as_i64()), (200, Some(2)));
    let (status, page) = send(&api, &db.tenant_a, Method::GET, &format!("{PATH}?limit=2"), None).await;
    assert_eq!(status, 200);
    assert_eq!(page["items"].as_array().unwrap().len(), 2);
    assert!(page["nextCursor"].is_string());
}

#[tokio::test]
async fn deleting_a_tenant_needs_its_slug_and_purges_it_in_the_background() {
    let db = TestDb::new().await;
    let api = start_as_super_admin(&db, multi()).await;
    let beta = format!("{PATH}/{}", db.tenant_b.id);
    let delete = |confirm: &str, if_match: &str| {
        api.request(Method::DELETE, &db.tenant_a, &format!("{beta}?confirm={confirm}"))
            .header("if-match", if_match.to_owned())
    };

    let (status, body) = json(delete("bta", "\"1\"").send().await.unwrap()).await;
    assert_problem(status, &body, 400, "tenant.confirmation_mismatch");
    let current = api
        .request(
            Method::DELETE,
            &db.tenant_a,
            &format!("{PATH}/{}?confirm=alpha", db.tenant_a.id),
        )
        .header("if-match", "*");
    let (status, body) = json(current.send().await.unwrap()).await;
    assert_problem(status, &body, 409, "tenant.delete_current");
    assert_eq!(resolves(&api, "beta").await, 200);

    let (status, body) = json(delete("beta", "\"1\"").send().await.unwrap()).await;
    assert_eq!(status, 202, "{body}");
    assert_eq!(body["status"], "deleting");
    assert_eq!(
        resolves(&api, "beta").await,
        404,
        "the subdomain no longer resolves"
    );
    // The members of beta are out at once, sessions included.
    let beta_session = api.request(Method::GET, &db.tenant_b, "/api/v1/auth/session");
    assert_eq!(beta_session.send().await.unwrap().status(), 404);
    let (status, _) = json(delete("beta", "*").send().await.unwrap()).await;
    assert_eq!(status, 404, "already being deleted");

    // The worker purges it.
    let mailer = infra::email::Mailer::new(
        &infra::config::Secret::new(testkit::smtp_url()),
        "Planner <noreply@example.org>",
    )
    .unwrap();
    let runner = worker::jobs::JobRunner::new(db.app_pool.clone());
    let jobs = worker::jobs::Jobs {
        mailer,
        exports: infra::exports::ExportStore::new(api.valkey.clone(), api.key_prefix.clone()),
        storage: None,
        clamav: None,
        public_url: None,
        events: None,
        automation_runs_per_hour: domain::automation::DEFAULT_RUNS_PER_HOUR,
    };
    while runner.next_batch(&jobs).await == worker::Batch::Processed {}
    let (status, _) = send(&api, &db.tenant_a, Method::GET, &beta, None).await;
    assert_eq!(status, 404, "nothing left of it");
    let left: i64 = infra::sqlx::query_scalar("SELECT count(*) FROM tenant WHERE id = $1")
        .bind(db.tenant_b.id)
        .fetch_one(&db.owner_pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn tenants_are_searched_by_name_or_slug_page_by_page() {
    let db = TestDb::new().await;
    let api = start_as_super_admin(&db, multi()).await;
    for (slug, name) in [
        ("acme", "Acme Industrie"),
        ("north", "ACME Nord"),
        ("odd", "100% _sure_"),
    ] {
        let mut body = acme();
        body["slug"] = json!(slug);
        body["name"] = json!(name);
        let (status, created) = create(&api, &db, body).await;
        assert_eq!(status, 201, "{created}");
    }
    let search = async |query: &str| {
        let (status, page) = send(&api, &db.tenant_a, Method::GET, &format!("{PATH}?{query}"), None).await;
        assert_eq!(status, 200, "{page}");
        let slugs: Vec<String> = page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["slug"].as_str().unwrap().to_owned())
            .collect();
        (slugs, page["nextCursor"].as_str().map(str::to_owned))
    };
    assert_eq!(search("q=Acme").await.0, ["acme", "north"]);
    assert_eq!(search("q=%20NORTH%20").await.0, ["north"], "by slug, trimmed");
    assert_eq!(search("q=%25").await.0, ["odd"], "not a pattern");
    assert_eq!(search("q=_sure").await.0, ["odd"]);
    assert!(search("q=nobody").await.0.is_empty());
    assert_eq!(search("q=").await.0.len(), 5, "all of them");

    let (first, next) = search("q=acme&limit=1").await;
    assert_eq!(first, ["acme"]);
    let (second, end) = search(&format!("q=acme&limit=1&cursor={}", next.unwrap())).await;
    assert_eq!((second.as_slice(), end), (&["north".to_owned()][..], None));

    let long = "x".repeat(201);
    let (status, problem) = send(&api, &db.tenant_a, Method::GET, &format!("{PATH}?q={long}"), None).await;
    assert_problem(status, &problem, 400, "validation_failed");
}

#[tokio::test]
async fn an_account_is_looked_up_by_its_email_with_its_tenants() {
    let db = TestDb::new().await;
    let api = start_as_super_admin(&db, multi()).await;
    let look_up = async |email: &str| {
        send(
            &api,
            &db.tenant_a,
            Method::POST,
            LOOKUP,
            Some(json!({"email": email})),
        )
        .await
    };

    // The admin of beta, its only one.
    let beta = &api.session(&db.tenant_b).member;
    let (status, account) = look_up(&format!(" {} ", beta.email.to_uppercase())).await;
    assert_eq!(status, 200, "{account}");
    assert_eq!(account["id"], json!(beta.account_id));
    assert!(account["displayName"].is_string());
    assert_eq!(account["platformAdmin"], false);
    assert_eq!(
        account["tenants"],
        json!([{
            "id": db.tenant_b.id, "slug": db.tenant_b.slug, "name": account["tenants"][0]["name"],
            "accountType": "internal", "tenantRole": "tenant_admin", "lastAdmin": true
        }])
    );

    let (_, own) = look_up(&api.session(&db.tenant_a).member.email).await;
    assert_eq!(own["platformAdmin"], true, "{own}");

    let (status, problem) = look_up("nobody@example.test").await;
    assert_problem(status, &problem, 404, "not_found");
    let (status, problem) = look_up("beta").await;
    assert_problem(status, &problem, 400, "validation_failed");
    assert_eq!(problem["errors"][0]["field"], "email");

    // Erased: no longer found.
    let (status, created) = create(&api, &db, acme()).await;
    assert_eq!(status, 201, "{created}");
    infra::sqlx::query("DELETE FROM membership WHERE account_id = $1")
        .bind(beta.account_id)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    assert_eq!(look_up(&beta.email).await.1["tenants"], json!([]));
    let erasure = format!("/api/v1/platform/accounts/{}/erasure", beta.account_id);
    let (status, _) = send(&api, &db.tenant_a, Method::POST, &erasure, Some(json!({}))).await;
    assert_eq!(status, 204);
    assert_eq!(look_up(&beta.email).await.0, 404);
}

/// The tenant `body` describes, just created, as the helpers want it.
async fn created(api: &TestApi, db: &TestDb, body: Value) -> SeedTenant {
    let (status, tenant) = create(api, db, body).await;
    assert_eq!(status, 201, "{tenant}");
    SeedTenant {
        id: tenant["id"].as_str().unwrap().parse().unwrap(),
        slug: tenant["slug"].as_str().unwrap().to_owned(),
        name: tenant["name"].as_str().unwrap().to_owned(),
    }
}

async fn first_admin(api: &TestApi, db: &TestDb, tenant: &SeedTenant, email: Option<&str>) -> (u16, Value) {
    let path = format!("{PATH}/{}/first-admin", tenant.id);
    let method = if email.is_some() {
        Method::POST
    } else {
        Method::GET
    };
    send(
        api,
        &db.tenant_a,
        method,
        &path,
        email.map(|e| json!({"email": e})),
    )
    .await
}

async fn accept(api: &TestApi, tenant: &SeedTenant, body: Value) -> reqwest::Response {
    api.anonymous(Method::POST, tenant, "/api/v1/auth/invitation/accept")
        .json(&body)
        .send()
        .await
        .unwrap()
}

/// A unique email.
fn unique(name: &str) -> String {
    format!("{name}-{}@acme.example", infra::uuid::Uuid::now_v7().simple())
}

#[tokio::test]
async fn a_super_admin_invites_the_first_admin_of_a_new_tenant_until_it_has_one() {
    let db = TestDb::new().await;
    let api = start_as_super_admin(&db, multi()).await;
    let acme = created(&api, &db, acme()).await;
    let (status, first) = first_admin(&api, &db, &acme, None).await;
    assert_eq!(
        (status, first),
        (200, json!({"hasAdmin": false, "invitation": null}))
    );

    let (status, problem) = first_admin(&api, &db, &acme, Some("lucas")).await;
    assert_problem(status, &problem, 400, "validation_failed");
    assert_eq!(problem["errors"][0]["field"], "email");

    // A typo, then the right address: the first link stops working.
    let (wrong, right) = (unique("lucsa"), unique("lucas"));
    let (status, first) = first_admin(&api, &db, &acme, Some(&wrong)).await;
    assert_eq!(status, 200, "{first}");
    run_jobs(&db).await;
    let (dead, _) = emailed_token(&acme, &wrong).await;
    let (status, first) = first_admin(&api, &db, &acme, Some(&format!(" {} ", right.to_uppercase()))).await;
    assert_eq!(status, 200, "{first}");
    assert_eq!(first["invitation"]["email"], json!(right));
    assert_eq!(first["invitation"]["status"], "pending");
    assert_eq!(first_admin(&api, &db, &acme, None).await.1, first);
    run_jobs(&db).await;
    let (token, email) = emailed_token(&acme, &right).await;
    assert!(email.text.contains("Acme Industrie"), "{}", email.text);

    let person = |token: &str| json!({"token": token, "displayName": "Lucas Bernard", "password": "a long enough password"});
    let (status, problem) = json(accept(&api, &acme, person(&dead)).await).await;
    assert_problem(status, &problem, 400, "invitation.invalid");

    // Accepted on the new tenant's address: its admin, signed in.
    let accepted = accept(&api, &acme, person(&token)).await;
    assert_eq!(accepted.status(), 200);
    let cookie = set_cookie(&accepted, "mlbpp_session").unwrap();
    let members = api
        .anonymous(Method::GET, &acme, "/api/v1/tenant/members")
        .header("cookie", format!("mlbpp_session={cookie}"))
        .send()
        .await
        .unwrap();
    let (status, members) = json(members).await;
    assert_eq!(status, 200, "{members}");
    assert_eq!(members["items"].as_array().unwrap().len(), 1);
    assert_eq!(members["items"][0]["email"], json!(right));
    assert_eq!(members["items"][0]["tenantRole"], "tenant_admin");

    // From now on its admins manage its members.
    let (_, first) = first_admin(&api, &db, &acme, None).await;
    assert_eq!(first, json!({"hasAdmin": true, "invitation": null}));
    let (status, problem) = first_admin(&api, &db, &acme, Some(&unique("other"))).await;
    assert_problem(status, &problem, 409, "tenant.has_admin");
}

#[tokio::test]
async fn an_expired_invitation_of_a_first_admin_is_sent_again_and_an_existing_account_joins() {
    let db = TestDb::new().await;
    let api = start_as_super_admin(&db, multi()).await;
    let acme = created(&api, &db, acme()).await;
    let beta = api.session(&db.tenant_b).member.clone();
    let (status, _) = first_admin(&api, &db, &acme, Some(&beta.email)).await;
    assert_eq!(status, 200);
    infra::sqlx::query("UPDATE invitation SET expires_at = now() - interval '1 minute' WHERE tenant_id = $1")
        .bind(acme.id)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    let (_, first) = first_admin(&api, &db, &acme, None).await;
    assert_eq!(first["invitation"]["status"], "expired", "{first}");

    let (status, first) = first_admin(&api, &db, &acme, Some(&beta.email)).await;
    assert_eq!((status, &first["invitation"]["status"]), (200, &json!("pending")));
    run_jobs(&db).await;
    let (token, _) = emailed_token(&acme, &beta.email).await;
    assert_eq!(accept(&api, &acme, json!({"token": token})).await.status(), 200);
    assert_eq!(first_admin(&api, &db, &acme, None).await.1["hasAdmin"], true);
}

#[tokio::test]
async fn a_first_admin_is_invited_to_a_live_tenant_without_admin_only() {
    let db = TestDb::new().await;
    let api = start_as_super_admin(&db, multi()).await;

    // Beta has an admin: the platform opens no door to its data.
    let (status, problem) = first_admin(&api, &db, &db.tenant_b, Some(&unique("x"))).await;
    assert_problem(status, &problem, 409, "tenant.has_admin");

    // Left without admin, with a member: they are not invited, someone else is.
    let member = db
        .add_member(&db.tenant_b, infra::accounts::TenantRole::Member)
        .await;
    infra::sqlx::query("DELETE FROM membership WHERE tenant_id = $1 AND tenant_role = 'tenant_admin'")
        .bind(db.tenant_b.id)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    let (status, problem) = first_admin(&api, &db, &db.tenant_b, Some(&member.email)).await;
    assert_problem(status, &problem, 409, "invitation.already_member");
    assert_eq!(
        first_admin(&api, &db, &db.tenant_b, Some(&unique("x"))).await.0,
        200
    );

    // Unknown, or being deleted.
    let unknown = SeedTenant {
        id: infra::uuid::Uuid::now_v7(),
        slug: "unknown".to_owned(),
        name: "Unknown".to_owned(),
    };
    infra::sqlx::query("UPDATE tenant SET status = 'deleting' WHERE id = $1")
        .bind(db.tenant_b.id)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    for tenant in [&unknown, &db.tenant_b] {
        for email in [None, Some("x@acme.example")] {
            let (status, problem) = first_admin(&api, &db, tenant, email).await;
            assert_problem(status, &problem, 404, "not_found");
        }
    }
}

#[tokio::test]
async fn the_session_tells_who_administers_the_platform() {
    let db = TestDb::new().await;
    let api = start_as_super_admin(&db, multi()).await;
    for (tenant, expected) in [(&db.tenant_a, true), (&db.tenant_b, false)] {
        let (status, session) = send(&api, tenant, Method::GET, "/api/v1/auth/session", None).await;
        assert_eq!((status, &session["platformAdmin"]), (200, &json!(expected)));
    }
}

#[tokio::test]
async fn only_platform_super_admins_reach_tenant_management() {
    let db = TestDb::new().await;
    let api = start_as_super_admin(&db, multi()).await;
    // The administrator of beta is a tenant admin, not a platform super admin.
    let alpha = format!("{PATH}/{}", db.tenant_a.id);
    for (method, path, body) in [
        (Method::GET, PATH.to_owned(), None),
        (Method::POST, PATH.to_owned(), Some(acme())),
        (Method::GET, alpha.clone(), None),
        (
            Method::PUT,
            alpha.clone(),
            Some(json!({"name": "x", "defaultLocale": "fr", "timeZone": "UTC"})),
        ),
        (Method::DELETE, format!("{alpha}?confirm=alpha"), None),
        (Method::GET, format!("{alpha}/first-admin"), None),
        (
            Method::POST,
            format!("{alpha}/first-admin"),
            Some(json!({"email": "intruder@example.test"})),
        ),
        (
            Method::POST,
            LOOKUP.to_owned(),
            Some(json!({"email": api.session(&db.tenant_a).member.email})),
        ),
    ] {
        let mut request = api
            .request(method.clone(), &db.tenant_b, &path)
            .header("if-match", "*");
        if let Some(body) = body {
            request = request.json(&body);
        }
        let (status, problem) = json(request.send().await.unwrap()).await;
        assert_problem(status, &problem, 403, "forbidden");
        let anonymous = api.anonymous(method, &db.tenant_b, &path).send().await.unwrap();
        assert_eq!(anonymous.status(), 401, "{path}");
    }
    let tenants: i64 = infra::sqlx::query_scalar("SELECT count(*) FROM tenant")
        .fetch_one(&db.owner_pool)
        .await
        .unwrap();
    assert_eq!(tenants, 2, "nothing was created");

    // A super admin still needs the CSRF token.
    let session = api.session(&db.tenant_a);
    let res = api
        .anonymous(Method::POST, &db.tenant_a, PATH)
        .header("cookie", format!("mlbpp_session={}", session.token))
        .json(&acme())
        .send()
        .await
        .unwrap();
    let (status, problem) = json(res).await;
    assert_problem(status, &problem, 403, "csrf.invalid");
}
