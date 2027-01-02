//! Integration tests of the appearance and quotas of request portals
//! (L13-US07) on real PostgreSQL, Valkey, S3 storage (SeaweedFS), ClamAV
//! and the job queue: a tenant admin sets the brand color, welcome headline
//! and logo of a portal; the logo goes straight to the storage, is scanned
//! and drawn again by the worker before it can be shown; every visitor
//! reads the appearance of a published portal; a portal's traffic counts
//! apart from the application's, per portal and per tenant, with
//! `RateLimit-*` headers and 429 beyond. Other tenants and members kept out.

#![allow(clippy::unwrap_used)]

mod common;

use common::{TestApi, json, multi};
use domain::portal_branding::QuotaDefaults;
use infra::accounts::TenantRole;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
    json(request.send().await.unwrap()).await
}

fn assert_problem(status: u16, body: &Value, expected_status: u16, code: &str) {
    assert_eq!(status, expected_status, "{body}");
    assert_eq!(body["code"], code, "{body}");
}

fn admin(api: &TestApi, tenant: &SeedTenant, method: Method, path: &str) -> reqwest::RequestBuilder {
    api.request(method, tenant, path).header("accept-language", "en")
}

/// A request without a session, that does not follow redirects.
fn visitor(api: &TestApi, tenant: &SeedTenant, path: &str) -> reqwest::RequestBuilder {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
        .get(format!("{}{path}", api.base))
        .header("host", format!("{}.example.test", tenant.slug))
}

/// A request of the tenant admin that does not follow redirects.
fn admin_no_redirect(api: &TestApi, tenant: &SeedTenant, path: &str) -> reqwest::RequestBuilder {
    let session = api.session(tenant);
    visitor(api, tenant, path).header("cookie", format!("mlbpp_session={}", session.token))
}

/// Sends the relative presigned `url` to the storage, with the Host the
/// browser of `tenant` sends.
fn to_storage(tenant: &SeedTenant, method: Method, url: &str) -> reqwest::RequestBuilder {
    let endpoint = std::env::var("TEST_S3_ENDPOINT").unwrap_or_else(|_| "http://127.0.0.1:58333".to_owned());
    reqwest::Client::new()
        .request(method, format!("{endpoint}{url}"))
        .header("host", format!("{}.example.test", tenant.slug))
}

/// Runs the queued jobs (scans, removals) as the worker does.
async fn run_jobs(api: &TestApi, db: &TestDb) {
    let jobs = worker::jobs::Jobs {
        mailer: infra::email::Mailer::new(
            &infra::config::Secret::new(testkit::smtp_url()),
            "Planner <noreply@example.org>",
        )
        .unwrap(),
        exports: infra::exports::ExportStore::new(api.valkey.clone(), api.key_prefix.clone()),
        storage: Some(testkit::storage().await),
        clamav: Some(testkit::clamav_addr()),
        public_url: None,
        events: None,
        automation_runs_per_hour: domain::automation::DEFAULT_RUNS_PER_HOUR,
    };
    let runner = worker::jobs::JobRunner::new(db.app_pool.clone());
    while runner.next_batch(&jobs).await == worker::Batch::Processed {}
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let image = image::RgbaImage::from_fn(width, height, |x, _| {
        image::Rgba([u8::try_from(x % 256).unwrap(), 110, 79, 255])
    });
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    bytes
}

/// A project and an unpublished public portal on it at `slug`: the
/// portal's id.
async fn portal(api: &TestApi, tenant: &SeedTenant, slug: &str, key: &str) -> String {
    let (status, node) = send(
        admin(api, tenant, Method::POST, "/api/v1/nodes")
            .json(&json!({"type": "project", "name": format!("Project {key}"), "key": key})),
    )
    .await;
    assert_eq!(status, 201, "{node}");
    let (status, portal) = send(admin(api, tenant, Method::POST, "/api/v1/portals").json(&json!({
        "name": "IT support",
        "slug": slug,
        "projectId": node["id"],
        "visibility": "public",
    })))
    .await;
    assert_eq!(status, 201, "{portal}");
    portal["id"].as_str().unwrap().to_owned()
}

async fn publish(api: &TestApi, tenant: &SeedTenant, id: &str, published: bool) {
    let (status, body) = send(
        admin(
            api,
            tenant,
            Method::PUT,
            &format!("/api/v1/portals/{id}/publication"),
        )
        .header("if-match", "*")
        .json(&json!({"published": published})),
    )
    .await;
    assert_eq!(status, 200, "{body}");
}

async fn set_appearance(api: &TestApi, tenant: &SeedTenant, id: &str, body: &Value) -> (u16, Value) {
    send(
        admin(
            api,
            tenant,
            Method::PUT,
            &format!("/api/v1/portals/{id}/appearance"),
        )
        .header("if-match", "*")
        .json(body),
    )
    .await
}

/// Announces `content` as a logo of `media_type`, uploads it and says so:
/// the logo.
async fn upload_logo(
    api: &TestApi,
    tenant: &SeedTenant,
    portal: &str,
    content: &[u8],
    media_type: &str,
) -> Value {
    let logos = format!("/api/v1/portals/{portal}/logos");
    let (status, announced) = send(
        admin(api, tenant, Method::POST, &logos)
            .json(&json!({"size": content.len(), "mediaType": media_type})),
    )
    .await;
    assert_eq!(status, 201, "{announced}");
    assert_eq!(announced["logo"]["status"], "pending");
    let id = announced["logo"]["id"].as_str().unwrap().to_owned();
    let (status, early) = send(admin(
        api,
        tenant,
        Method::POST,
        &format!("{logos}/{id}/uploaded"),
    ))
    .await;
    assert_problem(status, &early, 409, "attachment.not_uploaded");
    let put = to_storage(tenant, Method::PUT, announced["uploadUrl"].as_str().unwrap())
        .body(content.to_vec())
        .send()
        .await
        .unwrap();
    assert!(put.status().is_success(), "{}", put.status());
    let (status, uploaded) = send(admin(
        api,
        tenant,
        Method::POST,
        &format!("{logos}/{id}/uploaded"),
    ))
    .await;
    assert_eq!(status, 200, "{uploaded}");
    assert_eq!(uploaded["status"], "scanning");
    uploaded
}

/// The PNG behind the redirect `response`.
async fn image_behind(tenant: &SeedTenant, response: reqwest::Response) -> image::DynamicImage {
    assert_eq!(response.status(), 303);
    let location = response.headers()["location"].to_str().unwrap().to_owned();
    let image = to_storage(tenant, Method::GET, &location).send().await.unwrap();
    assert_eq!(image.status(), 200);
    assert_eq!(image.headers()["content-type"], "image/png");
    image::load_from_memory_with_format(&image.bytes().await.unwrap(), image::ImageFormat::Png).unwrap()
}

#[tokio::test]
async fn tenant_admins_set_the_appearance_every_visitor_of_the_portal_sees() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let id = portal(&api, a, "it-support", "SUP").await;
    let path = format!("/api/v1/portals/{id}");

    let (status, read) = send(admin(&api, a, Method::GET, &path)).await;
    assert_eq!(status, 200, "{read}");
    assert_eq!(read["brandColor"], Value::Null);
    assert_eq!(read["welcomeTranslations"], json!({}));
    assert_eq!(read["logo"], Value::Null);
    assert_eq!(read["rateLimitPerMinute"], Value::Null);
    assert_eq!(read["defaultRateLimitPerMinute"], 300);
    assert_eq!(read["tenantRateLimitPerMinute"], 1000);

    // Refusals: no If-Match, a wrong color and headlines, an unknown logo.
    let (status, body) = send(
        admin(&api, a, Method::PUT, &format!("{path}/appearance")).json(&json!({"brandColor": "#0b6e4f"})),
    )
    .await;
    assert_problem(status, &body, 428, "precondition_required");
    let (status, body) = set_appearance(
        &api,
        a,
        &id,
        &json!({"brandColor": "blue", "welcomeTranslations": {"de": "Hallo", "en": "x".repeat(121)}}),
    )
    .await;
    assert_problem(status, &body, 400, "validation_failed");
    let fields: Vec<(&str, &str)> = body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["field"].as_str().unwrap(), e["code"].as_str().unwrap()))
        .collect();
    assert_eq!(
        fields,
        vec![
            ("brandColor", "format"),
            ("welcomeTranslations.de", "unsupported_locale"),
            ("welcomeTranslations.en", "too_long"),
        ]
    );
    let (status, body) = set_appearance(&api, a, &id, &json!({"logoId": infra::id::new_id()})).await;
    assert_problem(status, &body, 400, "validation_failed");
    assert_eq!(body["errors"][0]["field"], "logoId");
    assert_eq!(body["errors"][0]["code"], "not_found");

    // Saved: the color in lower case, the headline on one line.
    let (status, saved) = set_appearance(
        &api,
        a,
        &id,
        &json!({
            "brandColor": "#0B6E4F",
            "welcomeTranslations": {"fr": "Comment pouvons-nous\nvous aider ?", "en": " How can we help? "}
        }),
    )
    .await;
    assert_eq!(status, 200, "{saved}");
    assert_eq!(saved["brandColor"], "#0b6e4f");
    assert_eq!(
        saved["welcomeTranslations"],
        json!({"fr": "Comment pouvons-nous vous aider ?", "en": "How can we help?"})
    );
    assert_eq!(saved["version"], read["version"].as_i64().unwrap() + 1);

    // Unpublished: its appearance shows to tenant admins only (preview).
    let branding = "/api/v1/portal/it-support/branding";
    let (status, body) = json(visitor(&api, a, branding).send().await.unwrap()).await;
    assert_problem(status, &body, 404, "not_found");
    let (status, preview) = send(admin(&api, a, Method::GET, branding)).await;
    assert_eq!(status, 200, "{preview}");
    assert_eq!(preview["brandColor"], "#0b6e4f");

    // Published: to everyone, whatever the visibility asks.
    publish(&api, a, &id, true).await;
    let (status, shown) = json(visitor(&api, a, branding).send().await.unwrap()).await;
    assert_eq!(status, 200, "{shown}");
    assert_eq!(
        shown,
        json!({"name": "IT support", "brandColor": "#0b6e4f", "logo": null})
    );
    let (status, body) = json(
        visitor(&api, a, "/api/v1/portal/it-support/logo")
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_problem(status, &body, 404, "not_found");
    let (status, site) = send(admin(&api, a, Method::GET, "/api/v1/portal/it-support")).await;
    assert_eq!(status, 200, "{site}");
    assert_eq!(site["welcomeTranslations"]["en"], "How can we help?");

    // Its own rate limit, among its settings.
    let settings = |limit: Value| {
        json!({"name": "IT support", "slug": "it-support", "projectId": read["project"]["id"],
               "visibility": "public", "rateLimitPerMinute": limit})
    };
    let (status, body) = send(
        admin(&api, a, Method::PUT, &path)
            .header("if-match", "*")
            .json(&settings(json!(0))),
    )
    .await;
    assert_problem(status, &body, 400, "validation_failed");
    assert_eq!(body["errors"][0]["field"], "rateLimitPerMinute");
    assert_eq!(body["errors"][0]["code"], "out_of_range");
    let (status, body) = send(
        admin(&api, a, Method::PUT, &path)
            .header("if-match", "*")
            .json(&settings(json!(50))),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["rateLimitPerMinute"], 50);
    assert_eq!(body["brandColor"], "#0b6e4f", "the appearance stays");
    let (status, body) = send(
        admin(&api, a, Method::PUT, &path)
            .header("if-match", "*")
            .json(&settings(Value::Null)),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["rateLimitPerMinute"], Value::Null);

    // Members who are not tenant admins, and other tenants, are kept out.
    let member = db.add_member(a, TenantRole::Member).await;
    let settings = common::session_settings();
    let session = infra::sessions::SessionStore::new(
        api.valkey.clone(),
        api.key_prefix.clone(),
        infra::sessions::SessionLifetime {
            idle: settings.idle,
            max_age: settings.max_age,
        },
    )
    .create(member.account_id, a.id)
    .await
    .unwrap();
    let (status, body) = send(
        api.anonymous(Method::PUT, a, &format!("{path}/appearance"))
            .header("cookie", format!("mlbpp_session={}", session.token))
            .header("x-csrf-token", &session.session.csrf_token)
            .header("if-match", "*")
            .json(&json!({})),
    )
    .await;
    assert_problem(status, &body, 403, "forbidden");
    let (status, body) = set_appearance(&api, b, &id, &json!({})).await;
    assert_problem(status, &body, 404, "not_found");
    let (status, body) = json(visitor(&api, b, branding).send().await.unwrap()).await;
    assert_problem(status, &body, 404, "not_found");
}

#[tokio::test]
async fn a_logo_is_scanned_and_drawn_again_before_the_portal_shows_it() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let id = portal(&api, a, "it-support", "SUP").await;
    let logos = format!("/api/v1/portals/{id}/logos");

    // Refused before upload: too large, not a PNG, JPEG or WebP image.
    for (body, field, code) in [
        (
            json!({"size": 3 * 1024 * 1024, "mediaType": "image/png"}),
            "size",
            "too_large",
        ),
        (json!({"size": 0, "mediaType": "image/png"}), "size", "empty"),
        (
            json!({"size": 100, "mediaType": "image/svg+xml"}),
            "mediaType",
            "unsupported",
        ),
    ] {
        let (status, refused) = send(admin(&api, a, Method::POST, &logos).json(&body)).await;
        assert_problem(status, &refused, 400, "validation_failed");
        assert_eq!(refused["errors"][0]["field"], field, "{refused}");
        assert_eq!(refused["errors"][0]["code"], code, "{refused}");
    }

    // Uploaded: not shown while it is being scanned.
    let logo = upload_logo(&api, a, &id, &png(960, 256), "image/png").await;
    let logo_id = logo["id"].as_str().unwrap().to_owned();
    let (status, body) = set_appearance(&api, a, &id, &json!({"logoId": logo_id})).await;
    assert_problem(status, &body, 409, "portal.logo_not_scanned");
    let (status, body) = json(
        admin_no_redirect(&api, a, &format!("{logos}/{logo_id}/content"))
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_problem(status, &body, 409, "portal.logo_not_scanned");

    // Scanned and drawn again to fit the header.
    run_jobs(&api, &db).await;
    let (status, clean) = send(admin(&api, a, Method::GET, &format!("{logos}/{logo_id}"))).await;
    assert_eq!(status, 200, "{clean}");
    assert_eq!(
        clean,
        json!({"id": logo_id, "status": "clean", "width": 480, "height": 128})
    );
    let drawn = image_behind(
        a,
        admin_no_redirect(&api, a, &format!("{logos}/{logo_id}/content"))
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!((drawn.width(), drawn.height()), (480, 128));

    // Shown on the published portal, to everyone.
    let (status, saved) =
        set_appearance(&api, a, &id, &json!({"logoId": logo_id, "brandColor": "#7b4fa0"})).await;
    assert_eq!(status, 200, "{saved}");
    assert_eq!(saved["logo"], json!({"id": logo_id, "width": 480, "height": 128}));
    publish(&api, a, &id, true).await;
    let (status, branding) = json(
        visitor(&api, a, "/api/v1/portal/it-support/branding")
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, 200, "{branding}");
    let url = format!("/api/v1/portal/it-support/logo?v={logo_id}");
    assert_eq!(branding["logo"], json!({"url": url, "width": 480, "height": 128}));
    let response = visitor(&api, a, &url).send().await.unwrap();
    assert_eq!(response.headers()["cache-control"], "private, max-age=300");
    let shown = image_behind(a, response).await;
    assert_eq!((shown.width(), shown.height()), (480, 128));

    // The test virus, even announced as a PNG, never shows.
    let virus = upload_logo(&api, a, &id, &testkit::eicar(), "image/png").await;
    run_jobs(&api, &db).await;
    let virus_id = virus["id"].as_str().unwrap();
    let (_, infected) = send(admin(&api, a, Method::GET, &format!("{logos}/{virus_id}"))).await;
    assert_eq!(infected["status"], "infected");
    let (status, body) = set_appearance(&api, a, &id, &json!({"logoId": virus_id})).await;
    assert_problem(status, &body, 400, "validation_failed");
    assert_eq!(body["errors"][0]["field"], "logoId");

    // Other tenants do not reach the logos.
    for path in [format!("{logos}/{logo_id}"), format!("{logos}/{logo_id}/content")] {
        let (status, body) = json(admin_no_redirect(&api, b, &path).send().await.unwrap()).await;
        assert_problem(status, &body, 404, "not_found");
    }
    let (status, body) =
        send(admin(&api, b, Method::POST, &logos).json(&json!({"size": 10, "mediaType": "image/png"}))).await;
    assert_problem(status, &body, 404, "not_found");

    // A deleted portal takes its logos out of the storage.
    let objects = || async {
        testkit::storage()
            .await
            .keys(&format!("{}/portal-logos/", a.id))
            .await
            .unwrap()
            .len()
    };
    assert!(objects().await > 0);
    publish(&api, a, &id, false).await;
    let deleted = admin(&api, a, Method::DELETE, &format!("/api/v1/portals/{id}"))
        .header("if-match", "*")
        .send()
        .await
        .unwrap();
    assert_eq!(deleted.status(), 204);
    run_jobs(&api, &db).await;
    assert_eq!(objects().await, 0, "its logos left the storage");
}

/// Waits for a fresh minute if this one is about to end: the counters'
/// windows are aligned on the minute.
async fn at_the_start_of_a_window() {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let left = 60 - now % 60;
    if left < 20 {
        tokio::time::sleep(std::time::Duration::from_secs(left + 1)).await;
    }
}

fn header(response: &reqwest::Response, name: &str) -> String {
    response
        .headers()
        .get(name)
        .unwrap_or_else(|| panic!("no {name}"))
        .to_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn saturating_a_portal_answers_429_there_only() {
    let db = TestDb::new().await;
    let api = common::start_with(&db, multi(), |state, settings| {
        api::app(
            state.with_portal_quota(QuotaDefaults {
                portal: 3,
                tenant: 100,
                ..QuotaDefaults::default()
            }),
            settings,
        )
    })
    .await;
    let a = &db.tenant_a;
    for (slug, key) in [("first", "FST"), ("second", "SND")] {
        let id = portal(&api, a, slug, key).await;
        publish(&api, a, &id, true).await;
    }
    at_the_start_of_a_window().await;

    for remaining in ["2", "1", "0"] {
        let response = visitor(&api, a, "/api/v1/portal/first/branding")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(header(&response, "ratelimit-limit"), "3");
        assert_eq!(header(&response, "ratelimit-remaining"), remaining);
        let reset: u64 = header(&response, "ratelimit-reset").parse().unwrap();
        assert!((1..=60).contains(&reset), "{reset}");
    }
    let refused = visitor(&api, a, "/api/v1/portal/first/branding")
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 429);
    assert_eq!(header(&refused, "ratelimit-limit"), "3");
    assert_eq!(header(&refused, "ratelimit-remaining"), "0");
    assert!(header(&refused, "retry-after").parse::<u64>().unwrap() <= 60);
    let (_, body) = json(refused).await;
    assert_eq!(body["code"], "too_many_requests");
    // Any route of that portal.
    let refused = visitor(&api, a, "/api/v1/portal/first").send().await.unwrap();
    assert_eq!(refused.status(), 429);

    // Another portal, and the application, carry on.
    let other = visitor(&api, a, "/api/v1/portal/second/branding")
        .send()
        .await
        .unwrap();
    assert_eq!(other.status(), 200);
    assert_eq!(header(&other, "ratelimit-remaining"), "2");
    for _ in 0..5 {
        let internal = admin(&api, a, Method::GET, "/api/v1/portals")
            .send()
            .await
            .unwrap();
        assert_eq!(internal.status(), 200);
        // Not counted by the portals' quota: by the person's quota of the
        // API (L15-US06), and its default limit.
        assert_eq!(
            header(&internal, "ratelimit-limit"),
            domain::api_quota::DEFAULT_USER_LIMIT.to_string(),
            "not counted by the portal"
        );
    }
    // Another tenant's portal of the same slug counts apart.
    let b = &db.tenant_b;
    let id = portal(&api, b, "first", "FST").await;
    publish(&api, b, &id, true).await;
    let elsewhere = visitor(&api, b, "/api/v1/portal/first/branding")
        .send()
        .await
        .unwrap();
    assert_eq!(elsewhere.status(), 200);
}

#[tokio::test]
async fn the_portals_of_a_tenant_share_its_quota_and_a_portal_may_set_its_own() {
    let db = TestDb::new().await;
    let api = common::start_with(&db, multi(), |state, settings| {
        api::app(
            state.with_portal_quota(QuotaDefaults {
                portal: 100,
                tenant: 4,
                ..QuotaDefaults::default()
            }),
            settings,
        )
    })
    .await;
    let a = &db.tenant_a;
    let strict = portal(&api, a, "strict", "STR").await;
    let (status, body) = send(admin(&api, a, Method::GET, &format!("/api/v1/portals/{strict}"))).await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = send(
        admin(&api, a, Method::PUT, &format!("/api/v1/portals/{strict}"))
            .header("if-match", "*")
            .json(
                &json!({"name": "IT support", "slug": "strict", "projectId": body["project"]["id"],
                          "visibility": "public", "rateLimitPerMinute": 2}),
            ),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    publish(&api, a, &strict, true).await;
    let open = portal(&api, a, "open", "OPN").await;
    publish(&api, a, &open, true).await;
    at_the_start_of_a_window().await;

    // Its own limit.
    for _ in 0..2 {
        let response = visitor(&api, a, "/api/v1/portal/strict/branding")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(header(&response, "ratelimit-limit"), "2");
    }
    let refused = visitor(&api, a, "/api/v1/portal/strict/branding")
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 429);
    assert_eq!(header(&refused, "ratelimit-limit"), "2");

    // The tenant's: 3 requests counted, 1 left for all its portals.
    let response = visitor(&api, a, "/api/v1/portal/open/branding")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(header(&response, "ratelimit-limit"), "4");
    assert_eq!(header(&response, "ratelimit-remaining"), "0");
    let refused = visitor(&api, a, "/api/v1/portal/open/branding")
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 429);
    assert_eq!(header(&refused, "ratelimit-limit"), "4");
    // Unknown portals count in the tenant's quota too.
    let unknown = visitor(&api, a, "/api/v1/portal/nowhere").send().await.unwrap();
    assert_eq!(unknown.status(), 429);
    // The application carries on.
    let internal = admin(&api, a, Method::GET, "/api/v1/portals")
        .send()
        .await
        .unwrap();
    assert_eq!(internal.status(), 200);
}

#[tokio::test]
async fn an_address_over_its_quota_leaves_the_portal_to_the_others() {
    let db = TestDb::new().await;
    let api = common::start_with(&db, multi(), |state, settings| {
        api::app(
            state.with_portal_quota(QuotaDefaults {
                portal: 6,
                tenant: 100,
                address: 3,
            }),
            settings,
        )
    })
    .await;
    let a = &db.tenant_a;
    let id = portal(&api, a, "first", "FST").await;
    publish(&api, a, &id, true).await;
    at_the_start_of_a_window().await;

    let from = |address: &str, path: &str| visitor(&api, a, path).header("x-forwarded-for", address);
    // On any portal, known or not.
    for (path, status) in [
        ("/api/v1/portal/first/branding", 200),
        ("/api/v1/portal/nowhere/branding", 404),
        ("/api/v1/portal/first/branding", 200),
    ] {
        let response = from("192.0.2.1", path).send().await.unwrap();
        assert_eq!(response.status(), status, "{path}");
        assert_eq!(header(&response, "ratelimit-limit"), "3");
    }
    // Refused, however much it insists, without using up the portal's.
    for _ in 0..10 {
        let refused = from("192.0.2.1", "/api/v1/portal/first/branding")
            .send()
            .await
            .unwrap();
        assert_eq!(refused.status(), 429);
        assert_eq!(header(&refused, "ratelimit-limit"), "3");
        assert!(header(&refused, "retry-after").parse::<u64>().unwrap() <= 60);
    }
    // What the visitor claims before the proxy's own entry changes nothing.
    let disguised = from("198.51.100.9, 192.0.2.1", "/api/v1/portal/first/branding")
        .send()
        .await
        .unwrap();
    assert_eq!(disguised.status(), 429);
    // Another address: two requests of the portal's six were counted.
    for _ in 0..3 {
        let other = from("192.0.2.2", "/api/v1/portal/first/branding")
            .send()
            .await
            .unwrap();
        assert_eq!(other.status(), 200);
    }
}
