//! Integration tests of the emails to requesters (L13-US06) on real
//! PostgreSQL, Valkey, the job queue and the mail catcher (Mailpit): a
//! tenant admin reads, writes, previews and resets the templates of a
//! portal, plain or rich text, sanitized; a requester hears of their
//! request's acknowledgment, public status changes and public comments,
//! never of internal comments nor of their own, through the portal's
//! template in their language; other tenants and members kept out.

#![allow(clippy::unwrap_used)]

mod common;

use common::{TestApi, json, multi};
use infra::accounts::{AccountType, TenantRole};
use infra::uuid::Uuid;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

type Session = (String, String);

const REQUESTS: &str = "/api/v1/portal/it-support/requests";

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

fn by(
    api: &TestApi,
    tenant: &SeedTenant,
    session: &Session,
    method: Method,
    path: &str,
) -> reqwest::RequestBuilder {
    api.anonymous(method, tenant, path)
        .header("cookie", format!("mlbpp_session={}", session.0))
        .header("x-csrf-token", &session.1)
        .header("accept-language", "en")
}

/// A member of `tenant` with `role` and a session: their account and email.
async fn member(
    db: &TestDb,
    api: &TestApi,
    tenant: &SeedTenant,
    role: TenantRole,
    account_type: AccountType,
) -> (Uuid, String, Session) {
    let added = db.add_member_with(tenant, role, account_type).await;
    let settings = common::session_settings();
    let opened = infra::sessions::SessionStore::new(
        api.valkey.clone(),
        api.key_prefix.clone(),
        infra::sessions::SessionLifetime {
            idle: settings.idle,
            max_age: settings.max_age,
        },
    )
    .create(added.account_id, tenant.id)
    .await
    .unwrap();
    (
        added.account_id,
        added.email,
        (opened.token, opened.session.csrf_token),
    )
}

fn find<'a>(items: &'a Value, key: &str, value: &str) -> &'a Value {
    items
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i[key] == value)
        .unwrap_or_else(|| panic!("no {key} = {value} in {items}"))
}

fn doc(text: &str) -> Value {
    json!({"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": text}]}]})
}

/// The project SUP under its own published configuration, and a public
/// portal on it, published, with a request type of bugs (summary only): the
/// portal's id and the request type's.
async fn setup(api: &TestApi, tenant: &SeedTenant) -> (String, String) {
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
    // A change, so that there is a draft to publish.
    let (status, notes) = send(
        admin(
            api,
            tenant,
            Method::POST,
            &format!("/api/v1/project-configs/{config}/fields"),
        )
        .json(&json!({"key": "notes", "labelTranslations": {"en": "Notes"}, "kind": "short_text", "allTypes": true})),
    )
    .await;
    assert_eq!(status, 201, "{notes}");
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
        "name": "IT support", "slug": "it-support", "projectId": project, "visibility": "public"
    })))
    .await;
    assert_eq!(status, 201, "{portal}");
    let portal = portal["id"].as_str().unwrap().to_owned();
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
            "fields": [{"builtin": "summary", "required": true}]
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
    (portal, incident["id"].as_str().unwrap().to_owned())
}

fn templates(portal: &str) -> String {
    format!("/api/v1/portals/{portal}/email-templates")
}

fn text_template(subject: &str, body: &str) -> Value {
    json!({
        "format": "text",
        "subjectTranslations": {"fr": subject, "en": subject},
        "bodyTranslations": {"fr": body, "en": body},
    })
}

/// The codes of a validation problem, by field.
fn field_codes(problem: &Value) -> Vec<(String, String)> {
    problem["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["field"].as_str().unwrap().to_owned(),
                e["code"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[tokio::test]
async fn tenant_admins_write_preview_and_reset_the_templates_of_a_portal() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let (portal, _) = setup(&api, a).await;
    let path = templates(&portal);

    // The defaults, one per email, until the portal writes its own.
    let (status, listed) = send(admin(&api, a, Method::GET, &path)).await;
    assert_eq!(status, 200, "{listed}");
    let notices: Vec<&Value> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| &t["notice"])
        .collect();
    assert_eq!(notices, vec!["received", "status_changed", "commented"]);
    let commented = &listed["items"][2];
    assert_eq!(commented["customized"], false);
    assert_eq!(commented["format"], "text");
    assert_eq!(commented["updatedAt"], Value::Null);
    assert_eq!(
        commented["variables"],
        json!(["portal", "key", "summary", "status", "comment"])
    );
    assert!(
        commented["bodyTranslations"]["en"]
            .as_str()
            .unwrap()
            .contains("{{comment}}")
    );

    // Its own plain text template.
    let mine = text_template("Got {{ key }}", "Hello,\n\nWe have {{key}} « {{summary}} ».");
    let (status, saved) = send(admin(&api, a, Method::PUT, &format!("{path}/received")).json(&mine)).await;
    assert_eq!(status, 200, "{saved}");
    assert_eq!(saved["customized"], true);
    assert_eq!(saved["subjectTranslations"]["en"], "Got {{ key }}");
    assert!(saved["updatedAt"].is_string());

    // Both languages, the email's variables, one-line subjects.
    let (status, refused) = send(
        admin(&api, a, Method::PUT, &format!("{path}/received")).json(&json!({
            "format": "text",
            "subjectTranslations": {"fr": "Reçue\n{{key}}", "en": "Got {{comment}}"},
            "bodyTranslations": {"fr": "Bonjour"},
        })),
    )
    .await;
    assert_problem(status, &refused, 400, "validation_failed");
    assert_eq!(
        field_codes(&refused),
        vec![
            ("subjectTranslations.fr".to_owned(), "invalid".to_owned()),
            ("subjectTranslations.en".to_owned(), "unknown_variable".to_owned()),
            ("bodyTranslations.en".to_owned(), "required".to_owned()),
        ]
    );
    // Rich text outside the editor's allow-list is refused, not stored.
    let (status, refused) = send(
        admin(&api, a, Method::PUT, &format!("{path}/commented")).json(&json!({
            "format": "rich",
            "subjectTranslations": {"fr": "Réponse", "en": "Reply"},
            "bodyTranslations": {
                "fr": {"type": "doc", "content": [{"type": "script", "text": "alert(1)"}]},
                "en": doc("{{comment}}"),
            },
        })),
    )
    .await;
    assert_problem(status, &refused, 400, "validation_failed");
    assert_eq!(
        field_codes(&refused),
        vec![("bodyTranslations.fr".to_owned(), "invalid".to_owned())]
    );
    // No such email.
    let (status, refused) = send(admin(&api, a, Method::PUT, &format!("{path}/archived")).json(&mine)).await;
    assert_eq!(status, 404, "{refused}");

    // A rich text template: marks and links kept, read back as written.
    let rich = json!({"type": "doc", "content": [
        {"type": "paragraph", "content": [
            {"type": "text", "text": "Reply on {{key}}", "marks": [{"type": "bold"}]},
            {"type": "text", "text": " (help)", "marks": [{"type": "link", "attrs": {"href": "https://help.example.org"}}]}
        ]},
        {"type": "blockquote", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "{{comment}}"}]}]}
    ]});
    let body = json!({
        "format": "rich",
        "subjectTranslations": {"fr": "Réponse sur {{key}}", "en": "Reply on {{key}}"},
        "bodyTranslations": {"fr": rich, "en": rich},
    });
    let (status, saved) = send(admin(&api, a, Method::PUT, &format!("{path}/commented")).json(&body)).await;
    assert_eq!(status, 200, "{saved}");
    assert_eq!(saved["format"], "rich");
    assert_eq!(
        saved["bodyTranslations"]["en"]["content"][0]["content"][0]["text"],
        "Reply on {{key}}"
    );

    // Preview: made-up values, escaped text, the button and closing line.
    let mut preview = text_template("Got {{key}}", "<script>alert(1)</script> {{summary}}");
    preview["locale"] = json!("en");
    let (status, shown) =
        send(admin(&api, a, Method::POST, &format!("{path}/received/preview")).json(&preview)).await;
    assert_eq!(status, 200, "{shown}");
    assert_eq!(shown["subject"], "Got SUP-42");
    let html = shown["html"].as_str().unwrap();
    assert!(
        html.starts_with("<p>&lt;script&gt;alert(1)&lt;/script&gt; The printer does not print</p>"),
        "{html}"
    );
    assert!(
        html.contains(&format!(
            "<a href=\"https://{}.example.test/portal/it-support/requests/SUP-42\">View my request</a>",
            a.slug
        )),
        "{html}"
    );
    assert!(
        shown["text"]
            .as_str()
            .unwrap()
            .starts_with("<script>alert(1)</script> The printer")
    );
    let mut preview = body.clone();
    preview["locale"] = json!("fr");
    let (status, shown) =
        send(admin(&api, a, Method::POST, &format!("{path}/commented/preview")).json(&preview)).await;
    assert_eq!(status, 200, "{shown}");
    assert_eq!(shown["subject"], "Réponse sur SUP-42");
    let html = shown["html"].as_str().unwrap();
    assert!(
        html.starts_with(
            "<p><strong>Reply on SUP-42</strong><a href=\"https://help.example.org\" rel=\"noopener noreferrer nofollow\" \
             target=\"_blank\"> (help)</a></p><blockquote><p>Nous remplaçons la cartouche cet après-midi.</p></blockquote>"
        ),
        "{html}"
    );
    assert!(html.contains(">Voir ma demande</a>"), "{html}");
    preview["locale"] = json!("de");
    let (status, refused) =
        send(admin(&api, a, Method::POST, &format!("{path}/commented/preview")).json(&preview)).await;
    assert_problem(status, &refused, 400, "validation_failed");
    assert_eq!(refused["errors"][0]["field"], "locale");

    // Reset: the default is back.
    let (status, _) = send(admin(&api, a, Method::DELETE, &format!("{path}/received"))).await;
    assert_eq!(status, 204);
    let (status, _) = send(admin(&api, a, Method::DELETE, &format!("{path}/received"))).await;
    assert_eq!(status, 204);
    let (_, listed) = send(admin(&api, a, Method::GET, &path)).await;
    let customized: Vec<&Value> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| &t["customized"])
        .collect();
    assert_eq!(customized, vec![&json!(false), &json!(false), &json!(true)]);

    // Tenant admins only; another tenant knows no such portal.
    let (_, _, mate) = member(&db, &api, a, TenantRole::Member, AccountType::Internal).await;
    let (status, refused) = send(by(&api, a, &mate, Method::GET, &path)).await;
    assert_problem(status, &refused, 403, "forbidden");
    let (status, refused) =
        send(by(&api, a, &mate, Method::PUT, &format!("{path}/received")).json(&mine)).await;
    assert_problem(status, &refused, 403, "forbidden");
    let b = &db.tenant_b;
    let (status, refused) = send(admin(&api, b, Method::GET, &path)).await;
    assert_problem(status, &refused, 404, "not_found");
    let (status, refused) = send(admin(&api, b, Method::DELETE, &format!("{path}/commented"))).await;
    assert_problem(status, &refused, 404, "not_found");
    let (_, listed) = send(admin(&api, a, Method::GET, &path)).await;
    assert_eq!(
        listed["items"][2]["customized"], true,
        "untouched by the other tenant"
    );
}

/// Dispatches the outbox events of `tenant` as the worker does, then runs
/// the queued jobs, emails included: the number of emails to the requester
/// `to` queued by the dispatch.
async fn deliver(api: &TestApi, db: &TestDb, tenant: &SeedTenant, to: &str) -> i64 {
    let link = |slug: &str, path: &str| Some(format!("https://{slug}.example.test/{path}"));
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let events: Vec<Uuid> = infra::sqlx::query_scalar(
        "SELECT id FROM outbox_event WHERE processed_at IS NULL ORDER BY created_at, id",
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    for event in events {
        infra::notifications::dispatch(&mut tx, event, &link)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    let queued: i64 = infra::sqlx::query_scalar(
        "SELECT count(*) FROM job WHERE kind = 'email.send' AND payload ->> 'to' = $1 \
         AND payload -> 'message' ->> 'type' = 'portal_notice'",
    )
    .bind(to)
    .fetch_one(&db.owner_pool)
    .await
    .unwrap();
    let jobs = worker::jobs::Jobs {
        mailer: infra::email::Mailer::new(
            &infra::config::Secret::new(testkit::smtp_url()),
            "Planner <noreply@example.org>",
        )
        .unwrap(),
        exports: infra::exports::ExportStore::new(api.valkey.clone(), api.key_prefix.clone()),
        storage: None,
        clamav: None,
        public_url: Some("https://{tenant}.example.test".to_owned()),
        events: None,
        automation_runs_per_hour: domain::automation::DEFAULT_RUNS_PER_HOUR,
    };
    let runner = worker::jobs::JobRunner::new(db.app_pool.clone());
    while runner.next_batch(&jobs).await == worker::Batch::Processed {}
    queued
}

/// The email the mail catcher caught for `to`, then forgotten.
async fn caught(to: &str) -> testkit::CaughtEmail {
    let email = testkit::caught_email(to).await;
    testkit::delete_caught_emails(to).await;
    email
}

#[tokio::test]
async fn a_requester_hears_of_their_request_through_the_portals_templates() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let (portal, incident) = setup(&api, a).await;
    let (_, email, me) = member(&db, &api, a, TenantRole::Member, AccountType::External).await;
    testkit::delete_caught_emails(&email).await;
    // The requester reads English; the tenant writes French.
    infra::sqlx::query("UPDATE account SET locale = 'en' WHERE email = $1")
        .bind(&email)
        .execute(&db.owner_pool)
        .await
        .unwrap();
    let path = templates(&portal);
    let (status, _) = send(
        admin(&api, a, Method::PUT, &format!("{path}/received")).json(&text_template(
            "We got {{key}}",
            "Hello,\n\n{{key}} « {{summary}} » reached {{portal}}: {{status}}.",
        )),
    )
    .await;
    assert_eq!(status, 200);

    // Acknowledged with the portal's template, in their language.
    let (status, submitted) = send(
        by(&api, a, &me, Method::POST, REQUESTS)
            .json(&json!({"requestTypeId": incident, "summary": "Printer <jammed>"})),
    )
    .await;
    assert_eq!(status, 201, "{submitted}");
    assert_eq!(deliver(&api, &db, a, &email).await, 1);
    let received = caught(&email).await;
    assert_eq!(received.subject, "We got SUP-1");
    assert!(
        received
            .text
            .contains("SUP-1 « Printer <jammed> » reached IT support: Received."),
        "{}",
        received.text
    );
    assert!(
        received.html.contains("SUP-1 « Printer &lt;jammed&gt; »"),
        "{}",
        received.html
    );
    let link = format!("https://{}.example.test/portal/it-support/requests/SUP-1", a.slug);
    assert!(received.text.contains(&link), "{}", received.text);
    assert!(
        received
            .text
            .contains("you sent this request on the IT support portal")
    );

    // A ticket the team creates in the project: no requester to tell.
    let (_, types) = send(admin(&api, a, Method::GET, "/api/v1/issues/SUP-1")).await;
    let (status, created) = send(
        admin(&api, a, Method::POST, "/api/v1/projects/SUP/issues")
            .json(&json!({"typeId": types["type"]["id"], "summary": "Internal"})),
    )
    .await;
    assert_eq!(status, 201, "{created}");
    assert_eq!(deliver(&api, &db, a, &email).await, 0);

    // An internal note: nothing; a public answer: the default template.
    let comment = |text: &str, visibility: &str| {
        admin(&api, a, Method::POST, "/api/v1/issues/SUP-1/comments")
            .json(&json!({"content": doc(text), "visibility": visibility}))
    };
    let (status, _) = send(comment("Looks like the proxy.", "internal")).await;
    assert_eq!(status, 201);
    assert_eq!(deliver(&api, &db, a, &email).await, 0);
    let (status, _) = send(comment("We are on it.", "public")).await;
    assert_eq!(status, 201);
    assert_eq!(deliver(&api, &db, a, &email).await, 1);
    let answered = caught(&email).await;
    assert_eq!(answered.subject, "New reply on SUP-1 · IT support");
    assert!(answered.text.contains("We are on it."), "{}", answered.text);
    assert!(!answered.text.contains("proxy"));

    // Their own comment: nothing.
    let (status, _) = send(
        by(&api, a, &me, Method::POST, &format!("{REQUESTS}/SUP-1/comments"))
            .json(&json!({"content": doc("Thanks!")})),
    )
    .await;
    assert_eq!(status, 201);
    assert_eq!(deliver(&api, &db, a, &email).await, 0);

    // The team starts it: the public label of the new status (the
    // default configuration's), never the internal one.
    let (status, offered) = send(admin(&api, a, Method::GET, "/api/v1/issues/SUP-1/transitions")).await;
    assert_eq!(status, 200, "{offered}");
    let start = find(&offered, "name", "Start")["id"].clone();
    let (status, started) = send(
        admin(&api, a, Method::POST, "/api/v1/issues/SUP-1/transitions")
            .header("if-match", "*")
            .json(&json!({"transitionId": start})),
    )
    .await;
    assert_eq!(status, 200, "{started}");
    assert_eq!(deliver(&api, &db, a, &email).await, 1);
    let moved = caught(&email).await;
    assert_eq!(moved.subject, "Request SUP-1: Being processed");
    assert!(moved.text.contains("is now: Being processed."), "{}", moved.text);
}
