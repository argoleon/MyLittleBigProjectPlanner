//! Integration tests of request portals (L13-US01) on real PostgreSQL and
//! Valkey: creation as a draft, settings with versions, the slug fixed while
//! published, publication, deletion, tenant admins only, tenant isolation,
//! and who opens a portal according to its visibility.

#![allow(clippy::unwrap_used)]

mod common;

use common::{TestApi, json, multi};
use infra::accounts::{AccountType, TenantRole};
use infra::uuid::Uuid;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

const PORTALS: &str = "/api/v1/portals";

async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
    json(request.send().await.unwrap()).await
}

/// A session opened for `account` in `tenant`: its cookie and CSRF token.
async fn session_of(api: &TestApi, tenant: &SeedTenant, account: Uuid) -> (String, String) {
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

fn by(
    api: &TestApi,
    tenant: &SeedTenant,
    session: &(String, String),
    method: Method,
    path: &str,
) -> reqwest::RequestBuilder {
    api.anonymous(method, tenant, path)
        .header("cookie", format!("mlbpp_session={}", session.0))
        .header("x-csrf-token", &session.1)
}

async fn member(
    db: &TestDb,
    api: &TestApi,
    tenant: &SeedTenant,
    role: TenantRole,
    account_type: AccountType,
) -> (String, String) {
    let account = db.add_member_with(tenant, role, account_type).await.account_id;
    session_of(api, tenant, account).await
}

/// A request by the tenant admin of `tenant`.
fn admin(api: &TestApi, tenant: &SeedTenant, method: Method, path: &str) -> reqwest::RequestBuilder {
    api.request(method, tenant, path)
}

async fn project(api: &TestApi, tenant: &SeedTenant, key: &str) -> String {
    let body = json!({"type": "project", "name": key, "key": key});
    let (status, node) = send(admin(api, tenant, Method::POST, "/api/v1/nodes").json(&body)).await;
    assert_eq!(status, 201, "{node}");
    node["id"].as_str().unwrap().to_owned()
}

fn fields(project: &str, slug: &str) -> Value {
    json!({
        "name": "IT support",
        "slug": slug,
        "projectId": project,
        "visibility": "public",
        "anonymousEnabled": true,
        "selfSignupEnabled": true
    })
}

async fn create(api: &TestApi, tenant: &SeedTenant, body: Value) -> Value {
    let (status, portal) = send(admin(api, tenant, Method::POST, PORTALS).json(&body)).await;
    assert_eq!(status, 201, "{body}: {portal}");
    portal
}

fn publication(
    api: &TestApi,
    tenant: &SeedTenant,
    id: &str,
    version: &str,
    published: bool,
) -> reqwest::RequestBuilder {
    admin(api, tenant, Method::PUT, &format!("{PORTALS}/{id}/publication"))
        .header("if-match", version)
        .json(&json!({"published": published}))
}

/// Changes the visibility and options of the portal `id`.
async fn set_access(
    api: &TestApi,
    tenant: &SeedTenant,
    portal: &Value,
    visibility: &str,
    anonymous: bool,
) -> Value {
    let id = portal["id"].as_str().unwrap();
    let body = json!({
        "name": portal["name"],
        "slug": portal["slug"],
        "projectId": portal["project"]["id"],
        "visibility": visibility,
        "anonymousEnabled": anonymous,
        "selfSignupEnabled": false
    });
    let (status, changed) = send(
        admin(api, tenant, Method::PUT, &format!("{PORTALS}/{id}"))
            .header("if-match", "*")
            .json(&body),
    )
    .await;
    assert_eq!(status, 200, "{changed}");
    changed
}

#[tokio::test]
async fn an_admin_creates_reads_changes_and_lists_portals() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let project = project(&api, a, "SUP").await;

    // Visibility left out: internal, no options.
    let res = admin(&api, a, Method::POST, PORTALS)
        .json(&json!({"name": " Help desk ", "slug": "help", "projectId": project}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 201);
    let location = res.headers()["location"].to_str().unwrap().to_owned();
    assert_eq!(res.headers()["etag"], "\"1\"");
    let (_, portal) = json(res).await;
    let id = portal["id"].as_str().unwrap();
    assert_eq!(location, format!("{PORTALS}/{id}"));
    assert_eq!(portal["name"], "Help desk");
    assert_eq!(portal["slug"], "help");
    assert_eq!(portal["path"], "/portal/help");
    assert_eq!(portal["visibility"], "internal");
    assert_eq!(portal["anonymousEnabled"], false);
    assert_eq!(portal["selfSignupEnabled"], false);
    assert_eq!(portal["published"], false);
    assert_eq!(portal["publishedAt"], Value::Null);
    assert_eq!(
        portal["project"],
        json!({"id": project, "key": "SUP", "name": "SUP", "archived": false})
    );

    let res = admin(&api, a, Method::GET, &format!("{PORTALS}/{id}"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.headers()["etag"], "\"1\"");
    let (status, read) = json(res).await;
    assert_eq!((status, &read), (200, &portal));
    let res = admin(&api, a, Method::GET, &format!("{PORTALS}/{id}"))
        .header("if-none-match", "\"1\"")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 304);

    let (status, changed) = send(
        admin(&api, a, Method::PUT, &format!("{PORTALS}/{id}"))
            .header("if-match", "\"1\"")
            .json(&fields(&project, "it-support")),
    )
    .await;
    assert_eq!(status, 200, "{changed}");
    assert_eq!(changed["slug"], "it-support");
    assert_eq!(changed["visibility"], "public");
    assert_eq!(changed["anonymousEnabled"], true);
    assert_eq!(changed["version"], 2);

    // A stale version is refused, as is a missing If-Match.
    let (status, stale) = send(
        admin(&api, a, Method::PUT, &format!("{PORTALS}/{id}"))
            .header("if-match", "\"1\"")
            .json(&fields(&project, "it-support")),
    )
    .await;
    assert_eq!(
        (status, stale["code"].as_str()),
        (412, Some("precondition_failed"))
    );
    let (status, _) =
        send(admin(&api, a, Method::PUT, &format!("{PORTALS}/{id}")).json(&fields(&project, "x1"))).await;
    assert_eq!(status, 428);

    let other = create(&api, a, fields(&project, "access")).await;
    let (status, list) = send(admin(&api, a, Method::GET, PORTALS)).await;
    assert_eq!(status, 200);
    let ids: Vec<&str> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&id) && ids.contains(&other["id"].as_str().unwrap()));
}

#[tokio::test]
async fn invalid_settings_are_refused_with_their_fields() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let project = project(&api, a, "SUP").await;
    create(&api, a, fields(&project, "help")).await;

    let (status, problem) = send(
        admin(&api, a, Method::POST, PORTALS)
            .json(&json!({"name": "", "slug": "Help Desk", "projectId": project})),
    )
    .await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (400, Some("validation_failed"))
    );
    assert_eq!(
        problem["errors"],
        json!([{"field": "name", "code": "required"}, {"field": "slug", "code": "format"}])
    );

    let (status, problem) = send(admin(&api, a, Method::POST, PORTALS).json(&json!({
        "name": "Suppliers", "slug": "suppliers", "projectId": project,
        "visibility": "invitation_only", "anonymousEnabled": true, "selfSignupEnabled": true
    })))
    .await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (400, Some("portal.option_not_allowed"))
    );
    assert_eq!(
        problem["errors"],
        json!([
            {"field": "anonymousEnabled", "code": "not_allowed"},
            {"field": "selfSignupEnabled", "code": "not_allowed"}
        ])
    );

    let (status, problem) = send(admin(&api, a, Method::POST, PORTALS).json(&fields(&project, "help"))).await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (409, Some("portal.slug_taken"))
    );
    assert_eq!(problem["errors"], json!([{"field": "slug", "code": "taken"}]));

    let (status, problem) =
        send(admin(&api, a, Method::POST, PORTALS).json(&fields(&Uuid::from_u128(5).to_string(), "other")))
            .await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (400, Some("validation_failed"))
    );
    assert_eq!(
        problem["errors"],
        json!([{"field": "projectId", "code": "not_found"}])
    );

    let (status, problem) = send(admin(&api, a, Method::POST, PORTALS).json(&json!({
        "name": "x", "slug": "xx", "projectId": project, "visibility": "everyone"
    })))
    .await;
    assert_eq!(status, 400, "{problem}");
}

#[tokio::test]
async fn publishing_opens_the_portal_and_fixes_its_slug_until_unpublished() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let project = project(&api, a, "SUP").await;
    let portal = create(&api, a, fields(&project, "help")).await;
    let id = portal["id"].as_str().unwrap();

    // A draft does not exist for requesters.
    let (status, _) = send(api.anonymous(Method::GET, a, "/api/v1/portal/help")).await;
    assert_eq!(status, 404);

    let (status, stale) = send(publication(&api, a, id, "\"7\"", true)).await;
    assert_eq!(
        (status, stale["code"].as_str()),
        (412, Some("precondition_failed"))
    );
    let res = publication(&api, a, id, "\"1\"", true).send().await.unwrap();
    assert_eq!(res.headers()["etag"], "\"2\"");
    let (status, published) = json(res).await;
    assert_eq!(status, 200, "{published}");
    assert_eq!(published["published"], true);
    assert!(published["publishedAt"].is_string());

    let (status, site) = send(api.anonymous(Method::GET, a, "/api/v1/portal/help")).await;
    assert_eq!(status, 200, "{site}");
    assert_eq!(
        site,
        json!({
            "slug": "help", "name": "IT support", "visibility": "public",
            "anonymousEnabled": true, "selfSignupEnabled": true, "preview": false, "viewer": null,
            "welcomeTranslations": {}
        })
    );

    let (status, problem) = send(
        admin(&api, a, Method::PUT, &format!("{PORTALS}/{id}"))
            .header("if-match", "*")
            .json(&fields(&project, "help-desk")),
    )
    .await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (409, Some("portal.slug_locked"))
    );
    let (status, problem) =
        send(admin(&api, a, Method::DELETE, &format!("{PORTALS}/{id}")).header("if-match", "*")).await;
    assert_eq!(
        (status, problem["code"].as_str()),
        (409, Some("portal.published"))
    );

    let (status, unpublished) = send(publication(&api, a, id, "*", false)).await;
    assert_eq!(status, 200);
    assert_eq!(unpublished["published"], false);
    let (status, _) = send(api.anonymous(Method::GET, a, "/api/v1/portal/help")).await;
    assert_eq!(status, 404);
    // The tenant admin previews it.
    let (status, preview) = send(admin(&api, a, Method::GET, "/api/v1/portal/help")).await;
    assert_eq!((status, &preview["preview"]), (200, &json!(true)));

    let version = format!("\"{}\"", unpublished["version"]);
    let (status, _) =
        send(admin(&api, a, Method::DELETE, &format!("{PORTALS}/{id}")).header("if-match", version)).await;
    assert_eq!(status, 204);
    let (status, _) = send(admin(&api, a, Method::GET, &format!("{PORTALS}/{id}"))).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn a_portal_on_an_archived_project_is_not_published() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let project = project(&api, a, "SUP").await;
    let portal = create(&api, a, fields(&project, "help")).await;
    let (status, _) = send(
        admin(
            &api,
            a,
            Method::PUT,
            &format!("/api/v1/nodes/{project}/archiving"),
        )
        .header("if-match", "*")
        .json(&json!({"archived": true})),
    )
    .await;
    assert_eq!(status, 200);
    let (status, problem) = send(publication(&api, a, portal["id"].as_str().unwrap(), "*", true)).await;
    assert_eq!((status, problem["code"].as_str()), (409, Some("node.archived")));
    let (status, problem) =
        send(admin(&api, a, Method::POST, PORTALS).json(&fields(&project, "other"))).await;
    assert_eq!((status, problem["code"].as_str()), (409, Some("node.archived")));
}

#[tokio::test]
async fn only_tenant_admins_manage_portals() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let project = project(&api, a, "SUP").await;
    let portal = create(&api, a, fields(&project, "help")).await;
    let id = portal["id"].as_str().unwrap();

    for role in [
        TenantRole::Member,
        TenantRole::ConfigurationAdmin,
        TenantRole::ResourceManager,
    ] {
        let session = member(&db, &api, a, role, AccountType::Internal).await;
        let requests = [
            by(&api, a, &session, Method::GET, PORTALS),
            by(&api, a, &session, Method::POST, PORTALS).json(&fields(&project, "other")),
            by(&api, a, &session, Method::GET, &format!("{PORTALS}/{id}")),
            by(&api, a, &session, Method::PUT, &format!("{PORTALS}/{id}"))
                .header("if-match", "*")
                .json(&fields(&project, "help")),
            by(
                &api,
                a,
                &session,
                Method::PUT,
                &format!("{PORTALS}/{id}/publication"),
            )
            .header("if-match", "*")
            .json(&json!({"published": true})),
            by(&api, a, &session, Method::DELETE, &format!("{PORTALS}/{id}")).header("if-match", "*"),
        ];
        for request in requests {
            let (status, problem) = send(request).await;
            assert_eq!(
                (status, problem["code"].as_str()),
                (403, Some("forbidden")),
                "{role:?}"
            );
        }
    }
    let (status, _) = send(api.anonymous(Method::GET, a, PORTALS)).await;
    assert_eq!(status, 401);
    // An external member never reaches the internal API.
    let external = member(&db, &api, a, TenantRole::Member, AccountType::External).await;
    let (status, _) = send(by(&api, a, &external, Method::GET, PORTALS)).await;
    assert_eq!(status, 403);
}

#[tokio::test]
async fn another_tenant_never_sees_a_portal() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let project = project(&api, a, "SUP").await;
    let portal = create(&api, a, fields(&project, "help")).await;
    let id = portal["id"].as_str().unwrap();
    let (status, _) = send(publication(&api, a, id, "*", true)).await;
    assert_eq!(status, 200);

    let (status, list) = send(admin(&api, b, Method::GET, PORTALS)).await;
    assert_eq!((status, &list["items"]), (200, &json!([])));
    for request in [
        admin(&api, b, Method::GET, &format!("{PORTALS}/{id}")),
        admin(&api, b, Method::PUT, &format!("{PORTALS}/{id}"))
            .header("if-match", "*")
            .json(&fields(&project, "help")),
        admin(&api, b, Method::PUT, &format!("{PORTALS}/{id}/publication"))
            .header("if-match", "*")
            .json(&json!({"published": false})),
        admin(&api, b, Method::DELETE, &format!("{PORTALS}/{id}")).header("if-match", "*"),
        api.anonymous(Method::GET, b, "/api/v1/portal/help"),
    ] {
        let (status, _) = send(request).await;
        assert_eq!(status, 404);
    }
    // Tenant B's project is not tenant A's.
    let (status, problem) = send(admin(&api, b, Method::POST, PORTALS).json(&fields(&project, "help"))).await;
    assert_eq!(
        (status, &problem["errors"]),
        (400, &json!([{"field": "projectId", "code": "not_found"}]))
    );
    // A session of tenant A is nobody on tenant B's host.
    let session = api.session(a);
    let (status, _) = send(
        api.anonymous(Method::GET, b, PORTALS)
            .header("cookie", format!("mlbpp_session={}", session.token)),
    )
    .await;
    assert_eq!(status, 401);
}

/// Opens `/portal/help` as `who` and returns the status and error code.
async fn open(api: &TestApi, tenant: &SeedTenant, who: Option<&(String, String)>) -> (u16, Option<String>) {
    let path = "/api/v1/portal/help";
    let request = match who {
        Some(session) => by(api, tenant, session, Method::GET, path),
        None => api.anonymous(Method::GET, tenant, path),
    };
    let (status, body) = send(request).await;
    (status, body["code"].as_str().map(str::to_owned))
}

#[tokio::test]
async fn the_visibility_decides_who_opens_a_published_portal() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let project = project(&api, a, "SUP").await;
    let portal = create(&api, a, fields(&project, "help")).await;
    let (status, _) = send(publication(&api, a, portal["id"].as_str().unwrap(), "*", true)).await;
    assert_eq!(status, 200);
    let internal = member(&db, &api, a, TenantRole::Member, AccountType::Internal).await;
    let external = member(&db, &api, a, TenantRole::Member, AccountType::External).await;
    let ok = (200, None);
    let sign_in = (401, Some("portal.sign_in_required".to_owned()));
    let denied = (403, Some("portal.access_denied".to_owned()));

    // Visibility, anonymous access: anonymous, internal, external visitors.
    let cases = [
        ("public", true, [&ok, &ok, &ok]),
        ("public", false, [&sign_in, &ok, &ok]),
        ("authenticated", false, [&sign_in, &ok, &ok]),
        ("internal", false, [&sign_in, &ok, &denied]),
        // Nobody is invited here (invitations: tests/portal_accounts.rs).
        ("invitation_only", false, [&sign_in, &denied, &denied]),
    ];
    for (visibility, anonymous, [as_anonymous, as_internal, as_external]) in cases {
        set_access(&api, a, &portal, visibility, anonymous).await;
        assert_eq!(&open(&api, a, None).await, as_anonymous, "{visibility} anonymous");
        assert_eq!(
            &open(&api, a, Some(&internal)).await,
            as_internal,
            "{visibility} internal"
        );
        assert_eq!(
            &open(&api, a, Some(&external)).await,
            as_external,
            "{visibility} external"
        );
        // The tenant admin always gets in.
        let (status, site) = send(admin(&api, a, Method::GET, "/api/v1/portal/help")).await;
        assert_eq!((status, &site["visibility"]), (200, &json!(visibility)));
        assert_eq!(site["viewer"]["internal"], true);
        assert!(site["viewer"]["name"].is_string(), "{site}");
    }
    // An unknown or ended session is an anonymous visitor.
    let ended = ("no-such-session".to_owned(), "x".to_owned());
    assert_eq!(open(&api, a, Some(&ended)).await, sign_in);
    // A suspended member is too.
    let suspended = db.add_member(a, TenantRole::Member).await.account_id;
    let session = session_of(&api, a, suspended).await;
    infra::sqlx::query("UPDATE membership SET status = 'suspended' WHERE account_id = $1")
        .bind(suspended)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    assert_eq!(open(&api, a, Some(&session)).await, sign_in);

    // Who is signed in, if anyone.
    set_access(&api, a, &portal, "public", true).await;
    let (_, site) = send(api.anonymous(Method::GET, a, "/api/v1/portal/help")).await;
    assert_eq!(site["viewer"], Value::Null);
    let (_, site) = send(by(&api, a, &external, Method::GET, "/api/v1/portal/help")).await;
    assert_eq!(site["viewer"]["internal"], false);
}
