//! Integration tests of the imports from Jira Cloud (P01-US01) on real
//! PostgreSQL and Valkey, against a server answering as Jira does: the
//! connection and its token, the reading, the mapping, the dry run, the
//! creation of fields, projects, tickets and links, of their comments, time
//! and files; stops and resumptions, which create nothing twice; refusals.

#![allow(clippy::unwrap_used, clippy::too_many_lines)]

mod common;

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use axum::extract::{Path, Query, State};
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
    /// Since when tickets were searched: none for a whole project.
    since: Vec<Option<String>>,
    /// Page tokens asked, in order.
    asked: Vec<Option<String>>,
    /// The token no longer works.
    revoked: bool,
    /// The content of the files, by identifier; the others are gone.
    files: BTreeMap<String, Vec<u8>>,
    /// Files asked, in order.
    downloaded: Vec<String>,
    /// How many files are refused for now (503).
    files_down: usize,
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

/// The tickets `jql` finds, and the date it gives.
fn found(issues: &[Value], jql: &str) -> (Vec<Value>, Option<String>) {
    let asked = jql.strip_prefix("project = 10000").unwrap();
    if asked.is_empty() {
        return (issues.to_vec(), None);
    }
    let since = asked.strip_prefix(" AND updated >= \"").unwrap();
    let since = since.strip_suffix('"').unwrap().to_owned();
    assert_eq!(since.len(), "2025-01-01 00:00".len());
    let changed = |issue: &&Value| {
        let updated = issue["fields"]["updated"].as_str().unwrap();
        updated[..16].replace('T', " ") >= since
    };
    (issues.iter().filter(changed).cloned().collect(), Some(since))
}

async fn count(State(state): Shared, headers: HeaderMap, axum::Json(asked): axum::Json<Value>) -> Response {
    let total = found(&state.lock().unwrap().issues, asked["jql"].as_str().unwrap())
        .0
        .len();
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
    let jql = query["jql"].strip_suffix(" ORDER BY key ASC").unwrap();
    let mut state = state.lock().unwrap();
    let (issues, since) = found(&state.issues, jql);
    state.since.push(since);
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
    let page: Vec<Value> = issues.iter().skip(from).take(PAGE).cloned().collect();
    let next = from + page.len();
    let mut body = json!({"isLast": next >= issues.len(), "issues": page});
    if next < issues.len() {
        body["nextPageToken"] = json!(next.to_string());
    }
    axum::Json(body).into_response()
}

/// All the comments of a ticket, where the search gives the first ones.
async fn comments(
    State(state): Shared,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<BTreeMap<String, String>>,
) -> Response {
    if let Some(refusal) = refused(&state, &headers) {
        return refusal;
    }
    assert_eq!(id, "10002");
    let from: usize = query["startAt"].parse().unwrap();
    let all = recorded_comments();
    let page: Vec<&Value> = all.iter().skip(from).take(2).collect();
    axum::Json(json!({"startAt": from, "maxResults": 2, "total": all.len(), "comments": page}))
        .into_response()
}

async fn file(
    State(state): Shared,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<BTreeMap<String, String>>,
) -> Response {
    if let Some(refusal) = refused(&state, &headers) {
        return refusal;
    }
    assert_eq!(query["redirect"], "false");
    let mut state = state.lock().unwrap();
    state.downloaded.push(id.clone());
    if state.files_down > 0 {
        state.files_down -= 1;
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    match state.files.get(&id) {
        Some(content) => content.clone().into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn paragraph(text: &str) -> Value {
    json!({"type": "doc", "version": 1, "content": [{"type": "paragraph", "content": [{"type": "text", "text": text}]}]})
}

/// Of a service project: one the requester sees, an internal one, and one
/// for administrators only.
fn recorded_comments() -> Vec<Value> {
    let bob = json!({"accountId": "bob", "displayName": "Bob Elsewhere"});
    let eve = json!({"accountId": "eve", "displayName": "Eve Gone"});
    vec![
        json!({"id": "501", "author": bob, "body": paragraph("We look at it"), "jsdPublic": true,
               "created": "2025-03-05T08:00:00.000+0000", "updated": "2025-03-05T08:00:00.000+0000"}),
        json!({"id": "502", "author": eve, "body": paragraph("Costs too much"), "jsdPublic": false,
               "created": "2025-03-06T08:00:00.000+0000", "updated": "2025-03-07T08:00:00.000+0000"}),
        json!({"id": "503", "author": eve, "body": paragraph("For us"), "jsdPublic": true,
               "visibility": {"type": "role", "value": "Administrators"},
               "created": "2025-03-08T08:00:00.000+0000", "updated": "2025-03-08T08:00:00.000+0000"}),
    ]
}

/// One ticket with everything people added to it.
fn commented_issue() -> Value {
    let bob = json!({"accountId": "bob", "displayName": "Bob Elsewhere"});
    let eve = json!({"accountId": "eve", "displayName": "Eve Gone"});
    let file = |id: &str, author: &Value, name: &str, size: usize| {
        json!({
        "id": id, "author": author, "filename": name, "size": size, "mimeType": "text/plain",
        "created": "2025-03-09T08:00:00.000+0000"})
    };
    issue(
        2,
        "Pay by card",
        ("Task", false),
        ("In Progress", "indeterminate"),
        json!({
            "project": {"id": "10000", "key": "SUP", "projectTypeKey": "service_desk"},
            "comment": {"startAt": 0, "maxResults": 1, "total": 3, "comments": recorded_comments()[..1]},
            "worklog": {"startAt": 0, "maxResults": 20, "total": 2, "worklogs": [
                {"id": "601", "author": bob, "started": "2025-03-10T23:30:00.000-0500", "timeSpentSeconds": 5400,
                 "comment": paragraph("Setup"), "created": "2025-03-11T08:00:00.000+0000"},
                {"id": "602", "author": eve, "started": "2025-03-12T09:00:00.000+0000",
                 "timeSpentSeconds": 30 * 3600, "created": "2025-03-12T19:00:00.000+0000"},
            ]},
            "attachment": [
                file("701", &bob, "notes.txt", 5),
                file("702", &eve, "virus.txt", testkit::eicar().len()),
                file("703", &eve, "gone.txt", 10),
                file("704", &eve, "huge.txt", 500),
            ],
        }),
    )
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
        .route("/rest/api/3/issue/{id}/comment", get(comments))
        .route("/rest/api/3/attachment/content/{id}", get(file))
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
    storage: infra::storage::Storage,
}

impl Scene {
    async fn new() -> Self {
        Self::with_storage(testkit::storage().await).await
    }

    /// Whose source has one ticket, with comments, time and files, and whose
    /// storage takes files of 200 bytes at most.
    async fn commented() -> Self {
        let scene = Self::with_storage(testkit::storage_with(200).await).await;
        {
            let mut source = scene.jira.state.lock().unwrap();
            source.issues = vec![commented_issue()];
            source.files = BTreeMap::from([
                ("701".to_owned(), b"notes".to_vec()),
                ("702".to_owned(), testkit::eicar()),
                ("704".to_owned(), vec![b'x'; 500]),
            ]);
        }
        scene
    }

    async fn with_storage(storage: infra::storage::Storage) -> Self {
        let db = TestDb::new().await;
        let api = start(&db, multi()).await;
        let http = infra::http_client::HttpClient::new(infra::http_client::Outbound {
            allow_http: true,
            allow_private: true,
        })
        .unwrap();
        let importer = Importer::new(
            db.app_pool.clone(),
            common::data_cipher(),
            http,
            Some(storage.clone()),
        );
        Self {
            jira: jira().await,
            db,
            api,
            importer,
            storage,
        }
    }

    /// Reads the import at `path`, maps Bob to the member of the test, and
    /// runs the dry run; the import then.
    async fn checked_with_bob(&self, path: &str) -> Value {
        self.work().await;
        let config = self.default_config().await;
        let body = json!({"configId": config});
        let proposal = self
            .ok(Method::POST, &format!("{path}/proposal"), Some(body))
            .await;
        let mut mapping = proposal["mapping"].clone();
        mapping["people"]["bob"] = json!(self.api.session(self.tenant()).member.account_id);
        let projects = json!({"10000": {"key": "SUP", "name": "Support"}});
        self.ok(
            Method::PUT,
            &format!("{path}/mapping"),
            Some(json!({"configId": config, "projects": projects, "mapping": mapping})),
        )
        .await;
        self.ok(Method::POST, &format!("{path}/check"), None).await;
        self.work().await;
        self.ok(Method::GET, path, None).await
    }

    /// Runs the jobs queued (the scans).
    async fn run_jobs(&self) {
        let jobs = worker::jobs::Jobs {
            mailer: infra::email::Mailer::new(
                &infra::config::Secret::new(testkit::smtp_url()),
                "Planner <noreply@example.org>",
            )
            .unwrap(),
            exports: infra::exports::ExportStore::new(self.api.valkey.clone(), self.api.key_prefix.clone()),
            storage: Some(self.storage.clone()),
            clamav: Some(testkit::clamav_addr()),
            public_url: None,
            events: None,
            automation_runs_per_hour: domain::automation::DEFAULT_RUNS_PER_HOUR,
        };
        let runner = worker::jobs::JobRunner::new(self.db.app_pool.clone());
        while runner.next_batch(&jobs).await == Batch::Processed {}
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

    /// Runs the import at `path` again with the rule `rule`, up to its dry
    /// run; its path, and what it foresees.
    async fn again(&self, path: &str, rule: &str) -> (String, Value) {
        let new = self.ok(Method::POST, &format!("{path}/again"), None).await;
        assert_eq!(new["import"]["state"], "reading", "{new}");
        assert_eq!(
            json!(path.rsplit('/').next().unwrap()),
            new["import"]["previousId"]
        );
        let new = format!("{IMPORTS}/{}", new["import"]["id"].as_str().unwrap());
        self.work().await;
        let read = self.ok(Method::GET, &new, None).await;
        assert_eq!(read["import"]["state"], "mapping", "{read}");
        let config = read["configId"].clone();
        let proposal = self
            .ok(
                Method::POST,
                &format!("{new}/proposal"),
                Some(json!({"configId": config})),
            )
            .await;
        let projects = json!({"10000": read["import"]["projects"][0]["target"]});
        let body = json!({"configId": config, "projects": projects, "mapping": proposal["mapping"],
                          "conflictRule": rule});
        self.ok(Method::PUT, &format!("{new}/mapping"), Some(body)).await;
        self.ok(Method::POST, &format!("{new}/check"), None).await;
        self.work().await;
        let checked = self.ok(Method::GET, &new, None).await;
        assert_eq!(checked["import"]["state"], "checked", "{checked}");
        (new, checked)
    }

    /// [`Self::again`] to its end, which the dry run foresaw; its path, and
    /// the import.
    async fn run_again(&self, path: &str, rule: &str) -> (String, Value) {
        let (new, checked) = self.again(path, rule).await;
        self.ok(Method::POST, &format!("{new}/start"), None).await;
        self.work().await;
        let done = self.ok(Method::GET, &new, None).await;
        assert_eq!(done["import"]["state"], "completed", "{done}");
        for count in [
            "created",
            "updated",
            "unchanged",
            "conflicts",
            "skipped",
            "conflictTickets",
            "comments",
            "timeEntries",
        ] {
            assert_eq!(done["report"][count], checked["report"][count], "{count}: {done}");
        }
        (new, done)
    }

    /// Changes fields of a ticket at the source, now.
    fn change(&self, id: &str, more: &Value) {
        let mut source = self.jira.state.lock().unwrap();
        let ticket = source.issues.iter_mut().find(|i| i["id"] == id).unwrap();
        ticket["fields"]["updated"] = json!(now());
        for (name, value) in more.as_object().unwrap() {
            ticket["fields"][name] = value.clone();
        }
    }

    /// The summary and the version of a ticket here.
    async fn here(&self, ticket: &str) -> (String, i64) {
        let ticket = self
            .ok(Method::GET, &format!("/api/v1/issues/{ticket}"), None)
            .await;
        (
            ticket["summary"].as_str().unwrap().to_owned(),
            ticket["version"].as_i64().unwrap(),
        )
    }

    /// Changes the one row `sql` is about, as someone of the organization.
    async fn exec(&self, sql: &'static str) {
        let mut tx = infra::db::begin_tenant_tx(&self.db.app_pool, self.tenant().id)
            .await
            .unwrap();
        let changed = sqlx::query(sql).execute(&mut *tx).await.unwrap();
        assert_eq!(changed.rows_affected(), 1, "{sql}");
        tx.commit().await.unwrap();
    }

    async fn rename(&self, ticket: &str, summary: &str) {
        self.ok(
            Method::PATCH,
            &format!("/api/v1/issues/{ticket}"),
            Some(json!({"summary": summary})),
        )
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

/// A date of the source, later each time.
fn now() -> String {
    use std::sync::atomic::{AtomicI64, Ordering};
    static LATER: AtomicI64 = AtomicI64::new(0);
    let later = time::Duration::milliseconds(LATER.fetch_add(1, Ordering::Relaxed));
    let at = time::OffsetDateTime::now_utc() + later;
    format!(
        "{}T{:02}:{:02}:{:02}.{:03}+0000",
        at.date(),
        at.hour(),
        at.minute(),
        at.second(),
        at.millisecond()
    )
}

/// What an import counts: created, updated, unchanged, conflicts, skipped.
fn counts(import: &Value) -> [i64; 5] {
    ["created", "updated", "unchanged", "conflicts", "skipped"]
        .map(|name| import["report"][name].as_i64().unwrap())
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

#[tokio::test]
async fn comments_time_and_files_follow_their_tickets() {
    let scene = Scene::commented().await;
    let path = scene.import().await;
    let checked = scene.checked_with_bob(&path).await;
    assert_eq!(checked["import"]["state"], "checked", "{checked}");
    let counts = |import: &Value| {
        ["comments", "timeEntries", "files", "filesLeft"].map(|n| import["report"][n].as_i64().unwrap())
    };
    assert_eq!(counts(&checked), [3, 3, 3, 0]);
    let foreseen = findings(&checked);
    for (loss, about) in [
        ("author_unknown", "Eve Gone"),
        ("restriction_lost", ""),
        ("time_split", ""),
        ("file_too_large", "huge.txt"),
    ] {
        assert!(
            foreseen.contains(&(loss.to_owned(), about.to_owned(), 1)),
            "{loss}: {foreseen:?}"
        );
    }
    assert!(scene.jira.state.lock().unwrap().downloaded.is_empty());

    scene.ok(Method::POST, &format!("{path}/start"), None).await;
    scene.work().await;
    let done = scene.ok(Method::GET, &path, None).await;
    assert_eq!(done["import"]["state"], "completed", "{done}");
    assert_eq!(counts(&done), [3, 3, 2, 0], "one file is gone");
    assert!(findings(&done).contains(&("file_unavailable".to_owned(), "gone.txt".to_owned(), 1)));
    assert_eq!(
        scene.jira.state.lock().unwrap().downloaded,
        ["701", "702", "703"],
        "one too large is not even asked"
    );

    // Comments: their author, date and visibility.
    let member = json!(scene.api.session(scene.tenant()).member.account_id);
    let comments = scene.ok(Method::GET, "/api/v1/issues/SUP-2/comments", None).await;
    let comments = comments.as_array().unwrap();
    assert_eq!(comments.len(), 3, "{comments:?}");
    assert_eq!(
        (
            &comments[0]["author"]["id"],
            &comments[0]["createdAt"],
            &comments[0]["visibility"]
        ),
        (&member, &json!("2025-03-05T08:00:00Z"), &json!("public"))
    );
    assert!(comments[0].get("externalAuthor").is_none());
    for comment in &comments[1..] {
        assert_eq!(
            (
                &comment["author"],
                &comment["externalAuthor"],
                &comment["visibility"]
            ),
            (&Value::Null, &json!("Eve Gone"), &json!("internal"))
        );
    }
    assert_eq!(comments[1]["contentHtml"], "<p>Costs too much</p>");
    assert_eq!(comments[1]["editedAt"], "2025-03-07T08:00:00Z");
    assert_eq!(comments[0]["editedAt"], Value::Null);

    // Time: the day of the source, a day at most per entry.
    let time = scene
        .ok(Method::GET, "/api/v1/issues/SUP-2/time-entries", None)
        .await;
    let entries: Vec<(&str, i64, &str)> = time["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            assert_eq!(e["origin"], "import");
            let name = e["externalAuthor"].as_str().unwrap_or("member");
            (
                e["workDate"].as_str().unwrap(),
                e["minutes"].as_i64().unwrap(),
                name,
            )
        })
        .collect();
    assert_eq!(entries.len(), 3);
    assert!(entries.contains(&("2025-03-10", 90, "member")), "{entries:?}");
    assert!(entries.contains(&("2025-03-12", 1440, "Eve Gone")), "{entries:?}");
    assert!(entries.contains(&("2025-03-12", 360, "Eve Gone")), "{entries:?}");

    // Files: through the antivirus, in the quota, never downloadable before.
    let files = async || {
        let files = scene
            .ok(Method::GET, "/api/v1/issues/SUP-2/attachments", None)
            .await;
        let of = |name: &str| {
            let items = files.as_array().unwrap();
            items.iter().find(|f| f["name"] == name).unwrap().clone()
        };
        (of("notes.txt"), of("virus.txt"))
    };
    let (notes, virus) = files().await;
    assert_eq!(
        (&notes["status"], &virus["status"]),
        (&json!("scanning"), &json!("scanning"))
    );
    assert_eq!(
        (&notes["uploadedBy"]["id"], &notes["createdAt"]),
        (&member, &json!("2025-03-09T08:00:00Z"))
    );
    assert_eq!(
        (&virus["uploadedBy"], &virus["externalAuthor"]),
        (&Value::Null, &json!("Eve Gone"))
    );
    scene.run_jobs().await;
    let (notes, virus) = files().await;
    assert_eq!(
        (&notes["status"], &virus["status"]),
        (&json!("clean"), &json!("infected"))
    );
    let mut tx = infra::db::begin_tenant_tx(&scene.db.app_pool, scene.tenant().id)
        .await
        .unwrap();
    assert_eq!(infra::attachments::used_bytes(&mut tx).await.unwrap(), 5);
    drop(tx);

    // Nobody was told, and no account was created.
    assert_eq!(scene.scalar("SELECT count(*) FROM notification").await, 0);
    assert_eq!(scene.scalar("SELECT count(*) FROM outbox_event").await, 0);
    assert_eq!(scene.scalar("SELECT count(*) FROM data_import_file").await, 0);
    let strangers = scene
        .scalar("SELECT count(*) FROM membership m JOIN account a ON a.id = m.account_id WHERE a.display_name = 'Eve Gone'")
        .await;
    assert_eq!(strangers, 0);
}

#[tokio::test]
async fn files_stop_at_the_storage_quota_of_the_organization() {
    let scene = Scene::commented().await;
    let path = scene.import().await;
    // Room for the notes only.
    scene
        .db
        .exec_as_owner(&format!(
            "UPDATE tenant SET storage_quota_bytes = 10 WHERE id = '{}'",
            scene.tenant().id
        ))
        .await;
    let checked = scene.checked_with_bob(&path).await;
    let over = ("file_over_quota".to_owned(), "virus.txt".to_owned(), 1);
    assert_eq!(checked["report"]["files"], 1, "{checked}");
    assert!(findings(&checked).contains(&over));
    scene.ok(Method::POST, &format!("{path}/start"), None).await;
    scene.work().await;
    let done = scene.ok(Method::GET, &path, None).await;
    assert_eq!(done["import"]["state"], "completed", "{done}");
    assert_eq!(done["report"]["files"], 1);
    assert!(findings(&done).contains(&over));
    assert_eq!(scene.scalar("SELECT count(*) FROM attachment").await, 1);
    assert_eq!(scene.jira.state.lock().unwrap().downloaded, ["701"]);
}

#[tokio::test]
async fn files_resume_where_they_stopped() {
    let scene = Scene::commented().await;
    let path = scene.import().await;
    scene.checked_with_bob(&path).await;
    scene.ok(Method::POST, &format!("{path}/start"), None).await;
    // The source goes down after the tickets, then answers again.
    scene.jira.state.lock().unwrap().files_down = 1;
    scene.work().await;
    assert_eq!(scene.state(&path).await, ("writing".to_owned(), None));
    let stopped = scene.ok(Method::GET, &path, None).await;
    assert_eq!(stopped["report"]["filesLeft"], 4, "{stopped}");
    assert_eq!(scene.scalar("SELECT count(*) FROM attachment").await, 0);
    // A token refused stops the import instead of losing every file.
    scene.hurry().await;
    scene.jira.state.lock().unwrap().revoked = true;
    scene.work().await;
    assert_eq!(scene.state(&path).await.1.as_deref(), Some("unauthorized"));
    scene.jira.state.lock().unwrap().revoked = false;
    scene.ok(Method::POST, &format!("{path}/resume"), None).await;
    scene.work().await;
    let done = scene.ok(Method::GET, &path, None).await;
    assert_eq!(done["import"]["state"], "completed", "{done}");
    assert_eq!(
        (&done["report"]["files"], &done["report"]["comments"]),
        (&json!(2), &json!(3))
    );
    assert_eq!(scene.scalar("SELECT count(*) FROM comment").await, 3);
    assert_eq!(scene.scalar("SELECT count(*) FROM time_entry").await, 3);
    assert_eq!(scene.scalar("SELECT count(*) FROM attachment").await, 2);
}

// --- Run again (P01-US04) ----------------------------------------------------

#[tokio::test]
async fn an_import_run_again_without_a_change_handles_nothing() {
    let scene = Scene::new().await;
    let path = scene.started().await;
    let early = scene.call(Method::POST, &format!("{path}/again"), None).await;
    assert_problem(&early, 409, "import.wrong_state");
    scene.work().await;
    let before = scene.here("SUP-2").await;

    // Its date changed, not its values.
    scene.change("10002", &json!({}));
    let (second, done) = scene.run_again(&path, "overwrite").await;
    assert_eq!(counts(&done), [0, 0, 1, 0, 0], "{done}");
    // Read again, for it changed today, and known.
    let (third, done) = scene.run_again(&second, "overwrite").await;
    assert_eq!(counts(&done), [0, 0, 0, 0, 0], "{done}");
    assert_eq!(done["import"]["totalCount"], 0);
    assert_eq!(scene.here("SUP-2").await, before);
    assert_eq!(scene.scalar("SELECT count(*) FROM issue").await, 4);
    assert_eq!(scene.scalar("SELECT count(*) FROM issue_link").await, 1);
    // Only the first one read the whole project, in two pages.
    let since = scene.jira.state.lock().unwrap().since.clone();
    assert_eq!(since.iter().filter(|s| s.is_none()).count(), 2, "{since:?}");
    assert_eq!(since.len(), 4);

    // One at a time.
    let next = scene.ok(Method::POST, &format!("{third}/again"), None).await;
    let other = scene.call(Method::POST, &format!("{path}/again"), None).await;
    assert_problem(&other, 409, "import.already_running");
    let next = format!("{IMPORTS}/{}", next["import"]["id"].as_str().unwrap());
    scene.ok(Method::DELETE, &next, None).await;
    let missing = format!("{IMPORTS}/{}/again", Uuid::nil());
    assert_problem(&scene.call(Method::POST, &missing, None).await, 404, "not_found");

    // The history of the runs, with their figures.
    let list = scene.ok(Method::GET, IMPORTS, None).await;
    let items = list["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["previousId"], items[1]["id"]);
    assert_eq!(
        items[2]["counts"],
        json!({"created": 4, "updated": 0, "conflicts": 0, "skipped": 0})
    );

    // Without a connection to the site, nothing can be read.
    let connections = scene.ok(Method::GET, CONNECTIONS, None).await;
    for connection in connections["items"].as_array().unwrap() {
        let connection = format!("{CONNECTIONS}/{}", connection["id"].as_str().unwrap());
        scene.call(Method::DELETE, &connection, None).await;
    }
    let orphan = scene.call(Method::POST, &format!("{third}/again"), None).await;
    assert_eq!(orphan.1["code"], "import.source_unreachable", "{orphan:?}");
    assert_eq!(orphan.1["errors"][0]["code"], "connection_missing");
}

#[tokio::test]
async fn only_what_changed_at_the_source_comes_again() {
    let scene = Scene::new().await;
    let path = scene.started().await;
    scene.work().await;
    // Changed here alone.
    scene.rename("SUP-7", "Payments, here").await;
    // At the source: new values, some of them gone, a new ticket, and one
    // whose number was taken here meanwhile.
    scene.change(
        "10002",
        &json!({"summary": "Pay by any card", "customfield_1": null, "duedate": null, "parent": null,
                "status": {"id": "s-Done", "name": "Done", "statusCategory": {"key": "done"}}}),
    );
    let form = scene
        .ok(Method::GET, "/api/v1/projects/SUP/issue-form", None)
        .await;
    let mine = json!({"summary": "Mine", "typeId": form["types"][1]["id"], "priority": "medium"});
    let mine = scene
        .ok(Method::POST, "/api/v1/projects/SUP/issues", Some(mine))
        .await;
    assert_eq!(mine["key"], "SUP-8");
    {
        let mut source = scene.jira.state.lock().unwrap();
        for (number, summary) in [(8, "Taken"), (12, "Kept")] {
            let more = json!({"updated": now(), "parent": {"id": "10007", "key": "SUP-7"}});
            let new = issue(number, summary, ("Task", false), ("To Do", "new"), more);
            source.issues.push(new);
        }
    }

    let (_, done) = scene.run_again(&path, "report").await;
    assert_eq!(counts(&done), [2, 1, 0, 0, 0], "{done}");
    assert_eq!(
        findings(&done).iter().filter(|f| f.0 == "number_taken").count(),
        1,
        "{done}"
    );
    assert_eq!(
        done["import"]["counts"],
        json!({"created": 2, "updated": 1, "conflicts": 0, "skipped": 0})
    );
    let task = scene
        .ok(Method::GET, "/api/v1/issues/SUP-2?expand=parent,links", None)
        .await;
    assert_eq!(task["summary"], "Pay by any card");
    assert_eq!(task["status"]["category"], "done");
    assert_eq!(
        (&task["dueDate"], &task["startDate"]),
        (&Value::Null, &json!("2025-05-01"))
    );
    assert!(
        !task["fields"].to_string().contains("Severe"),
        "{}",
        task["fields"]
    );
    assert!(task["parent"].is_null(), "{}", task["parent"]);
    assert_eq!(task["links"].as_array().unwrap().len(), 1);
    assert_eq!(scene.here("SUP-7").await.0, "Payments, here");
    assert_eq!(scene.here("SUP-12").await.0, "Kept");
    assert_eq!(scene.here("SUP-13").await.0, "Taken");

    // In the history, and nobody was told.
    let history = scene.ok(Method::GET, "/api/v1/issues/SUP-2/activity", None).await;
    let entries = history["items"].as_array().unwrap();
    assert!(
        entries
            .iter()
            .any(|e| e["origin"] == "import" && e.to_string().contains("Pay by any card")),
        "{history}"
    );
    let told = "SELECT count(*) FROM outbox_event WHERE payload ->> 'key' = 'SUP-2'";
    assert_eq!(scene.scalar(told).await, 0);
}

#[tokio::test]
async fn a_ticket_changed_on_both_sides_follows_the_rule() {
    let scene = Scene::new().await;
    let path = scene.started().await;
    scene.work().await;
    scene.rename("SUP-4", "Ours").await;
    scene.change("10004", &json!({"summary": "Theirs"}));

    // Reported, each time, until someone decides.
    let conflict = json!([{"externalKey": "SUP-4", "key": "SUP-4"}]);
    let (second, done) = scene.run_again(&path, "report").await;
    assert_eq!(counts(&done), [0, 0, 0, 1, 0], "{done}");
    assert_eq!(done["report"]["conflictTickets"], conflict);
    assert_eq!(scene.here("SUP-4").await.0, "Ours");
    let (third, done) = scene.run_again(&second, "report").await;
    assert_eq!(done["report"]["conflictTickets"], conflict);

    // Kept: no longer asked about, until the source changes again.
    let (fourth, done) = scene.run_again(&third, "keep").await;
    assert_eq!(counts(&done), [0, 0, 0, 1, 0], "{done}");
    assert_eq!(scene.here("SUP-4").await.0, "Ours");
    let (fifth, done) = scene.run_again(&fourth, "keep").await;
    assert_eq!(counts(&done), [0, 0, 0, 0, 0], "{done}");

    // Someone commented on it there: its values did not change.
    scene.change("10004", &json!({}));
    let (sixth, done) = scene.run_again(&fifth, "overwrite").await;
    assert_eq!(counts(&done), [0, 0, 1, 0, 0], "{done}");
    assert_eq!(scene.here("SUP-4").await.0, "Ours");

    // Overwritten, and both sides hold the same again.
    scene.change("10004", &json!({"summary": "Theirs again"}));
    let (seventh, done) = scene.run_again(&sixth, "overwrite").await;
    assert_eq!(counts(&done), [0, 0, 0, 1, 0], "{done}");
    assert_eq!(scene.here("SUP-4").await.0, "Theirs again");
    scene.change("10004", &json!({"summary": "Theirs, last"}));
    let (_, done) = scene.run_again(&seventh, "report").await;
    assert_eq!(counts(&done), [0, 1, 0, 0, 0], "{done}");
    assert_eq!(scene.here("SUP-4").await.0, "Theirs, last");
}

#[tokio::test]
async fn the_same_change_on_both_sides_is_no_conflict() {
    let scene = Scene::new().await;
    let path = scene.started().await;
    scene.work().await;
    scene.rename("SUP-4", "Agreed").await;
    scene.change("10004", &json!({"summary": "Agreed"}));
    let (second, done) = scene.run_again(&path, "report").await;
    assert_eq!(counts(&done), [0, 0, 1, 0, 0], "{done}");
    scene.change("10004", &json!({"summary": "Theirs"}));
    let (_, done) = scene.run_again(&second, "report").await;
    assert_eq!(counts(&done), [0, 1, 0, 0, 0], "{done}");
}

#[tokio::test]
async fn a_ticket_that_cannot_follow_its_source_stays_and_is_reported() {
    let scene = Scene::new().await;
    let path = scene.started().await;
    scene.work().await;
    // A bug cannot hold the task under this epic.
    let done_status = json!({"id": "s-Done", "name": "Done", "statusCategory": {"key": "done"}});
    scene.change(
        "10007",
        &json!({"summary": "Changed", "issuetype": {"id": "t-Bug", "name": "Bug", "subtask": false},
                "status": done_status}),
    );
    // Gone to another project here.
    let node = json!({"type": "project", "name": "Operations", "key": "OPS"});
    scene.ok(Method::POST, "/api/v1/nodes", Some(node)).await;
    scene.exec(
            "UPDATE issue SET project_id = (SELECT id FROM node WHERE key = 'OPS'), key = 'OPS-1', key_number = 1 \
             WHERE key = 'SUP-4'",
        )
        .await;
    scene.change("10004", &json!({"summary": "Changed"}));

    let (second, done) = scene.run_again(&path, "overwrite").await;
    assert_eq!(counts(&done), [0, 0, 0, 0, 2], "{done}");
    let mut left = findings(&done);
    left.sort();
    assert_eq!(
        left,
        [
            ("moved_here".to_owned(), String::new(), 1),
            ("type_kept".to_owned(), String::new(), 1)
        ]
    );
    assert_eq!(scene.here("SUP-7").await.0, "Payments");
    assert_eq!(scene.here("OPS-1").await.0, "Card refused");

    // Read again the next time: it may follow then.
    scene.change(
        "10007",
        &json!({"issuetype": {"id": "t-Epic", "name": "Epic", "subtask": false},
                "status": {"id": "s-To Do", "name": "To Do", "statusCategory": {"key": "new"}}}),
    );
    let (_, done) = scene.run_again(&second, "overwrite").await;
    assert_eq!(counts(&done), [0, 1, 0, 0, 1], "{done}");
    assert_eq!(scene.here("SUP-7").await.0, "Changed");
}

#[tokio::test]
async fn what_a_plain_import_skips_comes_when_it_is_run_again() {
    let scene = Scene::new().await;
    let path = scene.started().await;
    scene.work().await;
    let first = scene.ok(Method::GET, &path, None).await;
    // Long before the next import.
    scene.change(
        "10004",
        &json!({"summary": "Theirs", "updated": "2025-06-01T08:00:00.000+0000"}),
    );
    // Not run again: another import of the same project.
    let other = scene.import().await;
    scene.work().await;
    let project = first["import"]["projects"][0]["projectId"].clone();
    scene.map(&other, json!({"projectId": project})).await;
    scene.ok(Method::POST, &format!("{other}/check"), None).await;
    scene.work().await;
    scene.ok(Method::POST, &format!("{other}/start"), None).await;
    scene.work().await;
    assert_eq!(scene.here("SUP-4").await.0, "Card refused");

    let (_, done) = scene.run_again(&other, "report").await;
    assert_eq!(counts(&done), [0, 1, 0, 0, 0], "{done}");
    assert_eq!(scene.here("SUP-4").await.0, "Theirs");
}

#[tokio::test]
async fn an_import_run_again_stays_in_its_project() {
    let scene = Scene::new().await;
    let path = scene.started().await;
    scene.work().await;
    let node = json!({"type": "project", "name": "Operations", "key": "OPS"});
    let node = scene.ok(Method::POST, "/api/v1/nodes", Some(node)).await;
    let new = scene.ok(Method::POST, &format!("{path}/again"), None).await;
    let new = format!("{IMPORTS}/{}", new["import"]["id"].as_str().unwrap());
    scene.work().await;
    let config = scene.default_config().await;
    let mapping = scene.ok(Method::GET, &new, None).await["mapping"].clone();
    for target in [
        json!({"projectId": node["id"]}),
        json!({"key": "NEW", "name": "New"}),
    ] {
        let body = json!({"configId": config, "projects": {"10000": target}, "mapping": mapping});
        let refused = scene
            .call(Method::PUT, &format!("{new}/mapping"), Some(body))
            .await;
        assert_problem(&refused, 400, "validation_failed");
        let error = &refused.1["errors"][0];
        assert_eq!(
            (&error["field"], &error["code"]),
            (&json!("projects.10000.projectId"), &json!("immutable"))
        );
    }
}

#[tokio::test]
async fn what_is_added_to_tickets_comes_again_once() {
    let scene = Scene::commented().await;
    let bob = json!({"accountId": "bob", "displayName": "Bob Elsewhere"});
    let comment = |id: &str, text: &str| {
        json!({"id": id, "author": bob, "body": paragraph(text), "jsdPublic": false,
               "created": "2025-03-05T08:00:00.000+0000", "updated": "2025-03-06T08:00:00.000+0000"})
    };
    let all = |comments: &[Value]| json!({"startAt": 0, "maxResults": 100, "total": comments.len(), "comments": comments});
    let work = |id: &str, seconds: i64| {
        json!({"id": id, "author": bob, "started": "2025-03-10T10:00:00.000+0000", "timeSpentSeconds": seconds,
               "created": "2025-03-11T08:00:00.000+0000"})
    };
    let logged =
        |work: &[Value]| json!({"startAt": 0, "maxResults": 100, "total": work.len(), "worklogs": work});
    scene.change(
        "10002",
        &json!({"comment": all(&["501", "502", "503"].map(|id| comment(id, "First"))),
                "worklog": logged(&["601", "602", "603"].map(|id| work(id, 3600)))}),
    );
    let path = scene.import().await;
    scene.checked_with_bob(&path).await;
    scene.ok(Method::POST, &format!("{path}/start"), None).await;
    scene.work().await;
    scene.jira.state.lock().unwrap().downloaded.clear();

    // Here, one comment edited and one deleted, one entry edited and one
    // deleted.
    for change in [
        "UPDATE comment SET content_html = '<p>Ours</p>', version = version + 1 WHERE external_id = '502'",
        "UPDATE comment SET content = NULL, content_html = NULL, deleted_at = now(), version = version + 1 \
         WHERE external_id = '503'",
        "UPDATE time_entry SET minutes = 5, version = version + 1 WHERE external_id = '602'",
        "DELETE FROM time_entry WHERE external_id = '603'",
    ] {
        scene.exec(change).await;
    }

    // At the source, all of them changed, and there is one more of each; the
    // values of the ticket did not change.
    let notes = {
        let mut source = scene.jira.state.lock().unwrap();
        source.files.insert("705".to_owned(), b"more".to_vec());
        source.issues[0]["fields"]["attachment"][0].clone()
    };
    let file = json!({"id": "705", "author": null, "filename": "more.txt", "size": 4, "mimeType": "text/plain",
                      "created": "2025-03-09T08:00:00.000+0000"});
    scene.change(
        "10002",
        &json!({"comment": all(&["501", "502", "503", "504"].map(|id| comment(id, "Second"))),
                "worklog": logged(&["601", "602", "603", "604"].map(|id| work(id, 7200))),
                "attachment": [notes, file]}),
    );
    let (second, done) = scene.run_again(&path, "report").await;
    assert_eq!(counts(&done), [0, 0, 1, 0, 0], "{done}");
    let added = ["comments", "timeEntries", "files"].map(|n| done["report"][n].as_i64().unwrap());
    assert_eq!(added, [1, 1, 1], "{done}");
    assert_eq!(scene.jira.state.lock().unwrap().downloaded, ["705"]);

    let comments = scene.ok(Method::GET, "/api/v1/issues/SUP-2/comments", None).await;
    let mut texts: Vec<&str> = comments
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["contentHtml"].as_str())
        .collect();
    texts.sort_unstable();
    assert_eq!(
        texts,
        ["<p>Ours</p>", "<p>Second</p>", "<p>Second</p>"],
        "{comments}"
    );
    let time = scene
        .ok(Method::GET, "/api/v1/issues/SUP-2/time-entries", None)
        .await;
    let mut minutes: Vec<i64> = time["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["minutes"].as_i64().unwrap())
        .collect();
    minutes.sort_unstable();
    assert_eq!(minutes, [5, 120, 120]);

    // A comment brought up to date still is one nobody here touched.
    scene.change("10002", &json!({"comment": all(&[comment("501", "Third")])}));
    scene.run_again(&second, "report").await;
    let comments = scene.ok(Method::GET, "/api/v1/issues/SUP-2/comments", None).await;
    assert!(comments.to_string().contains("<p>Third</p>"), "{comments}");
}
