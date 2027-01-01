//! Integration tests of the imports from Jira Cloud (P01-US01) on real
//! PostgreSQL and Valkey, against a server answering as Jira does: the
//! connection and its token, the reading, the mapping, the dry run, the
//! creation of fields, projects, tickets and links; stops and resumptions,
//! which create nothing twice; refusals.

#![allow(clippy::unwrap_used, clippy::too_many_lines)]

mod common;

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use common::{TestApi, json, multi, start};
use infra::sqlx;
use infra::uuid::Uuid;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};
use worker::Batch;
use worker::imports::Importer;

const CONNECTIONS: &str = "/api/v1/import-connections";
const IMPORTS: &str = "/api/v1/imports";
const TOKEN: &str = "recorded-token";
/// `ana@example.test:recorded-token`, as HTTP Basic sends it.
const CREDENTIALS: &str = "Basic YW5hQGV4YW1wbGUudGVzdDpyZWNvcmRlZC10b2tlbg=="; // gitleaks:allow
/// Tickets per page of the recorded server.
const PAGE: usize = 2;

// --- The recorded Jira server ------------------------------------------------

#[derive(Debug, Default)]
struct Recorded {
    issues: Vec<Value>,
    /// What the next searches answer instead of a page: a status, and how
    /// long to wait. `None`: a page.
    searches: VecDeque<Option<(u16, Option<u64>)>>,
    /// Page tokens asked, in order.
    asked: Vec<Option<String>>,
    /// The token no longer works.
    revoked: bool,
}

#[derive(Debug, Clone)]
struct Jira {
    site: String,
    state: Arc<Mutex<Recorded>>,
}

type Shared = State<Arc<Mutex<Recorded>>>;

fn refused(state: &Mutex<Recorded>, headers: &HeaderMap) -> Option<Response> {
    let sent = headers.get("authorization").and_then(|v| v.to_str().ok());
    (state.lock().unwrap().revoked || sent != Some(CREDENTIALS))
        .then(|| (StatusCode::UNAUTHORIZED, "Client must be authenticated").into_response())
}

async fn myself(State(state): Shared, headers: HeaderMap) -> Response {
    refused(&state, &headers).unwrap_or_else(|| {
        axum::Json(json!({"accountId": "ana", "displayName": "Ana Source"})).into_response()
    })
}

async fn projects(State(state): Shared, headers: HeaderMap) -> Response {
    refused(&state, &headers).unwrap_or_else(|| {
        axum::Json(
            json!({"isLast": true, "startAt": 0, "maxResults": 100, "total": 1, "values": [
                {"id": "10000", "key": "SUP", "name": "Support", "style": "classic"},
            ]}),
        )
        .into_response()
    })
}

async fn fields(State(state): Shared, headers: HeaderMap) -> Response {
    let custom = |id: &str, name: &str, kind: &str, custom: &str| {
        json!({"id": id, "name": name, "custom": true, "schema": {
            "type": kind, "custom": format!("com.atlassian.jira.plugin.system.customfieldtypes:{custom}")}})
    };
    refused(&state, &headers).unwrap_or_else(|| {
        axum::Json(json!([
            {"id": "summary", "name": "Summary", "custom": false, "schema": {"type": "string", "system": "summary"}},
            {"id": "labels", "name": "Labels", "custom": false, "schema": {"type": "array", "items": "string", "system": "labels"}},
            custom("customfield_1", "Severity level", "option", "select"),
            custom("customfield_2", "Start date", "date", "datepicker"),
            custom("customfield_3", "Sprint", "array", "gh-sprint"),
        ]))
        .into_response()
    })
}

async fn count(State(state): Shared, headers: HeaderMap) -> Response {
    let total = state.lock().unwrap().issues.len();
    refused(&state, &headers).unwrap_or_else(|| axum::Json(json!({"count": total})).into_response())
}

async fn search(
    State(state): Shared,
    headers: HeaderMap,
    Query(query): Query<BTreeMap<String, String>>,
) -> Response {
    if let Some(refusal) = refused(&state, &headers) {
        return refusal;
    }
    assert_eq!(query["jql"], "project = 10000 ORDER BY key ASC");
    let mut state = state.lock().unwrap();
    let token = query.get("nextPageToken").cloned();
    state.asked.push(token.clone());
    if let Some(Some((status, wait))) = state.searches.pop_front() {
        let mut response = (StatusCode::from_u16(status).unwrap(), "secret of the source").into_response();
        if let Some(wait) = wait {
            response.headers_mut().insert("retry-after", wait.into());
        }
        return response;
    }
    let from: usize = token.map_or(0, |t| t.parse().unwrap());
    let page: Vec<Value> = state.issues.iter().skip(from).take(PAGE).cloned().collect();
    let next = from + page.len();
    let mut body = json!({"isLast": next >= state.issues.len(), "issues": page});
    if next < state.issues.len() {
        body["nextPageToken"] = json!(next.to_string());
    }
    axum::Json(body).into_response()
}

/// A ticket of the source: `(type, status, category)`, and more fields.
fn issue(number: u32, summary: &str, kind: (&str, bool), status: (&str, &str), more: Value) -> Value {
    let mut fields = json!({
        "summary": summary,
        "issuetype": {"id": format!("t-{}", kind.0), "name": kind.0, "subtask": kind.1},
        "status": {"id": format!("s-{}", status.0), "name": status.0, "statusCategory": {"key": status.1}},
        "priority": {"id": "2", "name": "High"},
        "reporter": {"accountId": "bob", "displayName": "Bob Elsewhere"},
        "assignee": null,
        "created": "2025-03-04T05:06:07.000+0200",
        "updated": "2025-04-05T06:07:08.000+0000",
        "labels": [],
        "customfield_1": null,
    });
    let Value::Object(more) = more else {
        panic!("more fields are an object")
    };
    for (name, value) in more {
        fields[name] = value;
    }
    json!({"id": format!("100{number:02}"), "key": format!("SUP-{number}"), "fields": fields})
}

/// An epic, a task under it, a sub-task, a bug that blocks the task, and a
/// ticket that depends on one outside the project.
fn recorded_issues() -> Vec<Value> {
    let blocks = |side: &str, id: &str, key: &str| json!({"id": "1", "type": {"name": "Blocks"}, side: {"id": id, "key": key}});
    vec![
        // Its parent comes later: children are written after it anyway.
        issue(
            2,
            "Pay by card",
            ("Task", false),
            ("In Progress", "indeterminate"),
            json!({
                "parent": {"id": "10007", "key": "SUP-7"},
                "description": {"type": "doc", "version": 1, "content": [
                    {"type": "paragraph", "content": [{"type": "text", "text": "Now", "marks": [{"type": "strong"}]}]},
                ]},
                "customfield_1": {"id": "1", "value": "Severe"},
                "customfield_2": "2025-05-01",
                "customfield_3": [{"id": 9, "name": "Sprint 9"}],
                "duedate": "2025-05-20",
                "issuelinks": [blocks("inwardIssue", "10004", "SUP-4")],
            }),
        ),
        issue(
            3,
            "Ask the bank",
            ("Sub-task", true),
            ("To Do", "new"),
            json!({"parent": {"id": "10002", "key": "SUP-2"}}),
        ),
        issue(
            4,
            "Card refused",
            ("Bug", false),
            ("Done", "done"),
            json!({
                "customfield_1": {"id": "2", "value": "Mild"},
                "issuelinks": [
                    blocks("outwardIssue", "10002", "SUP-2"),
                    blocks("outwardIssue", "99999", "OTHER-1"),
                ],
            }),
        ),
        issue(7, "Payments", ("Epic", false), ("To Do", "new"), json!({})),
    ]
}

async fn jira() -> Jira {
    let state = Arc::new(Mutex::new(Recorded {
        issues: recorded_issues(),
        ..Recorded::default()
    }));
    let app = axum::Router::new()
        .route("/rest/api/3/myself", get(myself))
        .route("/rest/api/3/project/search", get(projects))
        .route("/rest/api/3/field", get(fields))
        .route("/rest/api/3/search/approximate-count", post(count))
        .route("/rest/api/3/search/jql", get(search))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let site = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Jira { site, state }
}

// --- Helpers -----------------------------------------------------------------

async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
    json(request.send().await.unwrap()).await
}

fn assert_problem(answer: &(u16, Value), status: u16, code: &str) {
    assert_eq!(answer.0, status, "{}", answer.1);
    assert_eq!(answer.1["code"], code, "{}", answer.1);
}

struct Scene {
    db: TestDb,
    api: TestApi,
    jira: Jira,
    importer: Importer,
}

impl Scene {
    async fn new() -> Self {
        let db = TestDb::new().await;
        let api = start(&db, multi()).await;
        let http = infra::http_client::HttpClient::new(infra::http_client::Outbound {
            allow_http: true,
            allow_private: true,
        })
        .unwrap();
        let importer = Importer::new(db.app_pool.clone(), common::data_cipher(), http);
        Self {
            jira: jira().await,
            db,
            api,
            importer,
        }
    }

    fn tenant(&self) -> &SeedTenant {
        &self.db.tenant_a
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> (u16, Value) {
        let mut request = self
            .api
            .request(method, self.tenant(), path)
            .header("if-match", "*");
        if let Some(body) = body {
            request = request.json(&body);
        }
        send(request).await
    }

    async fn ok(&self, method: Method, path: &str, body: Option<Value>) -> Value {
        let (status, answer) = self.call(method, path, body).await;
        assert!((200..300).contains(&status), "{path}: {status} {answer}");
        answer
    }

    fn connection(&self) -> Value {
        json!({"system": "jira", "name": "Jira", "site": format!("{}/", self.jira.site),
               "login": "ana@example.test", "token": TOKEN})
    }

    /// Asks for an import of the recorded project; its path.
    async fn import(&self) -> String {
        let connection = self.ok(Method::POST, CONNECTIONS, Some(self.connection())).await;
        let import = self
            .ok(
                Method::POST,
                IMPORTS,
                Some(json!({"connectionId": connection["id"],
                            "projects": [{"id": "10000", "key": "SUP", "name": "Support"}]})),
            )
            .await;
        assert_eq!(import["import"]["state"], "reading");
        format!("{IMPORTS}/{}", import["import"]["id"].as_str().unwrap())
    }

    async fn work(&self) {
        assert_eq!(self.importer.next().await, Batch::Processed);
    }

    async fn default_config(&self) -> String {
        let configs = self.ok(Method::GET, "/api/v1/project-configs", None).await;
        configs["items"][0]["id"].as_str().unwrap().to_owned()
    }

    /// Maps the import at `path` as proposed, to `target`.
    async fn map(&self, path: &str, target: Value) -> Value {
        let config = self.default_config().await;
        let proposal = self
            .ok(
                Method::POST,
                &format!("{path}/proposal"),
                Some(json!({"configId": config})),
            )
            .await;
        self.ok(
            Method::PUT,
            &format!("{path}/mapping"),
            Some(json!({"configId": config, "projects": {"10000": target}, "mapping": proposal["mapping"]})),
        )
        .await
    }

    async fn state(&self, path: &str) -> (String, Option<String>) {
        let import = self.ok(Method::GET, path, None).await;
        (
            import["import"]["state"].as_str().unwrap().to_owned(),
            import["import"]["failure"].as_str().map(str::to_owned),
        )
    }

    async fn scalar(&self, sql: &str) -> i64 {
        let mut tx = infra::db::begin_tenant_tx(&self.db.app_pool, self.tenant().id)
            .await
            .unwrap();
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
            .fetch_one(&mut *tx)
            .await
            .unwrap()
    }

    /// Lets an import that waits to be tried again run now.
    async fn hurry(&self) {
        self.db
            .exec_as_owner("UPDATE data_import SET run_at = now() - interval '1 second'")
            .await;
    }

    /// Reads, maps, checks and starts an import to a new project `SUP`.
    async fn started(&self) -> String {
        let path = self.import().await;
        self.work().await;
        self.map(&path, json!({"key": "SUP", "name": "Support"})).await;
        self.ok(Method::POST, &format!("{path}/check"), None).await;
        self.work().await;
        self.ok(Method::POST, &format!("{path}/start"), None).await;
        path
    }
}

fn findings(import: &Value) -> Vec<(String, String, i64)> {
    import["report"]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["loss"].as_str().unwrap().to_owned(),
                f["about"].as_str().unwrap().to_owned(),
                f["count"].as_i64().unwrap(),
            )
        })
        .collect()
}

// --- Tests -------------------------------------------------------------------

#[tokio::test]
async fn a_connection_keeps_its_token_secret_and_lists_projects() {
    let scene = Scene::new().await;
    let created = scene
        .ok(Method::POST, CONNECTIONS, Some(scene.connection()))
        .await;
    assert_eq!(created["site"], json!(scene.jira.site), "without its final slash");
    assert!(!created.to_string().contains(TOKEN));
    let path = format!("{CONNECTIONS}/{}", created["id"].as_str().unwrap());

    let listed = scene.ok(Method::GET, &format!("{path}/projects"), None).await;
    assert_eq!(
        listed,
        json!({"account": "Ana Source", "items": [{"id": "10000", "key": "SUP", "name": "Support"}]})
    );
    let clear = scene
        .scalar(&format!(
            "SELECT count(*) FROM import_connection WHERE position('{TOKEN}'::bytea IN secret_ciphertext) > 0"
        ))
        .await;
    assert_eq!(clear, 0, "encrypted");

    // Without a token, the name changes; another site or login needs it.
    let mut body = scene.connection();
    body.as_object_mut().unwrap().remove("token");
    body["name"] = json!("Renamed");
    let renamed = scene.ok(Method::PUT, &path, Some(body.clone())).await;
    assert_eq!(renamed["name"], "Renamed");
    scene.ok(Method::GET, &format!("{path}/projects"), None).await;
    body["site"] = json!("https://elsewhere.test");
    let moved = scene.call(Method::PUT, &path, Some(body)).await;
    assert_problem(&moved, 400, "validation_failed");
    assert_eq!(moved.1["errors"][0]["field"], "token");

    // A token that no longer works, told without what the source says.
    scene.jira.state.lock().unwrap().revoked = true;
    let revoked = scene.call(Method::GET, &format!("{path}/projects"), None).await;
    assert_problem(&revoked, 502, "import.source_unreachable");
    assert_eq!(revoked.1["errors"][0]["code"], "unauthorized");
    assert!(!revoked.1.to_string().contains("Client must be"));

    // Versions are checked.
    let stale = send(
        scene
            .api
            .request(Method::DELETE, scene.tenant(), &path)
            .header("if-match", "\"1\""),
    )
    .await;
    assert_eq!(stale.0, 412);
    let missing = send(scene.api.request(Method::DELETE, scene.tenant(), &path)).await;
    assert_eq!(missing.0, 428);
    scene.ok(Method::DELETE, &path, None).await;
    assert_eq!(scene.call(Method::GET, &path, None).await.0, 404);
}

#[tokio::test]
async fn an_import_creates_the_project_its_tickets_and_their_links() {
    let scene = Scene::new().await;
    let path = scene.import().await;
    scene.work().await;
    let read = scene.ok(Method::GET, &path, None).await;
    assert_eq!(read["import"]["state"], "mapping", "{read}");
    assert_eq!(read["import"]["doneCount"], 4);
    assert_eq!(read["catalog"]["types"].as_array().unwrap().len(), 4);
    assert_eq!(read["catalog"]["people"][0]["name"], "Bob Elsewhere");

    // Someone of the source is the member of the test.
    let config = scene.default_config().await;
    let proposal = scene
        .ok(
            Method::POST,
            &format!("{path}/proposal"),
            Some(json!({"configId": config})),
        )
        .await;
    let mut mapping = proposal["mapping"].clone();
    assert_eq!(mapping["fields"]["customfield_1"]["action"], "create");
    assert_eq!(mapping["fields"]["customfield_2"]["action"], "start_date");
    assert_eq!(mapping["fields"]["customfield_3"]["action"], "ignore");
    assert_eq!(mapping["priorities"]["High"], "high");
    let member = scene.api.session(scene.tenant()).member.account_id;
    mapping["people"]["bob"] = json!(member);
    let target = json!({"10000": {"key": "SUP", "name": "Support"}});
    let saved = scene
        .ok(
            Method::PUT,
            &format!("{path}/mapping"),
            Some(json!({"configId": config, "projects": target, "mapping": mapping})),
        )
        .await;
    assert_eq!(saved["mapping"]["people"]["bob"], json!(member));
    assert_eq!(saved["import"]["projects"][0]["target"]["key"], "SUP");

    // The dry run foresees, and creates nothing.
    let too_early = scene.call(Method::POST, &format!("{path}/start"), None).await;
    assert_problem(&too_early, 409, "import.wrong_state");
    scene.ok(Method::POST, &format!("{path}/check"), None).await;
    scene.work().await;
    let checked = scene.ok(Method::GET, &path, None).await;
    assert_eq!(checked["import"]["state"], "checked", "{checked}");
    assert_eq!(checked["report"]["created"], 4, "{checked}");
    assert_eq!(checked["report"]["newFields"], json!(["Severity level"]));
    let foreseen = findings(&checked);
    assert!(
        foreseen.contains(&("field_ignored".to_owned(), "Sprint".to_owned(), 1)),
        "{foreseen:?}"
    );
    assert!(
        foreseen.contains(&("link_outside".to_owned(), "OTHER-1".to_owned(), 1)),
        "{foreseen:?}"
    );
    assert_eq!(scene.scalar("SELECT count(*) FROM issue").await, 0);
    assert_eq!(scene.scalar("SELECT count(*) FROM node").await, 0);

    scene.ok(Method::POST, &format!("{path}/start"), None).await;
    scene.work().await;
    let done = scene.ok(Method::GET, &path, None).await;
    assert_eq!(done["import"]["state"], "completed", "{done}");
    assert_eq!(
        (&done["report"]["created"], &done["report"]["linked"]),
        (&json!(4), &json!(1))
    );
    assert_eq!(findings(&done), foreseen, "as the dry run said");

    // The tickets as they are at the source.
    let task = scene
        .ok(Method::GET, "/api/v1/issues/SUP-2?expand=parent,links", None)
        .await;
    assert_eq!(task["summary"], "Pay by card");
    assert_eq!(task["descriptionHtml"], "<p><strong>Now</strong></p>");
    assert_eq!(task["status"]["category"], "in_progress");
    assert_eq!(task["priority"], "high");
    assert_eq!(task["reporter"]["id"], json!(member));
    assert_eq!(task["parent"]["key"], "SUP-7");
    assert_eq!(
        (&task["startDate"], &task["dueDate"]),
        (&json!("2025-05-01"), &json!("2025-05-20"))
    );
    assert_eq!(task["createdAt"], "2025-03-04T03:06:07Z");
    assert_eq!(task["updatedAt"], "2025-04-05T06:07:08Z");
    assert!(
        task["fields"].to_string().contains("Severe"),
        "{}",
        task["fields"]
    );
    assert_eq!(
        task["externalRefs"],
        json!([{"system": "jira", "key": "SUP-2", "url": format!("{}/browse/SUP-2", scene.jira.site)}])
    );
    assert_eq!(task["links"].as_array().unwrap().len(), 1);
    let subtask = scene
        .ok(Method::GET, "/api/v1/issues/SUP-3?expand=parent", None)
        .await;
    assert_eq!(subtask["parent"]["key"], "SUP-2");

    // In the history, as an import; nobody was told.
    let history = scene.ok(Method::GET, "/api/v1/issues/SUP-2/activity", None).await;
    let entries = history["items"].as_array().unwrap();
    let created = entries.iter().find(|e| e["action"] == "created").unwrap();
    assert_eq!(created["origin"], "import");
    assert_eq!(scene.scalar("SELECT count(*) FROM notification").await, 0);

    // What was read is gone, and the numbers go on after the source's.
    assert_eq!(scene.scalar("SELECT count(*) FROM data_import_item").await, 0);
    let form = scene
        .ok(Method::GET, "/api/v1/projects/SUP/issue-form", None)
        .await;
    let kind = form["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["key"] == "task")
        .unwrap();
    let next = scene
        .ok(
            Method::POST,
            "/api/v1/projects/SUP/issues",
            Some(json!({"summary": "After", "typeId": kind["id"], "priority": "medium"})),
        )
        .await;
    assert_eq!(next["key"], "SUP-8");
    assert!(next.get("externalRefs").is_none());
    assert_eq!(scene.importer.next().await, Batch::Idle);

    // Importing it again, to this project, creates nothing.
    let again = scene.import().await;
    scene.work().await;
    let project = done["import"]["projects"][0]["projectId"].clone();
    scene.map(&again, json!({"projectId": project})).await;
    scene.ok(Method::POST, &format!("{again}/check"), None).await;
    scene.work().await;
    scene.ok(Method::POST, &format!("{again}/start"), None).await;
    scene.work().await;
    let second = scene.ok(Method::GET, &again, None).await;
    assert_eq!(second["import"]["state"], "completed", "{second}");
    assert_eq!(
        (&second["report"]["created"], &second["report"]["skipped"]),
        (&json!(0), &json!(4))
    );
    assert_eq!(
        findings(&second),
        [("already_imported".to_owned(), String::new(), 4)]
    );
    assert_eq!(scene.scalar("SELECT count(*) FROM issue").await, 5);
}

#[tokio::test]
async fn tickets_join_an_existing_project_after_its_own() {
    let scene = Scene::new().await;
    let node = scene
        .ok(
            Method::POST,
            "/api/v1/nodes",
            Some(json!({"type": "project", "name": "Operations", "key": "OPS"})),
        )
        .await;
    let form = scene
        .ok(Method::GET, "/api/v1/projects/OPS/issue-form", None)
        .await;
    scene
        .ok(
            Method::POST,
            "/api/v1/projects/OPS/issues",
            Some(json!({"summary": "Mine", "typeId": form["types"][1]["id"], "priority": "medium"})),
        )
        .await;
    let path = scene.import().await;
    scene.work().await;
    scene.map(&path, json!({"projectId": node["id"]})).await;
    scene.ok(Method::POST, &format!("{path}/check"), None).await;
    scene.work().await;
    scene.ok(Method::POST, &format!("{path}/start"), None).await;
    scene.work().await;
    assert_eq!(scene.state(&path).await, ("completed".to_owned(), None));
    // Parents first: the epic, then by number.
    let epic = scene.ok(Method::GET, "/api/v1/issues/OPS-2", None).await;
    assert_eq!(epic["externalRefs"][0]["key"], "SUP-4");
    let keys = scene
        .scalar("SELECT count(*) FROM issue WHERE key IN ('OPS-1','OPS-2','OPS-3','OPS-4','OPS-5')")
        .await;
    assert_eq!(keys, 5);
}

#[tokio::test]
async fn a_reading_that_stops_goes_on_from_its_last_page() {
    let scene = Scene::new().await;
    let path = scene.import().await;
    // A page, then a busy source: waited for, without an attempt lost.
    scene.jira.state.lock().unwrap().searches = VecDeque::from([None, Some((429, Some(30)))]);
    scene.work().await;
    assert_eq!(scene.state(&path).await, ("reading".to_owned(), None));
    assert_eq!(scene.importer.next().await, Batch::Idle, "not before 30 s");
    assert_eq!(scene.scalar("SELECT attempts::bigint FROM data_import").await, 0);

    // Then the token is revoked: up to the admin.
    scene.hurry().await;
    scene.jira.state.lock().unwrap().revoked = true;
    scene.work().await;
    assert_eq!(
        scene.state(&path).await,
        ("reading".to_owned(), Some("unauthorized".to_owned()))
    );
    scene.hurry().await;
    assert_eq!(scene.importer.next().await, Batch::Idle, "waits to be resumed");
    scene.jira.state.lock().unwrap().revoked = false;
    scene.ok(Method::POST, &format!("{path}/resume"), None).await;
    let twice = scene.call(Method::POST, &format!("{path}/resume"), None).await;
    assert_problem(&twice, 409, "import.wrong_state");

    // The page kept expired meanwhile: the project is read again.
    scene.jira.state.lock().unwrap().searches = VecDeque::from([Some((400, None))]);
    scene.work().await;
    assert_eq!(scene.state(&path).await, ("mapping".to_owned(), None));
    assert_eq!(scene.scalar("SELECT count(*) FROM data_import_item").await, 4);
    let asked = scene.jira.state.lock().unwrap().asked.clone();
    let page = |n: &str| Some(n.to_owned());
    assert_eq!(asked, [None, page("2"), page("2"), None, page("2")]);
}

#[tokio::test]
async fn a_source_that_stays_down_stops_the_import_after_a_few_attempts() {
    let scene = Scene::new().await;
    let path = scene.import().await;
    scene.jira.state.lock().unwrap().searches = VecDeque::from(vec![Some((503, None)); 5]);
    for attempt in 1..=5 {
        assert_eq!(scene.state(&path).await.1, None, "attempt {attempt}");
        scene.hurry().await;
        scene.work().await;
    }
    assert_eq!(scene.state(&path).await.1.as_deref(), Some("unavailable"));
    scene.ok(Method::DELETE, &path, None).await;
    assert_eq!(scene.scalar("SELECT count(*) FROM data_import_project").await, 0);
}

#[tokio::test]
async fn a_writing_that_stops_resumes_without_creating_twice() {
    let scene = Scene::new().await;
    // The configuration is being edited: its draft must not be published.
    let path = scene.started().await;
    let draft = format!("/api/v1/project-configs/{}/draft", scene.default_config().await);
    scene.ok(Method::POST, &draft, None).await;
    scene.work().await;
    assert_eq!(
        scene.state(&path).await,
        ("writing".to_owned(), Some("config_draft".to_owned()))
    );
    assert_eq!(
        scene.scalar("SELECT count(*) FROM node").await,
        0,
        "nothing half done"
    );
    scene.ok(Method::DELETE, &draft, None).await;

    // A ticket that cannot be written stops its batch as a whole.
    scene
        .db
        .exec_as_owner(
            "CREATE FUNCTION refuse_ticket() RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN IF NEW.summary = 'Ask the bank' THEN RAISE 'refused'; END IF; RETURN NEW; END $$;
             CREATE TRIGGER refuse_ticket BEFORE INSERT ON issue FOR EACH ROW EXECUTE FUNCTION refuse_ticket()",
        )
        .await;
    scene.ok(Method::POST, &format!("{path}/resume"), None).await;
    // The first run writes the parents, which makes five more attempts.
    for _ in 0..6 {
        scene.hurry().await;
        scene.work().await;
    }
    assert_eq!(
        scene.state(&path).await,
        ("writing".to_owned(), Some("interrupted".to_owned()))
    );
    // Its parents were written; the project exists once.
    assert_eq!(scene.scalar("SELECT count(*) FROM issue").await, 3);
    let mapping = scene
        .call(
            Method::POST,
            &format!("{path}/proposal"),
            Some(json!({"configId": Uuid::nil()})),
        )
        .await;
    assert_problem(&mapping, 409, "import.wrong_state");

    scene
        .db
        .exec_as_owner("DROP TRIGGER refuse_ticket ON issue")
        .await;
    scene.ok(Method::POST, &format!("{path}/resume"), None).await;
    scene.work().await;
    let done = scene.ok(Method::GET, &path, None).await;
    assert_eq!(done["import"]["state"], "completed", "{done}");
    assert_eq!(done["report"]["created"], 4);
    assert_eq!(scene.scalar("SELECT count(*) FROM issue").await, 4);
    assert_eq!(scene.scalar("SELECT count(*) FROM node").await, 1);
    assert_eq!(scene.scalar("SELECT count(*) FROM issue_link").await, 1);
    assert_eq!(
        scene
            .scalar("SELECT count(DISTINCT item_id) FROM field_def WHERE key LIKE 'severity%'")
            .await,
        1
    );
    let kept = scene.call(Method::DELETE, &path, None).await;
    assert_problem(&kept, 409, "import.wrong_state");
}

#[tokio::test]
async fn a_mapping_is_checked_as_a_whole() {
    let scene = Scene::new().await;
    let path = scene.import().await;
    let config = scene.default_config().await;
    let proposal_path = format!("{path}/proposal");
    let body = json!({"configId": config});
    let early = scene.call(Method::POST, &proposal_path, Some(body.clone())).await;
    assert_problem(&early, 409, "import.wrong_state");
    scene.work().await;
    let unknown = scene
        .call(
            Method::POST,
            &proposal_path,
            Some(json!({"configId": Uuid::nil()})),
        )
        .await;
    assert_problem(&unknown, 400, "validation_failed");

    let mut mapping = scene.ok(Method::POST, &proposal_path, Some(body)).await["mapping"].clone();
    mapping["types"].as_object_mut().unwrap().remove("t-Bug");
    mapping["people"]["bob"] = json!(Uuid::nil());
    mapping["fields"]["customfield_1"] = json!({"action": "map", "fieldId": Uuid::nil()});
    let refused = scene
        .call(
            Method::PUT,
            &format!("{path}/mapping"),
            Some(
                json!({"configId": config, "projects": {"10000": {"key": "no key", "name": ""}},
                        "mapping": mapping}),
            ),
        )
        .await;
    assert_problem(&refused, 400, "validation_failed");
    let mut errors: Vec<(&str, &str)> = refused.1["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["field"].as_str().unwrap(), e["code"].as_str().unwrap()))
        .collect();
    errors.sort_unstable();
    assert_eq!(
        errors,
        [
            ("fields.customfield_1", "not_a_target"),
            ("people.bob", "unknown_member"),
            ("projects.10000.key", "format"),
            ("projects.10000.name", "length"),
            ("types.t-Bug", "required"),
        ]
    );
    // Not mapped: nothing to check.
    let unmapped = scene.call(Method::POST, &format!("{path}/check"), None).await;
    assert_problem(&unmapped, 409, "import.wrong_state");
}

#[tokio::test]
async fn only_admins_import_and_requests_are_checked() {
    let scene = Scene::new().await;
    let connection = scene
        .ok(Method::POST, CONNECTIONS, Some(scene.connection()))
        .await;
    let twice = json!({"id": "1", "key": "A", "name": "A"});
    for (projects, field, code) in [
        (json!([]), "projects", "required"),
        (json!([twice, twice]), "projects.1", "duplicate"),
        (
            json!([{"id": "", "key": "A", "name": "A"}]),
            "projects.0",
            "length",
        ),
    ] {
        let refused = scene
            .call(
                Method::POST,
                IMPORTS,
                Some(json!({"connectionId": connection["id"], "projects": projects})),
            )
            .await;
        assert_problem(&refused, 400, "validation_failed");
        assert_eq!(refused.1["errors"][0], json!({"field": field, "code": code}));
    }
    let member = scene.api.session(scene.tenant()).member.account_id;
    scene
        .db
        .exec_as_owner(&format!(
            "UPDATE membership SET tenant_role = 'member' WHERE account_id = '{member}'"
        ))
        .await;
    for path in [CONNECTIONS, IMPORTS] {
        assert_problem(&scene.call(Method::GET, path, None).await, 403, "forbidden");
    }
    let refused = scene
        .call(Method::POST, CONNECTIONS, Some(scene.connection()))
        .await;
    assert_problem(&refused, 403, "forbidden");
}

#[tokio::test]
async fn an_unfinished_import_is_forgotten_after_a_month() {
    let scene = Scene::new().await;
    scene.import().await;
    scene.work().await;
    assert_eq!(infra::imports::forget_stale(&scene.db.app_pool).await.unwrap(), 0);
    scene
        .db
        .exec_as_owner(
            "ALTER TABLE data_import DISABLE TRIGGER USER;
             UPDATE data_import SET updated_at = now() - interval '31 days'",
        )
        .await;
    assert_eq!(infra::imports::forget_stale(&scene.db.app_pool).await.unwrap(), 1);
    assert_eq!(scene.scalar("SELECT count(*) FROM data_import_item").await, 0);
}
