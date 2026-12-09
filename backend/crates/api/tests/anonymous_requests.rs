//! Integration tests of requests without an account on portals (L13-US05)
//! on real PostgreSQL, Valkey and the job queue: a request sent with an
//! email and a solved captcha, its tracking link emailed, then opening and
//! commenting the one ticket of the link; the honeypot, the captcha, the
//! limits per address and per email; the tickets attached to the account
//! that proves the email; an erased requester's links revoked; other
//! portals and tenants kept out.

#![allow(clippy::unwrap_used)]

mod common;

use common::{TestApi, json, multi};
use infra::accounts::{AccountType, TenantRole};
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

const SITE: &str = "/api/v1/portal/it-support";

async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
    json(request.send().await.unwrap()).await
}

fn assert_problem(status: u16, body: &Value, expected_status: u16, code: &str) {
    assert_eq!(status, expected_status, "{body}");
    assert_eq!(body["code"], code, "{body}");
}

/// An API asking little work of the captcha (a debug build hashes slowly),
/// taking `limit` requests an hour per address and per email.
async fn start(db: &TestDb, limit: u32) -> TestApi {
    common::start_with(db, multi(), move |state, settings| {
        api::app(
            state.with_captcha_difficulty(4).with_anonymous_limit(limit),
            settings,
        )
    })
    .await
}

/// A request by the tenant admin of `tenant`.
fn admin(api: &TestApi, tenant: &SeedTenant, method: Method, path: &str) -> reqwest::RequestBuilder {
    api.request(method, tenant, path).header("accept-language", "en")
}

/// A request without a session, from the address `ip`.
fn visitor(
    api: &TestApi,
    tenant: &SeedTenant,
    ip: &str,
    method: Method,
    path: &str,
) -> reqwest::RequestBuilder {
    api.anonymous(method, tenant, path)
        .header("x-forwarded-for", ip)
        .header("accept-language", "en")
}

fn doc(text: &str) -> Value {
    json!({"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": text}]}]})
}

fn find<'a>(items: &'a Value, key: &str, value: &str) -> &'a Value {
    items
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i[key] == value)
        .unwrap_or_else(|| panic!("no {key} = {value} in {items}"))
}

/// A unique email.
fn email(name: &str) -> String {
    format!("{name}-{}@client.example", infra::uuid::Uuid::now_v7().simple())
}

struct Setup {
    portal: String,
    project: String,
    /// The request type reporting bugs: summary, the required Application,
    /// the description.
    incident: String,
    application: String,
    directory: String,
}

/// The project SUP under a configuration with an Application list required
/// on bugs; a public portal on it with anonymous access, published, with an
/// incident request type.
async fn setup(api: &TestApi, tenant: &SeedTenant) -> Setup {
    let body = json!({"type": "project", "name": "Support", "key": "SUP"});
    let (status, node) = send(admin(api, tenant, Method::POST, "/api/v1/nodes").json(&body)).await;
    assert_eq!(status, 201, "{node}");
    let project = node["id"].as_str().unwrap().to_owned();
    let (status, config) = send(
        admin(api, tenant, Method::POST, "/api/v1/project-configs")
            .json(&json!({"nameTranslations": {"en": "Software"}})),
    )
    .await;
    assert_eq!(status, 201, "{config}");
    let config = config["id"].as_str().unwrap().to_owned();
    let (_, types) = send(admin(
        api,
        tenant,
        Method::GET,
        &format!("/api/v1/project-configs/{config}/issue-types"),
    ))
    .await;
    let bug = find(&types["items"], "key", "bug")["id"].clone();
    let fields = format!("/api/v1/project-configs/{config}/fields");
    let (status, application) = send(admin(api, tenant, Method::POST, &fields).json(&json!({
        "key": "application",
        "labelTranslations": {"en": "Application"},
        "kind": "single_select",
        "options": {"values": [{"labelTranslations": {"en": "Directory"}}, {"labelTranslations": {"en": "Mail"}}]},
        "issueTypeIds": [bug],
        "rules": [{"issueTypeId": bug, "statusId": null, "mode": "required"}],
    })))
    .await;
    assert_eq!(status, 201, "{application}");
    let (status, published) = send(
        admin(
            api,
            tenant,
            Method::POST,
            &format!("/api/v1/project-configs/{config}/publish"),
        )
        .header("if-match", "*"),
    )
    .await;
    assert_eq!(status, 200, "{published}");
    let (status, moved) = send(
        admin(
            api,
            tenant,
            Method::PUT,
            &format!("/api/v1/nodes/{project}/configuration"),
        )
        .json(&json!({"configId": config})),
    )
    .await;
    assert_eq!(status, 200, "{moved}");
    let (status, portal) = send(admin(api, tenant, Method::POST, "/api/v1/portals").json(&json!({
        "name": "IT support", "slug": "it-support", "projectId": project,
        "visibility": "public", "anonymousEnabled": true
    })))
    .await;
    assert_eq!(status, 201, "{portal}");
    let portal = portal["id"].as_str().unwrap().to_owned();
    let application_id = application["id"].as_str().unwrap().to_owned();
    let (status, incident) = send(
        admin(
            api,
            tenant,
            Method::POST,
            &format!("/api/v1/portals/{portal}/request-types"),
        )
        .json(&json!({
            "nameTranslations": {"en": "Report an incident"},
            "icon": "report",
            "issueTypeId": bug,
            "fields": [
                {"builtin": "summary", "required": true},
                {"fieldId": application_id, "required": true},
                {"builtin": "description"}
            ]
        })),
    )
    .await;
    assert_eq!(status, 201, "{incident}");
    let (status, _) = send(
        admin(
            api,
            tenant,
            Method::PUT,
            &format!("/api/v1/portals/{portal}/publication"),
        )
        .header("if-match", "*")
        .json(&json!({"published": true})),
    )
    .await;
    assert_eq!(status, 200);
    Setup {
        portal,
        project,
        incident: incident["id"].as_str().unwrap().to_owned(),
        directory: application["options"]["values"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned(),
        application: application_id,
    }
}

/// Turns the anonymous access of the portal on or off.
async fn set_anonymous(api: &TestApi, tenant: &SeedTenant, s: &Setup, on: bool) {
    let body = json!({
        "name": "IT support", "slug": "it-support", "projectId": s.project,
        "visibility": "public", "anonymousEnabled": on
    });
    let (status, changed) = send(
        admin(api, tenant, Method::PUT, &format!("/api/v1/portals/{}", s.portal))
            .header("if-match", "*")
            .json(&body),
    )
    .await;
    assert_eq!(status, 200, "{changed}");
}

fn mailbox(s: &Setup, summary: &str) -> Value {
    json!({
        "requestTypeId": s.incident,
        "summary": summary,
        "description": doc("Since this morning."),
        "fields": {s.application.clone(): s.directory}
    })
}

/// A challenge from `ip`, solved.
async fn solved(api: &TestApi, tenant: &SeedTenant, ip: &str) -> Value {
    let (status, challenge) = send(visitor(api, tenant, ip, Method::GET, &format!("{SITE}/captcha"))).await;
    assert_eq!(status, 200, "{challenge}");
    assert_eq!(challenge["algorithm"], "SHA-256");
    let difficulty = u8::try_from(challenge["difficulty"].as_u64().unwrap()).unwrap();
    let nonce = infra::captcha::solve(challenge["salt"].as_str().unwrap(), difficulty);
    json!({"id": challenge["id"], "nonce": nonce})
}

/// Sends the anonymous request `request` of `email` from `ip`, with a
/// solved captcha.
async fn submit(api: &TestApi, tenant: &SeedTenant, ip: &str, email: &str, request: &Value) -> (u16, Value) {
    let captcha = solved(api, tenant, ip).await;
    send(
        visitor(
            api,
            tenant,
            ip,
            Method::POST,
            &format!("{SITE}/anonymous-requests"),
        )
        .json(&json!({"email": email, "website": "", "captcha": captcha, "request": request})),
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

/// Dispatches the outbox events of `tenant` as the worker does: the
/// requesters' emails are queued, and stay in the queue to be read.
async fn dispatch(db: &TestDb, tenant: &SeedTenant) {
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let events: Vec<infra::uuid::Uuid> = infra::sqlx::query_scalar(
        "SELECT id FROM outbox_event WHERE processed_at IS NULL ORDER BY created_at, id",
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    let link = |slug: &str, path: &str| Some(format!("https://{slug}.example.test/{path}"));
    for event in events {
        infra::notifications::dispatch(&mut tx, event, &link)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
}

/// The token of the tracking link last emailed to `to`, once the events
/// are dispatched.
async fn tracking_token(db: &TestDb, tenant: &SeedTenant, to: &str) -> String {
    dispatch(db, tenant).await;
    let emails = queued(db, to).await;
    let message = emails.last().unwrap_or_else(|| panic!("no email to {to}"));
    assert_eq!(message["type"], "portal_notice", "{message}");
    let text = message["text"].as_str().unwrap();
    let prefix = format!(
        "https://{}.example.test/portal/it-support/track?token=",
        tenant.slug
    );
    let start = text
        .find(&prefix)
        .unwrap_or_else(|| panic!("{text} has no {prefix}…"))
        + prefix.len();
    text[start..].split_whitespace().next().unwrap().to_owned()
}

fn tracking(api: &TestApi, tenant: &SeedTenant, path: &str, body: &Value) -> reqwest::RequestBuilder {
    visitor(
        api,
        tenant,
        "198.51.100.1",
        Method::POST,
        &format!("{SITE}/tracking{path}"),
    )
    .json(body)
}

#[tokio::test]
async fn an_anonymous_request_is_received_and_followed_through_its_link() {
    let db = TestDb::new().await;
    let api = start(&db, 5).await;
    let a = &db.tenant_a;
    let s = setup(&api, a).await;
    let requester = email("m.roche");

    // Received: the answer names the ticket, the link goes by email only.
    let (status, receipt) = submit(
        &api,
        a,
        "203.0.113.1",
        &format!("  {}  ", requester.to_uppercase()),
        &mailbox(&s, "I cannot open my mailbox"),
    )
    .await;
    assert_eq!(status, 201, "{receipt}");
    assert_eq!(receipt, json!({"key": "SUP-1", "email": requester}));
    let token = tracking_token(&db, a, &requester).await;
    let emails = queued(&db, &requester).await;
    // The acknowledgment, in the language of the browser (L13-US06).
    assert_eq!(emails.len(), 1);
    assert_eq!(emails[0]["subject"], "Request SUP-1 received · IT support");

    // The team sees a ticket without reporter, sent by that email.
    let (status, ticket) = send(admin(&api, a, Method::GET, "/api/v1/issues/SUP-1")).await;
    assert_eq!(status, 200, "{ticket}");
    assert_eq!(ticket["reporter"], Value::Null);
    assert_eq!(ticket["anonymousRequester"], json!({"email": requester}));
    let (_, activity) = send(admin(&api, a, Method::GET, "/api/v1/issues/SUP-1/activity")).await;
    assert_eq!(activity["items"][0]["action"], "created");
    assert_eq!(activity["items"][0]["origin"], "portal");

    // The team writes an internal note and a public answer.
    for (text, visibility) in [("Looks like the proxy.", "internal"), ("We are on it.", "public")] {
        let (status, written) = send(
            admin(&api, a, Method::POST, "/api/v1/issues/SUP-1/comments")
                .json(&json!({"content": doc(text), "visibility": visibility})),
        )
        .await;
        assert_eq!(status, 201, "{written}");
    }

    // The link opens the request: public status and comments only.
    let (status, tracked) = send(tracking(&api, a, "", &json!({"token": token}))).await;
    assert_eq!(status, 200, "{tracked}");
    assert_eq!(tracked["email"], requester);
    let request = &tracked["request"];
    assert_eq!(request["key"], "SUP-1");
    assert_eq!(request["status"]["label"], "Received");
    assert_eq!(request["descriptionHtml"], "<p>Since this morning.</p>");
    let comments = request["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 1, "{request}");
    assert_eq!(comments[0]["html"], "<p>We are on it.</p>");
    assert_eq!(comments[0]["mine"], false);
    assert!(
        !tracked.to_string().contains("proxy"),
        "the internal note stays inside"
    );

    // The requester answers through the link; the team reads who wrote it.
    let (status, answer) = send(tracking(
        &api,
        a,
        "/comments",
        &json!({"token": token, "content": doc("Thanks!")}),
    ))
    .await;
    assert_eq!(status, 201, "{answer}");
    assert_eq!(answer["mine"], true);
    assert_eq!(answer["author"], requester);
    let (status, refused) = send(tracking(
        &api,
        a,
        "/comments",
        &json!({"token": token, "content": doc("")}),
    ))
    .await;
    assert_problem(status, &refused, 400, "validation_failed");
    let (_, team) = send(admin(&api, a, Method::GET, "/api/v1/issues/SUP-1/comments")).await;
    let thanks = find(&team, "contentHtml", "<p>Thanks!</p>");
    assert_eq!(thanks["visibility"], "public");
    assert_eq!(thanks["author"], Value::Null);
    assert_eq!(thanks["anonymousRequester"], json!({"email": requester}));
    let (_, activity) = send(admin(&api, a, Method::GET, "/api/v1/issues/SUP-1/activity")).await;
    let commented = find(&activity["items"], "action", "comment_created");
    assert_eq!(commented["origin"], "portal");

    // The team's public answer was emailed with a new link of its own
    // (L13-US06); the internal note and the requester's comment were not.
    let answered_token = tracking_token(&db, a, &requester).await;
    let emails = queued(&db, &requester).await;
    assert_eq!(emails.len(), 2, "{emails:?}");
    assert_eq!(emails[1]["subject"], "New reply on SUP-1 · IT support");
    assert!(emails[1]["text"].as_str().unwrap().contains("We are on it."));
    assert_ne!(answered_token, token);
    let (status, tracked) = send(tracking(&api, a, "", &json!({"token": answered_token}))).await;
    assert_eq!(status, 200, "{tracked}");
    assert_eq!(tracked["request"]["key"], "SUP-1");

    // A second request: its own link, which opens it and nothing else.
    let (status, second) = submit(&api, a, "203.0.113.1", &requester, &mailbox(&s, "Printer")).await;
    assert_eq!(status, 201, "{second}");
    let second_token = tracking_token(&db, a, &requester).await;
    assert_ne!(second_token, token);
    let (_, tracked) = send(tracking(&api, a, "", &json!({"token": second_token}))).await;
    assert_eq!(tracked["request"]["key"], "SUP-2");
    assert_eq!(tracked["request"]["comments"], json!([]));
    let (_, tracked) = send(tracking(&api, a, "", &json!({"token": token}))).await;
    assert_eq!(tracked["request"]["key"], "SUP-1");

    // A tampered token, or one from another tenant, opens nothing.
    let mut tampered = token.clone();
    tampered.replace_range(0..1, if token.starts_with('A') { "B" } else { "A" });
    for bad in [tampered.as_str(), "", "not-a-token"] {
        let (status, refused) = send(tracking(&api, a, "", &json!({"token": bad}))).await;
        assert_problem(status, &refused, 403, "portal.tracking_link_invalid");
    }
    let b = &db.tenant_b;
    setup(&api, b).await;
    let (status, refused) = send(tracking(&api, b, "", &json!({"token": token}))).await;
    assert_problem(status, &refused, 403, "portal.tracking_link_invalid");
    let (status, refused) = send(tracking(
        &api,
        b,
        "/comments",
        &json!({"token": token, "content": doc("Hello")}),
    ))
    .await;
    assert_problem(status, &refused, 403, "portal.tracking_link_invalid");
}

#[tokio::test]
async fn anonymous_requests_need_the_option_a_solved_captcha_and_an_empty_honeypot() {
    let db = TestDb::new().await;
    let api = start(&db, 5).await;
    let a = &db.tenant_a;
    let s = setup(&api, a).await;
    let ip = "203.0.113.2";
    let requester = email("bot");
    let path = format!("{SITE}/anonymous-requests");

    // Without the portal's option: no challenge, no request.
    set_anonymous(&api, a, &s, false).await;
    let (status, refused) = send(visitor(&api, a, ip, Method::GET, &format!("{SITE}/captcha"))).await;
    assert_problem(status, &refused, 403, "portal.anonymous_disabled");
    let body =
        json!({"email": requester, "captcha": {"id": "x", "nonce": "1"}, "request": mailbox(&s, "Spam")});
    let (status, refused) = send(visitor(&api, a, ip, Method::POST, &path).json(&body)).await;
    assert_problem(status, &refused, 403, "portal.anonymous_disabled");
    set_anonymous(&api, a, &s, true).await;

    // A filled honeypot is rejected, whatever the rest.
    let captcha = solved(&api, a, ip).await;
    let body = json!({"email": requester, "website": "http://spam.example", "captcha": captcha, "request": mailbox(&s, "Spam")});
    let (status, refused) = send(visitor(&api, a, ip, Method::POST, &path).json(&body)).await;
    assert_problem(status, &refused, 400, "portal.submission_rejected");

    // A wrong solution, an unknown challenge, a challenge used twice.
    let captcha = solved(&api, a, ip).await;
    let body = json!({"email": requester, "captcha": {"id": "unknown", "nonce": "1"}, "request": mailbox(&s, "Spam")});
    let (status, refused) = send(visitor(&api, a, ip, Method::POST, &path).json(&body)).await;
    assert_problem(status, &refused, 400, "captcha.invalid");
    let (status, challenge) = send(visitor(&api, a, ip, Method::GET, &format!("{SITE}/captcha"))).await;
    assert_eq!(status, 200);
    let salt = challenge["salt"].as_str().unwrap();
    let wrong_nonce = (0u64..)
        .map(|n| n.to_string())
        .find(|n| !infra::captcha::solves(salt, n, 4))
        .unwrap();
    let body = json!({"email": requester, "captcha": {"id": challenge["id"], "nonce": wrong_nonce}, "request": mailbox(&s, "Spam")});
    let (status, refused) = send(visitor(&api, a, ip, Method::POST, &path).json(&body)).await;
    assert_problem(status, &refused, 400, "captcha.invalid");
    let body = json!({"email": requester, "captcha": captcha, "request": mailbox(&s, "Mailbox")});
    let (status, accepted) = send(visitor(&api, a, ip, Method::POST, &path).json(&body)).await;
    assert_eq!(status, 201, "{accepted}");
    let (status, refused) = send(visitor(&api, a, ip, Method::POST, &path).json(&body)).await;
    assert_problem(status, &refused, 400, "captcha.invalid");

    // The email and the form are checked as for any request.
    let (status, refused) = submit(&api, a, ip, "not an email", &mailbox(&s, "Mailbox")).await;
    assert_problem(status, &refused, 400, "validation_failed");
    assert_eq!(refused["errors"][0]["field"], "email");
    let incomplete = json!({"requestTypeId": s.incident, "summary": "Mailbox"});
    let (status, refused) = submit(&api, a, ip, &requester, &incomplete).await;
    assert_problem(status, &refused, 400, "validation_failed");
    assert_eq!(
        refused["errors"][0]["field"],
        format!("request.fields.{}", s.application)
    );
    // Neither rejection made a ticket.
    let (_, ticket) = send(admin(&api, a, Method::GET, "/api/v1/issues/SUP-2")).await;
    assert_eq!(ticket["code"], "not_found", "{ticket}");
}

#[tokio::test]
async fn requests_are_limited_per_address_and_per_email() {
    let db = TestDb::new().await;
    let api = start(&db, 2).await;
    let a = &db.tenant_a;
    let s = setup(&api, a).await;
    let first = email("first");
    let second = email("second");

    // Two from an email, from two addresses: the email has had its share.
    for ip in ["203.0.113.10", "203.0.113.11"] {
        let (status, receipt) = submit(&api, a, ip, &first, &mailbox(&s, "Mailbox")).await;
        assert_eq!(status, 201, "{receipt}");
    }
    let (status, refused) = submit(&api, a, "203.0.113.12", &first, &mailbox(&s, "Mailbox")).await;
    assert_problem(status, &refused, 429, "too_many_requests");
    // Another email from a fresh address goes through.
    let (status, receipt) = submit(&api, a, "203.0.113.12", &second, &mailbox(&s, "Mailbox")).await;
    assert_eq!(status, 201, "{receipt}");

    // Two from an address: the address has had its share, whatever the email.
    let (status, receipt) = submit(&api, a, "203.0.113.12", &email("third"), &mailbox(&s, "Mailbox")).await;
    assert_eq!(status, 201, "{receipt}");
    let (status, refused) = submit(&api, a, "203.0.113.12", &email("fourth"), &mailbox(&s, "Mailbox")).await;
    assert_problem(status, &refused, 429, "too_many_requests");

    // Rejected requests do not count: a corrected form goes through.
    let incomplete = json!({"requestTypeId": s.incident, "summary": "Mailbox"});
    let ip = "203.0.113.13";
    for _ in 0..3 {
        let (status, refused) = submit(&api, a, ip, &second, &incomplete).await;
        assert_problem(status, &refused, 400, "validation_failed");
    }
    let (status, receipt) = submit(&api, a, ip, &second, &mailbox(&s, "Mailbox")).await;
    assert_eq!(status, 201, "{receipt}");
    // Now the email has had its share.
    let (status, refused) = submit(&api, a, ip, &second, &mailbox(&s, "Mailbox")).await;
    assert_problem(status, &refused, 429, "too_many_requests");
}

#[tokio::test]
async fn proving_the_email_attaches_the_requests_to_its_account() {
    let db = TestDb::new().await;
    let api = start(&db, 5).await;
    let a = &db.tenant_a;
    let s = setup(&api, a).await;
    let ip = "203.0.113.20";

    // An invitation accepted with the email of an anonymous requester.
    let invitee = email("p.durand");
    let (status, _) = submit(&api, a, ip, &invitee, &mailbox(&s, "Mailbox")).await;
    assert_eq!(status, 201);
    let (status, link) = send(tracking(
        &api,
        a,
        "/comments",
        &json!({
            "token": tracking_token(&db, a, &invitee).await,
            "content": doc("Any news?")
        }),
    ))
    .await;
    assert_eq!(status, 201, "{link}");
    let (status, invitation) = send(
        admin(
            &api,
            a,
            Method::POST,
            &format!("/api/v1/portals/{}/invitations", s.portal),
        )
        .json(&json!({"email": invitee})),
    )
    .await;
    assert_eq!(status, 201, "{invitation}");
    let message = queued(&db, &invitee).await.last().unwrap().clone();
    assert_eq!(message["type"], "portal_invitation");
    let token = message["link"]
        .as_str()
        .unwrap()
        .split("token=")
        .nth(1)
        .unwrap()
        .to_owned();
    let accept = json!({"token": token, "displayName": "Paul Durand", "password": "a long passphrase"});
    let (status, entry) = send(
        api.anonymous(Method::POST, a, &format!("{SITE}/invitation/accept"))
            .json(&accept),
    )
    .await;
    assert_eq!(status, 200, "{entry}");
    let (_, ticket) = send(admin(&api, a, Method::GET, "/api/v1/issues/SUP-1")).await;
    assert_eq!(ticket["reporter"]["name"], "Paul Durand", "{ticket}");
    // Still known as sent without an account.
    assert_eq!(ticket["anonymousRequester"], json!({"email": invitee}));
    let (_, comments) = send(admin(&api, a, Method::GET, "/api/v1/issues/SUP-1/comments")).await;
    let news = find(&comments, "contentHtml", "<p>Any news?</p>");
    assert_eq!(news["author"]["name"], "Paul Durand");
    let (_, activity) = send(admin(&api, a, Method::GET, "/api/v1/issues/SUP-1/activity")).await;
    let changed = activity["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["field"] == "reporter")
        .unwrap_or_else(|| panic!("no reporter change in {activity}"));
    assert_eq!(changed["origin"], "portal");

    // A member opening a link sent to their email: the link proves it.
    let member = db
        .add_member_with(a, TenantRole::Member, AccountType::External)
        .await;
    let (status, _) = submit(&api, a, ip, &member.email, &mailbox(&s, "Printer")).await;
    assert_eq!(status, 201);
    let (_, ticket) = send(admin(&api, a, Method::GET, "/api/v1/issues/SUP-2")).await;
    assert_eq!(ticket["reporter"], Value::Null, "not before the link is opened");
    let token = tracking_token(&db, a, &member.email).await;
    let (status, tracked) = send(tracking(&api, a, "", &json!({"token": token}))).await;
    assert_eq!(status, 200, "{tracked}");
    let (_, ticket) = send(admin(&api, a, Method::GET, "/api/v1/issues/SUP-2")).await;
    assert_eq!(
        ticket["reporter"]["id"],
        member.account_id.to_string(),
        "{ticket}"
    );
    // The link keeps working.
    let (status, _) = send(tracking(&api, a, "", &json!({"token": token}))).await;
    assert_eq!(status, 200);

    // A suspended member gets nothing.
    let suspended = db
        .add_member_with(a, TenantRole::Member, AccountType::External)
        .await;
    infra::sqlx::query("UPDATE membership SET status = 'suspended' WHERE account_id = $1")
        .bind(suspended.account_id)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    let (status, _) = submit(&api, a, ip, &suspended.email, &mailbox(&s, "Badge")).await;
    assert_eq!(status, 201);
    let token = tracking_token(&db, a, &suspended.email).await;
    let (status, _) = send(tracking(&api, a, "", &json!({"token": token}))).await;
    assert_eq!(status, 200);
    let (_, ticket) = send(admin(&api, a, Method::GET, "/api/v1/issues/SUP-3")).await;
    assert_eq!(ticket["reporter"], Value::Null);
}

#[tokio::test]
async fn tenant_admins_erase_an_anonymous_requester_and_its_links() {
    let db = TestDb::new().await;
    let api = start(&db, 5).await;
    let a = &db.tenant_a;
    let s = setup(&api, a).await;
    let requester = email("erase-me");
    let (status, _) = submit(&api, a, "203.0.113.30", &requester, &mailbox(&s, "Mailbox")).await;
    assert_eq!(status, 201);
    let token = tracking_token(&db, a, &requester).await;
    let erasure = "/api/v1/tenant/anonymous-requesters/erasure";

    // Members who are not tenant admins cannot.
    let member = db
        .add_member_with(a, TenantRole::Member, AccountType::Internal)
        .await;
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
    let (status, refused) = send(
        api.anonymous(Method::POST, a, erasure)
            .header("cookie", format!("mlbpp_session={}", session.token))
            .header("x-csrf-token", &session.session.csrf_token)
            .json(&json!({"email": requester})),
    )
    .await;
    assert_problem(status, &refused, 403, "forbidden");

    let (status, refused) = send(admin(&api, a, Method::POST, erasure).json(&json!({"email": "nope"}))).await;
    assert_problem(status, &refused, 400, "validation_failed");
    // Not in another tenant.
    let (status, refused) =
        send(admin(&api, &db.tenant_b, Method::POST, erasure).json(&json!({"email": requester}))).await;
    assert_problem(status, &refused, 404, "not_found");

    let (status, _) =
        send(admin(&api, a, Method::POST, erasure).json(&json!({"email": requester.to_uppercase()}))).await;
    assert_eq!(status, 204);
    let (status, refused) = send(tracking(&api, a, "", &json!({"token": token}))).await;
    assert_problem(status, &refused, 403, "portal.tracking_link_invalid");
    let (_, ticket) = send(admin(&api, a, Method::GET, "/api/v1/issues/SUP-1")).await;
    assert_eq!(ticket["anonymousRequester"], json!({"email": null}));
    assert!(!ticket.to_string().contains(&requester), "{ticket}");
    let (status, refused) =
        send(admin(&api, a, Method::POST, erasure).json(&json!({"email": requester}))).await;
    assert_problem(status, &refused, 404, "not_found");

    // The email may send requests again, as a new requester.
    let (status, receipt) = submit(&api, a, "203.0.113.30", &requester, &mailbox(&s, "Again")).await;
    assert_eq!(status, 201, "{receipt}");
}
