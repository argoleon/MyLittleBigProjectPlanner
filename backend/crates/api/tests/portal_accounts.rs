//! Integration tests of the external accounts of the portal (L13-US04) on
//! real PostgreSQL, Valkey and Mailpit: invitations to a portal (sent,
//! accepted with a new or an existing account, sent again, revoked), self
//! sign-up on and off with a verified email, magic links used once and in
//! time, the portal's password sign-in and reset for external accounts, and
//! an external session refused on every internal route.

#![allow(clippy::unwrap_used)]

mod common;

use common::{TestApi, json, multi};
use infra::accounts::{AccountType, TenantRole};
use infra::uuid::Uuid;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb, TestMember};

const PORTALS: &str = "/api/v1/portals";
const SITE: &str = "/api/v1/portal/help";

async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
    json(request.send().await.unwrap()).await
}

fn assert_problem(status: u16, body: &Value, expected_status: u16, code: &str) {
    assert_eq!(status, expected_status, "{body}");
    assert_eq!(body["code"], code, "{body}");
}

/// A session: its cookie and CSRF token.
#[derive(Debug, Clone)]
struct Browser {
    token: String,
    csrf: String,
}

fn set_cookie(res: &reqwest::Response, name: &str) -> Option<String> {
    res.headers()
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap().to_owned())
        .find(|v| v.starts_with(&format!("{name}=")))
        .map(|v| v.split(';').next().unwrap().split_once('=').unwrap().1.to_owned())
        .filter(|v| !v.is_empty())
}

/// Sends `request` and returns the status, the body and the session it opened.
async fn send_for_session(request: reqwest::RequestBuilder) -> (u16, Value, Option<Browser>) {
    let res = request.send().await.unwrap();
    let token = set_cookie(&res, "mlbpp_session");
    let csrf = set_cookie(&res, "mlbpp_csrf");
    let (status, body) = json(res).await;
    let browser = token.map(|token| Browser {
        token,
        csrf: csrf.unwrap(),
    });
    (status, body, browser)
}

fn by(
    api: &TestApi,
    tenant: &SeedTenant,
    browser: &Browser,
    method: Method,
    path: &str,
) -> reqwest::RequestBuilder {
    api.anonymous(method, tenant, path)
        .header("cookie", format!("mlbpp_session={}", browser.token))
        .header("x-csrf-token", &browser.csrf)
}

/// A session opened for `account` in `tenant`.
async fn session_of(api: &TestApi, tenant: &SeedTenant, account: Uuid) -> Browser {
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
    Browser {
        token: opened.token,
        csrf: opened.session.csrf_token,
    }
}

/// A unique email.
fn email(name: &str) -> String {
    format!("{name}-{}@client.example", Uuid::now_v7().simple())
}

/// A published portal `help` of `tenant`, with `visibility` and self sign-up.
async fn portal(api: &TestApi, tenant: &SeedTenant, visibility: &str, sign_up: bool) -> Value {
    let body = json!({"type": "project", "name": "SUP", "key": "SUP"});
    let (status, node) = send(api.request(Method::POST, tenant, "/api/v1/nodes").json(&body)).await;
    assert_eq!(status, 201, "{node}");
    let body = json!({
        "name": "IT support",
        "slug": "help",
        "projectId": node["id"],
        "visibility": visibility,
        "anonymousEnabled": false,
        "selfSignupEnabled": sign_up
    });
    let (status, portal) = send(api.request(Method::POST, tenant, PORTALS).json(&body)).await;
    assert_eq!(status, 201, "{portal}");
    let id = portal["id"].as_str().unwrap();
    let (status, portal) = send(
        api.request(Method::PUT, tenant, &format!("{PORTALS}/{id}/publication"))
            .header("if-match", "*")
            .json(&json!({"published": true})),
    )
    .await;
    assert_eq!(status, 200, "{portal}");
    portal
}

/// Changes the visibility and self sign-up of `portal`.
async fn set_access(api: &TestApi, tenant: &SeedTenant, portal: &Value, visibility: &str, sign_up: bool) {
    let id = portal["id"].as_str().unwrap();
    let body = json!({
        "name": portal["name"],
        "slug": portal["slug"],
        "projectId": portal["project"]["id"],
        "visibility": visibility,
        "anonymousEnabled": false,
        "selfSignupEnabled": sign_up
    });
    let (status, changed) = send(
        api.request(Method::PUT, tenant, &format!("{PORTALS}/{id}"))
            .header("if-match", "*")
            .json(&body),
    )
    .await;
    assert_eq!(status, 200, "{changed}");
}

fn invitations_path(portal: &Value) -> String {
    format!("{PORTALS}/{}/invitations", portal["id"].as_str().unwrap())
}

async fn invite(api: &TestApi, tenant: &SeedTenant, portal: &Value, email: &str) -> (u16, Value) {
    send(
        api.request(Method::POST, tenant, &invitations_path(portal))
            .json(&json!({"email": email})),
    )
    .await
}

/// The emails queued to `to`, oldest first: their `message`.
async fn queued(db: &TestDb, to: &str) -> Vec<Value> {
    let payloads: Vec<Value> = infra::sqlx::query_scalar(
        "SELECT payload FROM job WHERE kind = 'email.send' AND payload ->> 'to' = $1 ORDER BY created_at, id",
    )
    .bind(to)
    .fetch_all(&db.owner_pool)
    .await
    .unwrap();
    payloads.into_iter().map(|p| p["message"].clone()).collect()
}

/// The last email queued to `to`, of type `kind`, and the token of its link,
/// which must point to the portal page `page`.
async fn last_link(db: &TestDb, tenant: &SeedTenant, to: &str, kind: &str, page: &str) -> String {
    let emails = queued(db, to).await;
    let message = emails.last().unwrap_or_else(|| panic!("no email to {to}"));
    assert_eq!(message["type"], kind, "{message}");
    let link = message["link"].as_str().unwrap();
    let prefix = format!("https://{}.example.test/portal/help/{page}?token=", tenant.slug);
    link.strip_prefix(&prefix)
        .unwrap_or_else(|| panic!("{link} is not {prefix}…"))
        .to_owned()
}

/// Runs the queued jobs with the worker's handlers (emails to Mailpit).
async fn run_jobs(db: &TestDb) {
    let mailer = infra::email::Mailer::new(
        &infra::config::Secret::new(testkit::smtp_url()),
        "Planner <noreply@example.org>",
    )
    .unwrap();
    let runner = worker::jobs::JobRunner::new(db.app_pool.clone());
    let jobs = worker::jobs::Jobs {
        mailer,
        exports: {
            let (valkey, prefix) = testkit::valkey().await;
            infra::exports::ExportStore::new(valkey, prefix)
        },
        storage: None,
        clamav: None,
        public_url: None,
        events: None,
        automation_runs_per_hour: domain::automation::DEFAULT_RUNS_PER_HOUR,
    };
    while runner.next_batch(&jobs).await == worker::Batch::Processed {}
}

async fn open_site(api: &TestApi, tenant: &SeedTenant, who: Option<&Browser>) -> (u16, Value) {
    match who {
        Some(browser) => send(by(api, tenant, browser, Method::GET, SITE)).await,
        None => send(api.anonymous(Method::GET, tenant, SITE)).await,
    }
}

fn public(api: &TestApi, tenant: &SeedTenant, path: &str, body: &Value) -> reqwest::RequestBuilder {
    api.anonymous(Method::POST, tenant, &format!("{SITE}/{path}"))
        .json(body)
}

#[tokio::test]
async fn an_invited_email_creates_its_external_account_and_gets_into_the_portal() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let portal = portal(&api, a, "invitation_only", false).await;
    let invitee = email("durand");

    let (status, invitation) = invite(&api, a, &portal, &invitee).await;
    assert_eq!(status, 201, "{invitation}");
    assert_eq!(invitation["status"], "pending");
    assert_eq!(invitation["email"], invitee);
    assert!(invitation["invitedBy"].is_string(), "{invitation}");
    assert_eq!(invitation["acceptedBy"], Value::Null);
    let token = last_link(&db, a, &invitee, "portal_invitation", "accept-invitation").await;
    run_jobs(&db).await;
    let caught = testkit::caught_email(&invitee).await;
    assert!(caught.subject.contains("IT support"), "{}", caught.subject);

    // Nobody is in yet.
    assert_eq!(open_site(&api, a, None).await.0, 401);
    let (status, preview) = send(public(&api, a, "invitation", &json!({"token": token}))).await;
    assert_eq!(status, 200, "{preview}");
    assert_eq!(preview["email"], invitee);
    assert_eq!(preview["portalName"], "IT support");
    assert_eq!(preview["newAccount"], true);
    assert_eq!(preview["organizationSignIn"], false);

    // A new account needs a name and a password; the link still works after.
    let (status, body) = send(public(&api, a, "invitation/accept", &json!({"token": token}))).await;
    assert_problem(status, &body, 400, "validation_failed");
    let fields: Vec<_> = body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["field"].clone())
        .collect();
    assert_eq!(fields, [json!("displayName"), json!("password")]);
    let accept = json!({"token": token, "displayName": "Paul Durand", "password": "a long passphrase"});
    let (status, entry, browser) = send_for_session(public(&api, a, "invitation/accept", &accept)).await;
    assert_eq!(status, 200, "{entry}");
    assert_eq!(entry, json!({"signedIn": true, "organizationSignIn": false}));
    let browser = browser.expect("a session");
    let (status, site) = open_site(&api, a, Some(&browser)).await;
    assert_eq!(status, 200, "{site}");
    assert_eq!(site["viewer"], json!({"name": "Paul Durand", "internal": false}));
    // The link works once.
    let (status, body) = send(public(&api, a, "invitation/accept", &accept)).await;
    assert_problem(status, &body, 400, "portal.link_invalid");

    // The account is an external member: never the internal application.
    let (status, _) = send(by(&api, a, &browser, Method::GET, PORTALS)).await;
    assert_eq!(status, 403);
    let (status, page) = send(api.request(Method::GET, a, &invitations_path(&portal))).await;
    assert_eq!(status, 200, "{page}");
    let listed = &page["items"][0];
    assert_eq!(listed["status"], "accepted");
    assert_eq!(listed["acceptedBy"], "Paul Durand");
    assert!(listed["acceptedAt"].is_string());

    // Revoking takes the access back; the account stays.
    let path = format!("{}/{}", invitations_path(&portal), listed["id"].as_str().unwrap());
    let (status, body) = send(api.request(Method::DELETE, a, &path)).await;
    assert_eq!(status, 428, "{body}");
    let (status, _) = send(api.request(Method::DELETE, a, &path).header("if-match", "*")).await;
    assert_eq!(status, 204);
    let (status, body) = open_site(&api, a, Some(&browser)).await;
    assert_problem(status, &body, 403, "portal.access_denied");
    // Invited again: a new link, the same row.
    let (status, again) = invite(&api, a, &portal, &invitee).await;
    assert_eq!(
        (status, &again["status"], &again["id"]),
        (201, &json!("pending"), &listed["id"])
    );
    let token = last_link(&db, a, &invitee, "portal_invitation", "accept-invitation").await;
    let (status, preview) = send(public(&api, a, "invitation", &json!({"token": token}))).await;
    assert_eq!((status, &preview["newAccount"]), (200, &json!(false)));
    let (status, entry, browser) =
        send_for_session(public(&api, a, "invitation/accept", &json!({"token": token}))).await;
    assert_eq!((status, &entry["signedIn"]), (200, &json!(true)), "{entry}");
    assert_eq!(open_site(&api, a, browser.as_ref()).await.0, 200);
}

#[tokio::test]
async fn invitations_are_checked_sent_again_and_kept_to_tenant_admins() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let portal = portal(&api, a, "authenticated", false).await;
    let path = invitations_path(&portal);

    let (status, body) = invite(&api, a, &portal, "not an email").await;
    assert_problem(status, &body, 400, "validation_failed");
    let invitee = email("martin");
    let (status, first) = invite(&api, a, &portal, &format!("  {} ", invitee.to_uppercase())).await;
    assert_eq!((status, &first["email"]), (201, &json!(invitee)), "{first}");
    let (status, body) = invite(&api, a, &portal, &invitee).await;
    assert_problem(status, &body, 409, "portal_invitation.pending");

    // Sending again: a new link, the old one stops working.
    let old = last_link(&db, a, &invitee, "portal_invitation", "accept-invitation").await;
    let resend = format!("{path}/{}/resend", first["id"].as_str().unwrap());
    let (status, renewed) = send(api.request(Method::POST, a, &resend)).await;
    assert_eq!(status, 200, "{renewed}");
    assert_eq!(renewed["version"], 2);
    let new = last_link(&db, a, &invitee, "portal_invitation", "accept-invitation").await;
    assert_ne!(old, new);
    let (status, body) = send(public(&api, a, "invitation", &json!({"token": old}))).await;
    assert_problem(status, &body, 400, "portal.link_invalid");
    assert_eq!(
        send(public(&api, a, "invitation", &json!({"token": new})))
            .await
            .0,
        200
    );
    // Another tenant's host does not know the link, even on a portal of the same slug.
    portal_of_b(&api, b).await;
    let (status, body) = send(public(&api, b, "invitation", &json!({"token": new}))).await;
    assert_problem(status, &body, 400, "portal.link_invalid");
    let (status, _) = send(api.request(Method::GET, b, &path)).await;
    assert_eq!(status, 404, "another tenant's portal");

    // Tenant admins only.
    let member = db.add_member(a, TenantRole::Member).await;
    let member = session_of(&api, a, member.account_id).await;
    let external = db
        .add_member_with(a, TenantRole::Member, AccountType::External)
        .await;
    let external = session_of(&api, a, external.account_id).await;
    for who in [&member, &external] {
        let (status, _) = send(by(&api, a, who, Method::GET, &path)).await;
        assert_eq!(status, 403);
        let (status, _) =
            send(by(&api, a, who, Method::POST, &path).json(&json!({"email": email("x")}))).await;
        assert_eq!(status, 403);
    }

    // An internal portal takes no invitations.
    set_access(&api, a, &portal, "internal", false).await;
    let (status, body) = invite(&api, a, &portal, &email("y")).await;
    assert_problem(status, &body, 409, "portal.invitations_not_allowed");
    let (status, body) = send(api.request(Method::POST, a, &resend)).await;
    assert_problem(status, &body, 409, "portal.invitations_not_allowed");
}

async fn portal_of_b(api: &TestApi, b: &SeedTenant) {
    portal(api, b, "public", true).await;
}

#[tokio::test]
async fn an_existing_account_accepts_and_signs_in_its_own_way() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let portal = portal(&api, a, "invitation_only", false).await;

    // An internal member: invited, they sign in through the organization.
    let colleague = db.add_member(a, TenantRole::Member).await;
    let colleague_session = session_of(&api, a, colleague.account_id).await;
    let (status, body) = open_site(&api, a, Some(&colleague_session)).await;
    assert_problem(status, &body, 403, "portal.access_denied");
    assert_eq!(invite(&api, a, &portal, &colleague.email).await.0, 201);
    let token = last_link(&db, a, &colleague.email, "portal_invitation", "accept-invitation").await;
    let (_, preview) = send(public(&api, a, "invitation", &json!({"token": token}))).await;
    assert_eq!(
        (&preview["newAccount"], &preview["organizationSignIn"]),
        (&json!(false), &json!(true))
    );
    let (status, entry, browser) =
        send_for_session(public(&api, a, "invitation/accept", &json!({"token": token}))).await;
    assert_eq!(status, 200, "{entry}");
    assert_eq!(entry, json!({"signedIn": false, "organizationSignIn": true}));
    assert!(browser.is_none(), "no session for an internal member");
    assert_eq!(open_site(&api, a, Some(&colleague_session)).await.0, 200);

    // An account of another tenant joins as an external member, its password unchanged.
    let other: TestMember = db.add_member(b, TenantRole::Member).await;
    assert_eq!(invite(&api, a, &portal, &other.email).await.0, 201);
    let token = last_link(&db, a, &other.email, "portal_invitation", "accept-invitation").await;
    let accept = json!({"token": token, "displayName": "Ignored", "password": "another long passphrase"});
    let (status, entry, browser) = send_for_session(public(&api, a, "invitation/accept", &accept)).await;
    assert_eq!((status, &entry["signedIn"]), (200, &json!(true)), "{entry}");
    let (_, site) = open_site(&api, a, browser.as_ref()).await;
    assert_eq!(site["viewer"]["internal"], false);
    let sign_in = json!({"email": other.email, "password": other.password});
    let (status, entry, _) = send_for_session(public(&api, a, "sign-in", &sign_in)).await;
    assert_eq!(status, 200, "{entry}");
    // Still internal in its own tenant.
    let (status, _) = send(
        api.anonymous(Method::POST, b, "/api/v1/auth/sign-in")
            .json(&sign_in),
    )
    .await;
    assert_eq!(status, 200);

    // A suspended member gets nothing from an invitation.
    let suspended = db
        .add_member_with(a, TenantRole::Member, AccountType::External)
        .await;
    assert_eq!(invite(&api, a, &portal, &suspended.email).await.0, 201);
    infra::sqlx::query("UPDATE membership SET status = 'suspended' WHERE account_id = $1")
        .bind(suspended.account_id)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    let token = last_link(&db, a, &suspended.email, "portal_invitation", "accept-invitation").await;
    let (status, body) = send(public(&api, a, "invitation/accept", &json!({"token": token}))).await;
    assert_problem(status, &body, 403, "portal.access_denied");
}

#[tokio::test]
async fn self_sign_up_needs_the_portal_option_and_a_verified_email() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let portal = portal(&api, a, "authenticated", false).await;
    let newcomer = email("leroy");

    let (status, entrance) = send(api.anonymous(Method::GET, a, &format!("{SITE}/entrance"))).await;
    assert_eq!(status, 200, "{entrance}");
    assert_eq!(
        entrance,
        json!({"name": "IT support", "selfSignupEnabled": false})
    );
    let (status, body) = send(public(&api, a, "sign-up", &json!({"email": newcomer}))).await;
    assert_problem(status, &body, 403, "portal.sign_up_disabled");
    assert!(queued(&db, &newcomer).await.is_empty());

    set_access(&api, a, &portal, "authenticated", true).await;
    let (_, entrance) = send(api.anonymous(Method::GET, a, &format!("{SITE}/entrance"))).await;
    assert_eq!(entrance["selfSignupEnabled"], true);
    let (status, body) = send(public(&api, a, "sign-up", &json!({"email": "nope"}))).await;
    assert_problem(status, &body, 400, "validation_failed");
    let (status, _) = send(public(&api, a, "sign-up", &json!({"email": newcomer}))).await;
    assert_eq!(status, 202);
    let token = last_link(&db, a, &newcomer, "portal_sign_up", "verify-email").await;
    // Nothing exists until the email is verified.
    let (_, members) = send(api.request(
        Method::GET,
        a,
        &format!("/api/v1/tenant/members?search={newcomer}"),
    ))
    .await;
    assert_eq!(members["items"], json!([]));

    let (status, preview) = send(public(&api, a, "sign-up/verification", &json!({"token": token}))).await;
    assert_eq!(status, 200, "{preview}");
    assert_eq!(
        (&preview["email"], &preview["newAccount"]),
        (&json!(newcomer), &json!(true))
    );
    assert_eq!(preview["invitedBy"], Value::Null);
    let short = json!({"token": token, "displayName": "Léa Leroy", "password": "short"});
    let (status, body) = send(public(&api, a, "sign-up/complete", &short)).await;
    assert_problem(status, &body, 400, "validation_failed");
    let complete = json!({"token": token, "displayName": "Léa Leroy", "password": "a long passphrase"});
    let (status, entry, browser) = send_for_session(public(&api, a, "sign-up/complete", &complete)).await;
    assert_eq!(status, 200, "{entry}");
    assert_eq!(entry["signedIn"], true);
    let (status, site) = open_site(&api, a, browser.as_ref()).await;
    assert_eq!(
        (status, &site["viewer"]["internal"]),
        (200, &json!(false)),
        "{site}"
    );
    let (_, members) = send(api.request(
        Method::GET,
        a,
        &format!("/api/v1/tenant/members?search={newcomer}"),
    ))
    .await;
    assert_eq!(members["items"][0]["accountType"], "external", "{members}");
    let (status, body) = send(public(&api, a, "sign-up/complete", &complete)).await;
    assert_problem(status, &body, 400, "portal.link_invalid");

    // Signing up again with a member's email says how to sign in instead.
    let (status, _) = send(public(&api, a, "sign-up", &json!({"email": newcomer}))).await;
    assert_eq!(status, 202);
    let emails = queued(&db, &newcomer).await;
    let last = emails.last().unwrap();
    assert_eq!(last["type"], "portal_account_exists", "{last}");
    assert_eq!(
        last["link"],
        format!("https://{}.example.test/portal/help/sign-in", a.slug)
    );

    // A pending sign-up stops working once the portal stops taking them.
    let late = email("late");
    send(public(&api, a, "sign-up", &json!({"email": late}))).await;
    let token = last_link(&db, a, &late, "portal_sign_up", "verify-email").await;
    set_access(&api, a, &portal, "authenticated", false).await;
    let body = json!({"token": token, "displayName": "Late", "password": "a long passphrase"});
    let (status, body) = send(public(&api, a, "sign-up/complete", &body)).await;
    assert_problem(status, &body, 403, "portal.sign_up_disabled");
}

#[tokio::test]
async fn a_magic_link_signs_an_external_member_in_once_and_in_time() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    portal(&api, a, "authenticated", false).await;
    let external = db
        .add_member_with(a, TenantRole::Member, AccountType::External)
        .await;

    let ask = json!({"email": external.email});
    let (status, _) = send(public(&api, a, "magic-link", &ask)).await;
    assert_eq!(status, 202);
    let token = last_link(&db, a, &external.email, "magic_link", "magic-link").await;
    let use_it = json!({"token": token});
    let (status, entry, browser) = send_for_session(public(&api, a, "magic-link/sign-in", &use_it)).await;
    assert_eq!(status, 200, "{entry}");
    assert_eq!(open_site(&api, a, browser.as_ref()).await.0, 200);
    // Reused.
    let (status, body) = send(public(&api, a, "magic-link/sign-in", &use_it)).await;
    assert_problem(status, &body, 400, "portal.link_invalid");
    // Expired.
    send(public(&api, a, "magic-link", &ask)).await;
    let token = last_link(&db, a, &external.email, "magic_link", "magic-link").await;
    infra::sqlx::query(
        "UPDATE magic_link SET expires_at = now() - interval '1 second' WHERE used_at IS NULL",
    )
    .execute(&db.owner_pool)
    .await
    .unwrap();
    let (status, body) = send(public(&api, a, "magic-link/sign-in", &json!({"token": token}))).await;
    assert_problem(status, &body, 400, "portal.link_invalid");

    // Unknown emails and internal members get nothing, with the same answer.
    let unknown = email("nobody");
    assert_eq!(
        send(public(&api, a, "magic-link", &json!({"email": unknown})))
            .await
            .0,
        202
    );
    assert!(queued(&db, &unknown).await.is_empty());
    let internal = db.add_member(a, TenantRole::Member).await;
    assert_eq!(
        send(public(&api, a, "magic-link", &json!({"email": internal.email})))
            .await
            .0,
        202
    );
    assert!(queued(&db, &internal.email).await.is_empty());
    // At most 3 emails per address in the window.
    let busy = db
        .add_member_with(a, TenantRole::Member, AccountType::External)
        .await;
    for _ in 0..4 {
        send(public(&api, a, "magic-link", &json!({"email": busy.email}))).await;
    }
    assert_eq!(queued(&db, &busy.email).await.len(), 3);
}

#[tokio::test]
async fn an_invitation_only_portal_sends_links_to_its_invited_accounts_only() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let portal = portal(&api, a, "invitation_only", false).await;
    let external = db
        .add_member_with(a, TenantRole::Member, AccountType::External)
        .await;
    let ask = json!({"email": external.email});
    send(public(&api, a, "magic-link", &ask)).await;
    assert!(queued(&db, &external.email).await.is_empty());

    invite(&api, a, &portal, &external.email).await;
    let token = last_link(&db, a, &external.email, "portal_invitation", "accept-invitation").await;
    send(public(&api, a, "invitation/accept", &json!({"token": token}))).await;
    send(public(&api, a, "magic-link", &ask)).await;
    last_link(&db, a, &external.email, "magic_link", "magic-link").await;
}

#[tokio::test]
async fn the_portal_password_signs_in_external_accounts_only() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let portal = portal(&api, a, "authenticated", false).await;
    let external = db
        .add_member_with(a, TenantRole::Member, AccountType::External)
        .await;
    let internal = db.add_member(a, TenantRole::Member).await;

    let (status, body) = send(public(&api, a, "sign-in", &json!({"email": "", "password": ""}))).await;
    assert_problem(status, &body, 400, "validation_failed");
    let right = json!({"email": external.email, "password": external.password});
    let (status, entry, browser) = send_for_session(public(&api, a, "sign-in", &right)).await;
    assert_eq!(status, 200, "{entry}");
    assert_eq!(entry, json!({"signedIn": true, "organizationSignIn": false}));
    let browser = browser.unwrap();
    assert_eq!(open_site(&api, a, Some(&browser)).await.0, 200);
    // The application's sign-in still refuses an external account.
    let (status, body) = send(
        api.anonymous(Method::POST, a, "/api/v1/auth/sign-in")
            .json(&right),
    )
    .await;
    assert_problem(status, &body, 401, "auth.invalid_credentials");

    let wrong = json!({"email": external.email, "password": "wrong password!!"});
    let (status, body) = send(public(&api, a, "sign-in", &wrong)).await;
    assert_problem(status, &body, 401, "auth.invalid_credentials");
    let (status, body) = send(public(
        &api,
        a,
        "sign-in",
        &json!({"email": email("x"), "password": "whatever it is"}),
    ))
    .await;
    assert_problem(status, &body, 401, "auth.invalid_credentials");
    // An internal member learns, with the right password only, where to sign in.
    let bad = json!({"email": internal.email, "password": "wrong password!!"});
    let (status, body) = send(public(&api, a, "sign-in", &bad)).await;
    assert_problem(status, &body, 401, "auth.invalid_credentials");
    let good = json!({"email": internal.email, "password": internal.password});
    let (status, body, browser_internal) = send_for_session(public(&api, a, "sign-in", &good)).await;
    assert_problem(status, &body, 403, "portal.organization_sign_in");
    assert!(browser_internal.is_none());

    // Signing out ends the session.
    let (status, _) = send(by(&api, a, &browser, Method::POST, &format!("{SITE}/sign-out"))).await;
    assert_eq!(status, 204);
    let (status, body) = open_site(&api, a, Some(&browser)).await;
    assert_problem(status, &body, 401, "portal.sign_in_required");

    // An unpublished portal signs nobody in.
    let id = portal["id"].as_str().unwrap();
    let (status, _) = send(
        api.request(Method::PUT, a, &format!("{PORTALS}/{id}/publication"))
            .header("if-match", "*")
            .json(&json!({"published": false})),
    )
    .await;
    assert_eq!(status, 200);
    let (status, _) = send(public(&api, a, "sign-in", &right)).await;
    assert_eq!(status, 404);
    let entrance = format!("{SITE}/entrance");
    assert_eq!(send(api.anonymous(Method::GET, a, &entrance)).await.0, 404);
    assert_eq!(
        send(api.request(Method::GET, a, &entrance)).await.0,
        200,
        "admin preview"
    );
}

#[tokio::test]
async fn the_portal_password_asks_for_the_second_factor_of_the_account() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    portal(&api, a, "authenticated", false).await;
    let member = db
        .add_member_with(a, TenantRole::Member, AccountType::External)
        .await;
    let codes = infra::mfa::generate_backup_codes();
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let (ciphertext, nonce) = common::data_cipher()
        .encrypt(member.account_id.as_bytes(), b"12345678901234567890")
        .unwrap();
    assert!(
        infra::mfa::start_enrollment(&mut tx, member.account_id, &ciphertext, &nonce)
            .await
            .unwrap()
    );
    assert!(
        infra::mfa::enable(&mut tx, member.account_id, 1, &codes)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();

    let sign_in = |code: Option<&str>, password: &str| {
        let mut body = json!({"email": member.email, "password": password});
        if let Some(code) = code {
            body["code"] = json!(code);
        }
        send_for_session(public(&api, a, "sign-in", &body))
    };
    let (status, body, browser) = sign_in(None, &member.password).await;
    assert_problem(status, &body, 401, "auth.code_required");
    assert!(browser.is_none());
    let (status, body, browser) = sign_in(Some("abcdefghjkmnpqrstuvw"), &member.password).await;
    assert_problem(status, &body, 401, "auth.invalid_code");
    assert!(browser.is_none());
    // A wrong password says nothing about the second factor.
    let (status, body, _) = sign_in(Some(&codes[0]), "wrong password!!").await;
    assert_problem(status, &body, 401, "auth.invalid_credentials");
    let (status, body, browser) = sign_in(Some(&codes[0]), &member.password).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(open_site(&api, a, browser.as_ref()).await.0, 200);
}

#[tokio::test]
async fn an_external_account_resets_its_password_on_the_portal() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    portal(&api, a, "public", false).await;
    let external = db
        .add_member_with(a, TenantRole::Member, AccountType::External)
        .await;
    let internal = db.add_member(a, TenantRole::Member).await;

    assert_eq!(
        send(public(
            &api,
            a,
            "password-reset",
            &json!({"email": internal.email})
        ))
        .await
        .0,
        202
    );
    assert!(
        queued(&db, &internal.email).await.is_empty(),
        "internal members reset in the application"
    );
    let (status, _) = send(public(
        &api,
        a,
        "password-reset",
        &json!({"email": external.email}),
    ))
    .await;
    assert_eq!(status, 202);
    let token = last_link(&db, a, &external.email, "password_reset", "reset-password").await;
    let (status, body) = send(
        api.anonymous(Method::POST, a, "/api/v1/auth/password-reset/confirm")
            .json(&json!({"token": token, "password": "a brand new passphrase"})),
    )
    .await;
    assert_eq!(status, 204, "{body}");
    let (status, _) = send(public(
        &api,
        a,
        "sign-in",
        &json!({"email": external.email, "password": "a brand new passphrase"}),
    ))
    .await;
    assert_eq!(status, 200);
}

/// Every operation of the contract reached with a session (not the
/// portal's requester endpoints, not those used before signing in).
fn internal_operations() -> Vec<(Method, String)> {
    let contract: Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../openapi.json")).unwrap(),
    )
    .unwrap();
    let mut operations = Vec::new();
    for (path, item) in contract["paths"].as_object().unwrap() {
        if path.starts_with("/api/v1/portal/") {
            continue;
        }
        for (method, operation) in item.as_object().unwrap() {
            let Ok(method) = method.to_uppercase().parse::<Method>() else {
                continue;
            };
            // `security: [{}]`, or `[{}, {session}]`: reached without a session.
            let anonymous = operation["security"].as_array().is_some_and(|alternatives| {
                alternatives
                    .iter()
                    .any(|a| a.as_object().is_some_and(serde_json::Map::is_empty))
            });
            if anonymous {
                continue;
            }
            let mut concrete = String::new();
            let mut rest = path.as_str();
            while let Some(start) = rest.find('{') {
                let end = rest[start..].find('}').unwrap() + start;
                concrete.push_str(&rest[..start]);
                concrete.push_str(&Uuid::now_v7().to_string());
                rest = &rest[end + 1..];
            }
            concrete.push_str(rest);
            operations.push((method, concrete));
        }
    }
    operations
}

#[tokio::test]
async fn an_external_session_is_refused_on_every_internal_route() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    portal(&api, a, "authenticated", false).await;
    let external = db
        .add_member_with(a, TenantRole::Member, AccountType::External)
        .await;
    // A session opened by the portal's own sign-in.
    let sign_in = json!({"email": external.email, "password": external.password});
    let (status, _, browser) = send_for_session(public(&api, a, "sign-in", &sign_in)).await;
    assert_eq!(status, 200);
    let browser = browser.unwrap();

    let operations = internal_operations();
    assert!(operations.len() > 150, "{} operations", operations.len());
    let mut reached = Vec::new();
    for (method, path) in operations {
        let mut request = by(&api, a, &browser, method.clone(), &path);
        if method != Method::GET && method != Method::DELETE {
            request = request.json(&json!({}));
        }
        let response = request.send().await.unwrap();
        let status = response.status().as_u16();
        if status != 403 {
            reached.push(format!("{method} {path}: {status}"));
        }
    }
    assert!(
        reached.is_empty(),
        "an external session got through:\n{}",
        reached.join("\n")
    );
    // The portal still answers it.
    assert_eq!(open_site(&api, a, Some(&browser)).await.0, 200);
}
