//! Integration tests of requests on portals (L13-US03) on real PostgreSQL,
//! Valkey, S3 storage (SeaweedFS) and ClamAV: a requester signed in submits
//! a request from a form (idempotent), finds it among their requests with
//! the public label of its status, reads its public comments only and
//! comments in turn; forms enforced; files attached, scanned and
//! downloaded; other requesters' tickets, anonymous visitors and other
//! tenants kept out.

#![allow(clippy::unwrap_used)]

mod common;

use common::{TestApi, json, multi};
use infra::accounts::{AccountType, TenantRole};
use infra::uuid::Uuid;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

type Session = (String, String);

const SITE: &str = "/api/v1/portal/it-support";
const REQUESTS: &str = "/api/v1/portal/it-support/requests";

async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
    json(request.send().await.unwrap()).await
}

fn assert_problem(status: u16, body: &Value, expected_status: u16, code: &str) {
    assert_eq!(status, expected_status, "{body}");
    assert_eq!(body["code"], code, "{body}");
}

/// A request by the tenant admin of `tenant`.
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

/// A requester of `tenant`, external unless said otherwise, and a session.
async fn requester(
    db: &TestDb,
    api: &TestApi,
    tenant: &SeedTenant,
    account_type: AccountType,
) -> (Uuid, Session) {
    let account = db
        .add_member_with(tenant, TenantRole::Member, account_type)
        .await
        .account_id;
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
    (account, (opened.token, opened.session.csrf_token))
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

struct Setup {
    /// The request type reporting bugs: summary, the required Application,
    /// optional Notes, the description.
    incident: String,
    application: String,
    /// The first value of Application.
    directory: String,
    notes: String,
    reviewers: String,
    portal: String,
    project: String,
}

/// The project SUP under a configuration with an Application list required
/// on bugs, Notes and Reviewers for every type; a public portal on it,
/// published, with an incident request type.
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
    let (status, notes) = send(admin(api, tenant, Method::POST, &fields).json(
        &json!({"key": "notes", "labelTranslations": {"en": "Notes"}, "kind": "short_text", "allTypes": true}),
    ))
    .await;
    assert_eq!(status, 201, "{notes}");
    let (status, reviewers) = send(admin(api, tenant, Method::POST, &fields).json(
        &json!({"key": "reviewers", "labelTranslations": {"en": "Reviewers"}, "kind": "user", "allTypes": true}),
    ))
    .await;
    assert_eq!(status, 201, "{reviewers}");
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
    let notes_id = notes["id"].as_str().unwrap().to_owned();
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
                {"fieldId": notes_id},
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
        incident: incident["id"].as_str().unwrap().to_owned(),
        directory: application["options"]["values"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned(),
        application: application_id,
        notes: notes_id,
        reviewers: reviewers["id"].as_str().unwrap().to_owned(),
        portal,
        project,
    }
}

fn mailbox(s: &Setup) -> Value {
    json!({
        "requestTypeId": s.incident,
        "summary": "I cannot open my mailbox",
        "description": doc("Since this morning."),
        "fields": {s.application.clone(): s.directory, s.notes.clone(): "Outlook"}
    })
}

#[tokio::test]
async fn a_requester_submits_a_request_and_follows_it_with_the_team() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let s = setup(&api, a).await;
    let (account, me) = requester(&db, &api, a, AccountType::External).await;

    // Submitted once, whatever the retries.
    let submit = || {
        by(&api, a, &me, Method::POST, REQUESTS)
            .header("idempotency-key", "mailbox-1")
            .json(&mailbox(&s))
    };
    let (status, submitted) = send(submit()).await;
    assert_eq!(status, 201, "{submitted}");
    assert_eq!(submitted["key"], "SUP-1");
    assert_eq!(submitted["summary"], "I cannot open my mailbox");
    assert_eq!(submitted["descriptionHtml"], "<p>Since this morning.</p>");
    assert_eq!(submitted["status"]["category"], "todo");
    // The default configuration names it for requesters.
    assert_eq!(submitted["status"]["label"], "Received");
    assert_eq!(submitted["comments"], json!([]));
    let (status, replayed) = send(submit()).await;
    assert_eq!(status, 201);
    assert_eq!(replayed["key"], "SUP-1");

    // A ticket of the project, the requester its reporter, from the portal.
    let (status, ticket) = send(admin(&api, a, Method::GET, "/api/v1/issues/SUP-1")).await;
    assert_eq!(status, 200, "{ticket}");
    assert_eq!(ticket["reporter"]["id"], account.to_string());
    assert_eq!(ticket["externalReporter"], true);
    assert_eq!(ticket["type"]["key"], "bug");
    let notes = ticket["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["fieldId"] == s.notes.as_str())
        .unwrap();
    assert_eq!(notes["value"], "Outlook");
    let (_, activity) = send(admin(&api, a, Method::GET, "/api/v1/issues/SUP-1/activity")).await;
    assert_eq!(activity["items"][0]["action"], "created");
    assert_eq!(activity["items"][0]["origin"], "portal");

    // Only the tickets they reported there: not one the admin reported.
    let (status, created) = send(
        admin(&api, a, Method::POST, "/api/v1/projects/SUP/issues")
            .json(&json!({"typeId": ticket["type"]["id"], "summary": "Internal", "fields": {s.application.clone(): s.directory}})),
    )
    .await;
    assert_eq!(status, 201, "{created}");
    assert!(created.get("externalReporter").is_none(), "{created}");
    let (status, mine) = send(by(&api, a, &me, Method::GET, REQUESTS)).await;
    assert_eq!(status, 200, "{mine}");
    let keys: Vec<&Value> = mine["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["key"])
        .collect();
    assert_eq!(keys, vec!["SUP-1"]);
    assert_eq!(mine["items"][0]["status"]["label"], "Received");
    assert_eq!(mine["nextCursor"], Value::Null);
    let (status, refused) = send(by(&api, a, &me, Method::GET, &format!("{REQUESTS}/SUP-2"))).await;
    assert_problem(status, &refused, 404, "not_found");

    // The portal's own label of the status, once set.
    let (_, statuses) = send(admin(
        &api,
        a,
        Method::GET,
        &format!("/api/v1/portals/{}/status-labels", s.portal),
    ))
    .await;
    let todo = statuses["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|st| st["category"] == "todo")
        .unwrap()["statusId"]
        .clone();
    let (status, _) = send(
        admin(
            &api,
            a,
            Method::PUT,
            &format!("/api/v1/portals/{}/status-labels", s.portal),
        )
        .json(&json!({"labels": [{"statusId": todo, "labelTranslations": {"en": "Received by IT"}}]})),
    )
    .await;
    assert_eq!(status, 200);

    // The team writes an internal note and a public answer.
    for (text, visibility) in [("Looks like the proxy.", "internal"), ("We are on it.", "public")] {
        let (status, written) = send(
            admin(&api, a, Method::POST, "/api/v1/issues/SUP-1/comments")
                .json(&json!({"content": doc(text), "visibility": visibility})),
        )
        .await;
        assert_eq!(status, 201, "{written}");
    }
    let (status, request) = send(by(&api, a, &me, Method::GET, &format!("{REQUESTS}/SUP-1"))).await;
    assert_eq!(status, 200, "{request}");
    assert_eq!(request["status"]["label"], "Received by IT");
    let comments = request["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 1, "{request}");
    assert_eq!(comments[0]["html"], "<p>We are on it.</p>");
    assert_eq!(comments[0]["mine"], false);
    assert!(
        !request.to_string().contains("proxy"),
        "the internal note stays inside"
    );

    // The requester answers: a public comment the team reads.
    let path = format!("{REQUESTS}/SUP-1/comments");
    let (status, answer) =
        send(by(&api, a, &me, Method::POST, &path).json(&json!({"content": doc("Thanks!")}))).await;
    assert_eq!(status, 201, "{answer}");
    assert_eq!(answer["mine"], true);
    let (_, team) = send(admin(&api, a, Method::GET, "/api/v1/issues/SUP-1/comments")).await;
    let thanks = team
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["contentHtml"] == "<p>Thanks!</p>")
        .unwrap_or_else(|| panic!("no Thanks! in {team}"));
    assert_eq!(thanks["visibility"], "public");

    // Done, the request still takes comments.
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let moved = infra::sqlx::query(
        "UPDATE issue SET status_id = (SELECT done.item_id FROM workflow_status now \
         JOIN workflow_status done ON done.version_id = now.version_id AND done.workflow_id = now.workflow_id \
         WHERE now.item_id = issue.status_id AND done.category = 'done' LIMIT 1) \
         WHERE tenant_id = $1 AND summary = 'I cannot open my mailbox'",
    )
    .bind(a.id)
    .execute(&mut *tx)
    .await
    .unwrap();
    assert_eq!(moved.rows_affected(), 1);
    tx.commit().await.unwrap();
    // Sent twice with its `Idempotency-Key` (L15-US07): written once.
    for _ in 0..2 {
        let (status, _) = send(
            by(&api, a, &me, Method::POST, &path)
                .header("idempotency-key", "works-again")
                .json(&json!({"content": doc("It works again.")})),
        )
        .await;
        assert_eq!(status, 201);
    }
    let (_, request) = send(by(&api, a, &me, Method::GET, &format!("{REQUESTS}/SUP-1"))).await;
    assert_eq!(request["status"]["category"], "done");
    assert_eq!(request["comments"].as_array().unwrap().len(), 3);

    // Mentions stay a team matter; empty comments are refused.
    let mention = json!({"type": "doc", "content": [{"type": "paragraph", "content": [
        {"type": "mention", "attrs": {"id": account.to_string(), "label": "Me"}}
    ]}]});
    let (status, refused) =
        send(by(&api, a, &me, Method::POST, &path).json(&json!({"content": mention}))).await;
    assert_problem(status, &refused, 400, "validation_failed");
    assert_eq!(refused["errors"][0]["field"], "content");
    let (status, refused) =
        send(by(&api, a, &me, Method::POST, &path).json(&json!({"content": {"type": "doc", "content": []}})))
            .await;
    assert_problem(status, &refused, 400, "validation_failed");
    assert_eq!(refused["errors"][0]["code"], "required");
}

#[tokio::test]
async fn a_request_fills_its_form_and_nothing_else() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let s = setup(&api, a).await;
    let (_, me) = requester(&db, &api, a, AccountType::Internal).await;
    let submit = |body: Value| by(&api, a, &me, Method::POST, REQUESTS).json(&body);
    let errors = |body: &Value| -> Vec<(String, String)> {
        body["errors"]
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
    };

    // Nothing filled in: the summary and Application, once each.
    let (status, refused) = send(submit(json!({"requestTypeId": s.incident, "summary": "  "}))).await;
    assert_problem(status, &refused, 400, "validation_failed");
    let mut found = errors(&refused);
    found.sort();
    let mut expected = vec![
        ("summary".to_owned(), "required".to_owned()),
        (format!("fields.{}", s.application), "required".to_owned()),
    ];
    expected.sort();
    assert_eq!(found, expected);

    // What the form does not hold, even fields of the type.
    let mut body = mailbox(&s);
    body["priority"] = json!("high");
    body["dueDate"] = json!("2026-12-24");
    body["fields"][s.reviewers.clone()] = json!([Uuid::from_u128(1)]);
    let (status, refused) = send(submit(body)).await;
    assert_problem(status, &refused, 400, "validation_failed");
    let found = errors(&refused);
    for expected in [
        ("priority".to_owned(), "not_offered".to_owned()),
        ("dueDate".to_owned(), "not_offered".to_owned()),
        (format!("fields.{}", s.reviewers), "not_offered".to_owned()),
    ] {
        assert!(found.contains(&expected), "{expected:?} in {found:?}");
    }

    // A request type of no portal, or of another one.
    let mut body = mailbox(&s);
    body["requestTypeId"] = json!(Uuid::from_u128(42));
    let (status, refused) = send(submit(body)).await;
    assert_problem(status, &refused, 400, "validation_failed");
    assert_eq!(
        errors(&refused),
        vec![("requestTypeId".to_owned(), "not_found".to_owned())]
    );
    let (status, refused) = send(submit(json!({"summary": "No type"}))).await;
    assert_eq!(status, 400, "{refused}");

    // Nothing was created; then the right one is.
    let (_, mine) = send(by(&api, a, &me, Method::GET, REQUESTS)).await;
    assert_eq!(mine["items"], json!([]));
    let (status, created) = send(submit(mailbox(&s))).await;
    assert_eq!(status, 201, "{created}");

    // Without an account: sign in (requests without one come with L13-US05).
    let (status, refused) = send(api.anonymous(Method::POST, a, REQUESTS).json(&mailbox(&s))).await;
    assert_problem(status, &refused, 401, "portal.sign_in_required");
    let (status, refused) = send(api.anonymous(Method::GET, a, REQUESTS)).await;
    assert_problem(status, &refused, 401, "portal.sign_in_required");

    // An archived project takes no more requests.
    let (status, archived) = send(
        admin(
            &api,
            a,
            Method::PUT,
            &format!("/api/v1/nodes/{}/archiving", s.project),
        )
        .header("if-match", "*")
        .json(&json!({"archived": true})),
    )
    .await;
    assert_eq!(status, 200, "{archived}");
    let (status, refused) = send(submit(mailbox(&s))).await;
    assert_problem(status, &refused, 409, "node.archived");
}

#[tokio::test]
async fn requesters_reach_only_their_own_requests_in_their_own_tenant() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let b = &db.tenant_b;
    let s = setup(&api, a).await;
    let (_, me) = requester(&db, &api, a, AccountType::External).await;
    let (_, other) = requester(&db, &api, a, AccountType::External).await;
    let (status, created) = send(by(&api, a, &me, Method::POST, REQUESTS).json(&mailbox(&s))).await;
    assert_eq!(status, 201, "{created}");

    // Another requester of the same portal.
    let (_, theirs) = send(by(&api, a, &other, Method::GET, REQUESTS)).await;
    assert_eq!(theirs["items"], json!([]));
    for (method, path, body) in [
        (Method::GET, format!("{REQUESTS}/SUP-1"), None),
        (
            Method::POST,
            format!("{REQUESTS}/SUP-1/comments"),
            Some(json!({"content": doc("Me too")})),
        ),
        (
            Method::POST,
            format!("{REQUESTS}/SUP-1/attachments"),
            Some(json!({"name": "a.txt", "size": 3})),
        ),
    ] {
        let mut request = by(&api, a, &other, method, &path);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let (status, refused) = send(request).await;
        assert_problem(status, &refused, 404, "not_found");
    }

    // Another tenant: no such portal, and the session does not cross over.
    let (status, _) = send(api.request(Method::GET, b, REQUESTS)).await;
    assert_eq!(status, 404);
    let (status, _) = send(by(&api, b, &me, Method::GET, &format!("{SITE}/requests/SUP-1"))).await;
    assert_eq!(status, 404);
}

/// Sends the relative presigned `url` to the storage, with the Host the
/// browser of `tenant` sends.
fn to_storage(tenant: &SeedTenant, method: Method, url: &str) -> reqwest::RequestBuilder {
    let endpoint = std::env::var("TEST_S3_ENDPOINT").unwrap_or_else(|_| "http://127.0.0.1:58333".to_owned());
    reqwest::Client::new()
        .request(method, format!("{endpoint}{url}"))
        .header("host", format!("{}.example.test", tenant.slug))
}

/// Runs the queued jobs (scans) as the worker does.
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

#[tokio::test]
async fn a_requester_attaches_a_bounded_volume_a_day() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let s = setup(&api, a).await;
    let (_, me) = requester(&db, &api, a, AccountType::External).await;
    let (status, created) = send(by(&api, a, &me, Method::POST, REQUESTS).json(&mailbox(&s))).await;
    assert_eq!(status, 201, "{created}");
    let attachments = format!("{REQUESTS}/SUP-1/attachments");
    // The organization's storage is not a requester's to fill (L17-US03).
    let largest = 50 * 1024 * 1024;
    for i in 0..domain::attachments::REQUESTER_DAILY_BYTES / largest {
        let (status, body) = send(
            by(&api, a, &me, Method::POST, &attachments)
                .json(&json!({"name": format!("{i}.bin"), "size": largest})),
        )
        .await;
        assert_eq!(status, 201, "{body}");
    }
    let (status, refused) =
        send(by(&api, a, &me, Method::POST, &attachments).json(&json!({"name": "more.txt", "size": 1})))
            .await;
    assert_problem(status, &refused, 429, "too_many_requests");
    // Another requester is not held back.
    let (_, other) = requester(&db, &api, a, AccountType::External).await;
    let (status, theirs) = send(by(&api, a, &other, Method::POST, REQUESTS).json(&mailbox(&s))).await;
    assert_eq!(status, 201, "{theirs}");
    let key = theirs["key"].as_str().unwrap();
    let (status, body) = send(
        by(
            &api,
            a,
            &other,
            Method::POST,
            &format!("{REQUESTS}/{key}/attachments"),
        )
        .json(&json!({"name": "a.txt", "size": 1})),
    )
    .await;
    assert_eq!(status, 201, "{body}");
}

#[tokio::test]
async fn a_requester_attaches_files_scanned_before_they_download() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let s = setup(&api, a).await;
    let (_, me) = requester(&db, &api, a, AccountType::External).await;
    let (status, created) = send(by(&api, a, &me, Method::POST, REQUESTS).json(&mailbox(&s))).await;
    assert_eq!(status, 201, "{created}");
    let attachments = format!("{REQUESTS}/SUP-1/attachments");
    let content = b"error 0x800CCC0E";
    let (status, announced) = send(
        by(&api, a, &me, Method::POST, &attachments)
            .json(&json!({"name": "error.txt", "size": content.len(), "mediaType": "text/plain"})),
    )
    .await;
    assert_eq!(status, 201, "{announced}");
    assert_eq!(announced["attachment"]["status"], "pending");
    assert_eq!(announced["attachment"]["mine"], true);
    let put = to_storage(a, Method::PUT, announced["uploadUrl"].as_str().unwrap())
        .body(content.to_vec())
        .send()
        .await
        .unwrap();
    assert!(put.status().is_success(), "{}", put.status());
    let id = announced["attachment"]["id"].as_str().unwrap();
    let (status, uploaded) = send(by(
        &api,
        a,
        &me,
        Method::POST,
        &format!("{attachments}/{id}/uploaded"),
    ))
    .await;
    assert_eq!(status, 200, "{uploaded}");
    assert_eq!(uploaded["status"], "scanning");

    // Not before the scan.
    let content_path = format!("{attachments}/{id}/content");
    let (status, refused) = send(by(&api, a, &me, Method::GET, &content_path)).await;
    assert_problem(status, &refused, 409, "attachment.not_scanned");
    run_jobs(&api, &db).await;
    let (_, request) = send(by(&api, a, &me, Method::GET, &format!("{REQUESTS}/SUP-1"))).await;
    assert_eq!(request["attachments"][0]["name"], "error.txt");
    assert_eq!(request["attachments"][0]["status"], "clean");
    let download = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
        .get(format!("{}{content_path}", api.base))
        .header("host", format!("{}.example.test", a.slug))
        .header("cookie", format!("mlbpp_session={}", me.0))
        .send()
        .await
        .unwrap();
    assert_eq!(download.status(), 303);
    let location = download.headers()["location"].to_str().unwrap().to_owned();
    let file = to_storage(a, Method::GET, &location).send().await.unwrap();
    assert_eq!(file.bytes().await.unwrap().as_ref(), content);

    // In the ticket's history, from the portal; seen by the team.
    let (_, activity) = send(admin(&api, a, Method::GET, "/api/v1/issues/SUP-1/activity")).await;
    let added = activity["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["action"] == "attachment_added")
        .unwrap();
    assert_eq!(added["origin"], "portal");
}

#[tokio::test]
async fn the_portal_shows_the_public_files_of_a_request_only() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let s = setup(&api, a).await;
    let (_, me) = requester(&db, &api, a, AccountType::External).await;
    let (status, created) = send(by(&api, a, &me, Method::POST, REQUESTS).json(&mailbox(&s))).await;
    assert_eq!(status, 201, "{created}");
    let attachments = format!("{REQUESTS}/SUP-1/attachments");

    // The requester's file: public.
    let (_, theirs) =
        send(by(&api, a, &me, Method::POST, &attachments).json(&json!({"name": "theirs.txt", "size": 6})))
            .await;
    to_storage(a, Method::PUT, theirs["uploadUrl"].as_str().unwrap())
        .body(b"theirs".to_vec())
        .send()
        .await
        .unwrap();
    let theirs_id = theirs["attachment"]["id"].as_str().unwrap().to_owned();
    send(by(
        &api,
        a,
        &me,
        Method::POST,
        &format!("{attachments}/{theirs_id}/uploaded"),
    ))
    .await;
    // A member's file: internal, the team's only (L17-US03).
    let team = "/api/v1/issues/SUP-1/attachments";
    let (status, ours) =
        send(admin(&api, a, Method::POST, team).json(&json!({"name": "notes.txt", "size": 5}))).await;
    assert_eq!(status, 201, "{ours}");
    assert_eq!(ours["attachment"]["visibility"], "internal");
    to_storage(a, Method::PUT, ours["uploadUrl"].as_str().unwrap())
        .body(b"notes".to_vec())
        .send()
        .await
        .unwrap();
    let ours_id = ours["attachment"]["id"].as_str().unwrap().to_owned();
    let (status, _) = send(admin(
        &api,
        a,
        Method::POST,
        &format!("{team}/{ours_id}/uploaded"),
    ))
    .await;
    assert_eq!(status, 200);
    run_jobs(&api, &db).await;

    let (_, listed) = send(admin(&api, a, Method::GET, team)).await;
    let visibility =
        |id: &str| listed.as_array().unwrap().iter().find(|f| f["id"] == id).unwrap()["visibility"].clone();
    assert_eq!(
        (visibility(&theirs_id), visibility(&ours_id)),
        (json!("public"), json!("internal"))
    );
    let (_, request) = send(by(&api, a, &me, Method::GET, &format!("{REQUESTS}/SUP-1"))).await;
    let names: Vec<&str> = request["attachments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["theirs.txt"]);
    let (status, hidden) = send(by(
        &api,
        a,
        &me,
        Method::GET,
        &format!("{attachments}/{ours_id}/content"),
    ))
    .await;
    assert_problem(status, &hidden, 404, "not_found");

    // Made public.
    let (status, shown) = send(
        admin(&api, a, Method::PATCH, &format!("{team}/{ours_id}")).json(&json!({"visibility": "public"})),
    )
    .await;
    assert_eq!((status, &shown["visibility"]), (200, &json!("public")), "{shown}");
    let (_, request) = send(by(&api, a, &me, Method::GET, &format!("{REQUESTS}/SUP-1"))).await;
    assert_eq!(request["attachments"].as_array().unwrap().len(), 2);
    let download = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
        .get(format!("{}{attachments}/{ours_id}/content", api.base))
        .header("host", format!("{}.example.test", a.slug))
        .header("cookie", format!("mlbpp_session={}", me.0))
        .send()
        .await
        .unwrap();
    assert_eq!(download.status(), 303);
}
