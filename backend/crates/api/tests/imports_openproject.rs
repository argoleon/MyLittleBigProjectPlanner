//! Integration tests of the imports from OpenProject (P01-US03) on real
//! PostgreSQL, Valkey and storage, against a server answering as OpenProject
//! does: the connection, the work packages with their hierarchy, relations,
//! comments, time and files, and what the dry run says of the rest. What
//! every source shares is tested in `imports.rs`.

#![allow(clippy::unwrap_used, clippy::too_many_lines)]

mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use common::{TestApi, json, multi, start};
use infra::sqlx;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};
use worker::Batch;
use worker::imports::Importer;

const CONNECTIONS: &str = "/api/v1/import-connections";
const IMPORTS: &str = "/api/v1/imports";
const TOKEN: &str = "recorded-token";
/// `apikey:recorded-token`, as HTTP Basic sends it.
const CREDENTIALS: &str = "Basic YXBpa2V5OnJlY29yZGVkLXRva2Vu"; // gitleaks:allow
/// Most items the recorded server gives per page, whatever is asked.
const MAX_PAGE: usize = 2;

// --- The recorded OpenProject server -----------------------------------------

#[derive(Debug, Default)]
struct Recorded {
    work_packages: Vec<Value>,
    relations: Vec<Value>,
    time_entries: Vec<Value>,
    /// Comments and files, by work package.
    activities: BTreeMap<String, Vec<Value>>,
    attachments: BTreeMap<String, Vec<Value>>,
    /// Where the files are stored: another site.
    storage: String,
    /// The version knows no entry but of a work package.
    old_time_filter: bool,
    /// The account may not see the time.
    no_time: bool,
    /// Pages of work packages asked.
    asked: Vec<usize>,
    /// Whether a work package is deleted after the first page.
    shrinks: bool,
    /// Requests for each person.
    people: BTreeMap<String, usize>,
}

type Shared = State<Arc<Mutex<Recorded>>>;
type Asked = Query<BTreeMap<String, String>>;

/// A page of `items`, as `asked`.
fn collection(items: &[Value], asked: &BTreeMap<String, String>) -> Value {
    let size = asked["pageSize"].parse::<usize>().unwrap().min(MAX_PAGE);
    let offset: usize = asked["offset"].parse().unwrap();
    let page: Vec<&Value> = items.iter().skip((offset - 1) * size).take(size).collect();
    json!({"_type": "Collection", "total": items.len(), "count": page.len(), "pageSize": size,
           "offset": offset, "_embedded": {"elements": page}})
}

/// A list the server always gives whole.
fn whole(items: &[Value]) -> Value {
    json!({"_type": "Collection", "total": items.len(), "count": items.len(), "_embedded": {"elements": items}})
}

fn refusal(status: StatusCode, id: &str) -> Response {
    let body = json!({"_type": "Error", "errorIdentifier": format!("urn:openproject-org:api:v3:errors:{id}"),
                      "message": "secret of the source"});
    (status, axum::Json(body)).into_response()
}

async fn answer(
    State(state): Shared,
    headers: HeaderMap,
    Path(path): Path<String>,
    Query(asked): Asked,
) -> Response {
    let sent = headers.get("authorization").and_then(|v| v.to_str().ok());
    if sent != Some(CREDENTIALS) {
        return refusal(StatusCode::UNAUTHORIZED, "Unauthenticated");
    }
    let mut state = state.lock().unwrap();
    let filters: Value = asked
        .get("filters")
        .map_or(Value::Null, |f| serde_json::from_str(f).unwrap());
    let parts: Vec<&str> = path.split('/').collect();
    let body = match parts.as_slice() {
        ["users", "me"] => json!({"_type": "User", "id": 4, "name": "Ana Source"}),
        ["users", id] => {
            *state.people.entry((*id).to_owned()).or_default() += 1;
            match *id {
                "5" => {
                    json!({"_type": "User", "id": 5, "name": "Bob Elsewhere", "email": "bob@example.test"})
                }
                "6" => json!({"_type": "User", "id": 6, "name": "Eve Gone"}),
                _ => return refusal(StatusCode::NOT_FOUND, "NotFound"),
            }
        }
        ["projects"] => {
            assert_eq!(filters, json!([{"active": {"operator": "=", "values": ["t"]}}]));
            collection(
                &[
                    json!({"_type": "Project", "id": 3, "identifier": "web-shop", "name": "Web shop"}),
                    json!({"_type": "Project", "id": 8, "identifier": "wiki", "name": "Wiki"}),
                    json!({"_type": "Project", "id": 9, "identifier": "zoo", "name": "Zoo"}),
                ],
                &asked,
            )
        }
        ["projects", "3", "work_packages"] => {
            // The closed ones too; those changed since when run again.
            let since = filters[0]["updatedAt"]["values"][0].as_str().map(str::to_owned);
            if since.is_none() {
                assert_eq!(filters, json!([]));
            } else {
                assert_eq!(filters[0]["updatedAt"]["operator"], "<>d");
            }
            let changed = |ticket: &&Value| {
                let at = ticket["updatedAt"].as_str().unwrap();
                since.as_deref().is_none_or(|since| at >= since)
            };
            let found: Vec<Value> = state.work_packages.iter().filter(changed).cloned().collect();
            assert_eq!(asked["includeSubprojects"], "false");
            assert_eq!(asked["sortBy"], r#"[["id","asc"]]"#);
            let page = collection(&found, &asked);
            if asked["pageSize"] != "1" {
                state.asked.push(asked["offset"].parse().unwrap());
                if std::mem::take(&mut state.shrinks) {
                    state.work_packages.remove(0);
                }
            }
            page
        }
        ["statuses"] => whole(&[
            json!({"id": 1, "name": "New", "isClosed": false, "isDefault": true}),
            json!({"id": 7, "name": "In progress", "isClosed": false, "isDefault": false}),
            json!({"id": 12, "name": "Closed", "isClosed": true, "isDefault": false}),
        ]),
        ["work_packages", "schemas", _] => json!({
            "_type": "Schema", "_dependencies": [],
            "subject": {"type": "String", "name": "Subject", "required": true},
            "version": {"type": "Version", "name": "Version", "location": "_links"},
            "customField1": {"type": "CustomOption", "name": "Severity level", "location": "_links"},
            "customField2": {"type": "Boolean", "name": "Regression"},
        }),
        ["relations"] => {
            let ids = filters[0]["involved"]["values"].as_array().unwrap();
            let side = |relation: &Value, side: &str| {
                let href = relation["_links"][side]["href"].as_str().unwrap();
                json!(href.rsplit('/').next().unwrap())
            };
            let found: Vec<Value> = state
                .relations
                .iter()
                .filter(|r| ids.contains(&side(r, "from")) || ids.contains(&side(r, "to")))
                .cloned()
                .collect();
            collection(&found, &asked)
        }
        ["time_entries"] if state.no_time => return refusal(StatusCode::FORBIDDEN, "MissingPermission"),
        ["time_entries"] if filters[0].get("project_id").is_some() => {
            assert_eq!(filters[0]["project_id"]["values"], json!(["3"]));
            let since = filters[1]["updated_at"]["values"][0].as_str().unwrap();
            let changed = |entry: &&Value| entry["updatedAt"].as_str().is_some_and(|at| at >= since);
            let found: Vec<Value> = state.time_entries.iter().filter(changed).cloned().collect();
            collection(&found, &asked)
        }
        ["work_packages", id] => match state
            .work_packages
            .iter()
            .find(|w| w["id"].as_u64() == id.parse().ok())
        {
            Some(found) => found.clone(),
            None => return refusal(StatusCode::NOT_FOUND, "NotFound"),
        },
        ["time_entries"] => {
            let ids = if filters[0].get("work_package").is_some() {
                &filters[0]["work_package"]["values"]
            } else if state.old_time_filter {
                return refusal(StatusCode::BAD_REQUEST, "InvalidQuery");
            } else {
                &filters[1]["entity_id"]["values"]
            };
            let ids = ids.as_array().unwrap();
            let found: Vec<Value> = state
                .time_entries
                .iter()
                .filter(|entry| ids.contains(&entry["of"]))
                .cloned()
                .collect();
            collection(&found, &asked)
        }
        ["work_packages", id, "activities"] => whole(state.activities.get(*id).map_or(&[], Vec::as_slice)),
        ["work_packages", id, "attachments"] => whole(state.attachments.get(*id).map_or(&[], Vec::as_slice)),
        ["attachments", "81", "content"] => return "notes".into_response(),
        ["attachments", "82", "content"] => {
            return Redirect::to(&format!("{}/bucket/82?signature=x", state.storage)).into_response();
        }
        // In quarantine, and one behind a page to sign in.
        ["attachments", "83", "content"] => {
            return refusal(StatusCode::FORBIDDEN, "MissingPermission");
        }
        ["attachments", "84", "content"] => return Redirect::to("/login").into_response(),
        _ => panic!("unexpected request: {path}"),
    };
    axum::Json(body).into_response()
}

async fn serve(app: axum::Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let site = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    site
}

/// Where the instance keeps its files: knows no token.
async fn stored(headers: HeaderMap, Query(asked): Asked) -> Response {
    assert!(
        headers.get("authorization").is_none(),
        "the token stays with its site"
    );
    assert_eq!(asked["signature"], "x");
    "far".into_response()
}

fn to(kind: &str, id: u32, title: &str) -> Value {
    // An instance under a path: its links say so.
    json!({"href": format!("/op/api/v3/{kind}/{id}"), "title": title})
}

fn work_package(
    id: u32,
    subject: &str,
    kind: (u32, &str),
    status: u32,
    more: &Value,
    links: &Value,
) -> Value {
    let mut ticket = json!({
        "_type": "WorkPackage", "id": id, "subject": subject,
        "description": {"format": "markdown", "raw": "", "html": ""},
        "createdAt": "2025-03-04T03:06:07.000Z", "updatedAt": "2025-04-05T06:07:08.000Z",
        "customField2": null,
        "_links": {
            "type": to("types", kind.0, kind.1),
            "status": to("statuses", status, "?"),
            "priority": to("priorities", 8, "High"),
            "project": to("projects", 3, "Web shop"),
            "author": to("users", 5, "Bob Elsewhere"),
            "assignee": {"href": null},
            "parent": {"href": null, "title": null},
            "schema": {"href": format!("/op/api/v3/work_packages/schemas/3-{}", kind.0)},
            "customField1": {"href": null, "title": null},
        },
    });
    for (name, value) in more.as_object().unwrap() {
        ticket[name] = value.clone();
    }
    for (name, value) in links.as_object().unwrap() {
        ticket["_links"][name] = value.clone();
    }
    ticket
}

fn relation(id: u32, kind: &str, from: u32, to_id: u32, lag: &Value) -> Value {
    json!({"_type": "Relation", "id": id, "type": kind, "lag": lag, "_links": {
        "from": to("work_packages", from, "?"), "to": to("work_packages", to_id, "?")}})
}

/// An epic with two tasks and a bug, a feature with a task no configuration
/// here allows under it, and every kind of relation.
fn recorded(storage: String) -> Recorded {
    let (epic, task, bug, feature) = ((5, "Epic"), (1, "Task"), (7, "Bug"), (4, "Feature"));
    let under = |id: u32| json!({"parent": to("work_packages", id, "?")});
    let person = |id: u32| to("users", id, if id == 5 { "Bob Elsewhere" } else { "Eve Gone" });
    let activity = |id: u32, by: u32, raw: &str, internal: bool| {
        json!({"_type": "Activity::Comment", "id": id, "version": id, "internal": internal,
               "comment": {"format": "markdown", "raw": raw, "html": ""}, "details": [],
               "createdAt": "2025-03-05T08:00:00.000Z", "updatedAt": "2025-03-05T08:00:00.000Z",
               "_links": {"user": person(by)}})
    };
    let file = |id: u32, name: &str| {
        json!({"_type": "Attachment", "id": id, "fileName": name, "fileSize": 5, "contentType": "text/plain",
               "status": "uploaded", "createdAt": "2025-03-09T08:00:00.000Z", "_links": {"author": person(6)}})
    };
    let entry = |id: u32, by: u32, hours: Value, comment: &str| {
        json!({"_type": "TimeEntry", "id": id, "of": "102", "hours": hours, "spentOn": "2025-03-10",
               "comment": {"format": "plain", "raw": comment}, "createdAt": "2025-03-11T08:00:00.000Z",
               "_links": {"user": person(by), "entity": to("work_packages", 102, "?"),
                          "workPackage": to("work_packages", 102, "?")}})
    };
    let mut with_file = activity(503, 5, "With a picture", false);
    with_file["_embedded"] = json!({"attachments": whole(&[file(81, "notes.txt"), file(82, "far.txt")])});
    Recorded {
        work_packages: vec![
            work_package(101, "Shop", epic, 1, &json!({}), &json!({})),
            work_package(
                102,
                "Pay by card",
                task,
                7,
                &json!({
                    "description": {"format": "markdown", "raw": "**Now**, see [plan](/projects/web-shop)"},
                    "startDate": "2025-05-01", "dueDate": "2025-05-20",
                    "estimatedTime": "PT7H30M", "customField2": true,
                }),
                &json!({
                    "parent": to("work_packages", 101, "Shop"),
                    "assignee": person(6),
                    "customField1": {"href": "/op/api/v3/custom_options/1", "title": "Severe"},
                    "version": to("versions", 2, "2.0"),
                }),
            ),
            work_package(103, "Ask the bank", task, 1, &json!({}), &under(101)),
            work_package(110, "Card refused", bug, 12, &json!({}), &under(101)),
            work_package(120, "Vouchers", feature, 1, &json!({}), &json!({})),
            work_package(121, "Print them", task, 1, &json!({}), &under(120)),
        ],
        relations: vec![
            relation(1, "follows", 103, 102, &json!(2)),
            relation(2, "blocks", 110, 102, &Value::Null),
            relation(3, "requires", 120, 101, &Value::Null),
            relation(4, "includes", 120, 103, &Value::Null),
            relation(5, "duplicates", 110, 103, &Value::Null),
            relation(6, "relates", 102, 999, &Value::Null),
        ],
        time_entries: vec![
            entry(601, 5, json!("PT1H30M"), "Setup"),
            entry(602, 6, json!("PT45M"), ""),
            entry(603, 5, Value::Null, "still running"),
        ],
        activities: BTreeMap::from([(
            "102".to_owned(),
            vec![
                // A change of status, which says nothing.
                activity(500, 5, "", false),
                activity(501, 5, "We *look* at it", false),
                activity(502, 6, "Costs too much", true),
                with_file,
            ],
        )]),
        attachments: BTreeMap::from([(
            "102".to_owned(),
            vec![file(81, "notes.txt"), file(83, "odd.txt"), file(84, "lost.txt")],
        )]),
        storage,
        ..Recorded::default()
    }
}

// --- Helpers -----------------------------------------------------------------

struct Scene {
    db: TestDb,
    api: TestApi,
    site: String,
    state: Arc<Mutex<Recorded>>,
    importer: Importer,
}

impl Scene {
    async fn new() -> Self {
        let storage = serve(axum::Router::new().route("/bucket/82", get(stored))).await;
        let state = Arc::new(Mutex::new(recorded(storage)));
        let app = axum::Router::new()
            .route("/op/api/v3/{*path}", get(answer))
            .with_state(state.clone());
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
            Some(testkit::storage().await),
        );
        Self {
            site: format!("{}/op", serve(app).await),
            state,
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
        json(request.send().await.unwrap()).await
    }

    async fn ok(&self, method: Method, path: &str, body: Option<Value>) -> Value {
        let (status, answer) = self.call(method, path, body).await;
        assert!((200..300).contains(&status), "{path}: {status} {answer}");
        answer
    }

    async fn work(&self) {
        assert_eq!(self.importer.next().await, Batch::Processed);
    }

    fn connection(&self) -> Value {
        json!({"system": "openproject", "name": "OpenProject", "site": self.site, "token": TOKEN})
    }

    /// Asks for an import of the recorded project, and reads it; its path.
    async fn read(&self) -> String {
        let connection = self.ok(Method::POST, CONNECTIONS, Some(self.connection())).await;
        let projects = json!([{"id": "3", "key": "web-shop", "name": "Web shop"}]);
        let body = json!({"connectionId": connection["id"], "projects": projects});
        let import = self.ok(Method::POST, IMPORTS, Some(body)).await;
        assert_eq!(import["import"]["system"], "openproject");
        self.work().await;
        format!("{IMPORTS}/{}", import["import"]["id"].as_str().unwrap())
    }

    /// Maps the import at `path` as proposed but for Bob, the member of the
    /// test, to a new project `SHOP`; the import after its dry run.
    async fn checked(&self, path: &str) -> Value {
        let configs = self.ok(Method::GET, "/api/v1/project-configs", None).await;
        let config = configs["items"][0]["id"].clone();
        let body = json!({"configId": config});
        let proposal = self
            .ok(Method::POST, &format!("{path}/proposal"), Some(body))
            .await;
        let mut mapping = proposal["mapping"].clone();
        mapping["people"]["5"] = json!(self.api.session(self.tenant()).member.account_id);
        let projects = json!({"3": {"key": "SHOP", "name": "Web shop"}});
        let body = json!({"configId": config, "projects": projects, "mapping": mapping});
        self.ok(Method::PUT, &format!("{path}/mapping"), Some(body)).await;
        self.ok(Method::POST, &format!("{path}/check"), None).await;
        self.work().await;
        self.ok(Method::GET, path, None).await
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
async fn a_connection_needs_only_a_token_and_keeps_its_tool() {
    let scene = Scene::new().await;
    let created = scene
        .ok(Method::POST, CONNECTIONS, Some(scene.connection()))
        .await;
    assert_eq!(
        (&created["system"], &created["login"]),
        (&json!("openproject"), &Value::Null)
    );
    let path = format!("{CONNECTIONS}/{}", created["id"].as_str().unwrap());
    let listed = scene.ok(Method::GET, &format!("{path}/projects"), None).await;
    assert_eq!(listed["account"], "Ana Source");
    // All of them, though the server gives two at a time.
    let keys: Vec<&str> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["web-shop", "wiki", "zoo"]);

    // Its tool cannot change; Jira still needs a login.
    let mut body = scene.connection();
    body["system"] = json!("jira");
    for (method, path, field, code) in [
        (Method::PUT, path.as_str(), "system", "immutable"),
        (Method::POST, CONNECTIONS, "login", "required"),
    ] {
        let refused = scene.call(method, path, Some(body.clone())).await;
        assert_eq!(refused.0, 400, "{}", refused.1);
        assert_eq!(
            (&refused.1["errors"][0]["field"], &refused.1["errors"][0]["code"]),
            (&json!(field), &json!(code))
        );
    }

    // A wrong token, told without what the source says.
    let mut body = scene.connection();
    body["token"] = json!("wrong");
    scene.ok(Method::PUT, &path, Some(body)).await;
    let refused = scene.call(Method::GET, &format!("{path}/projects"), None).await;
    assert_eq!(refused.0, 502);
    assert_eq!(refused.1["errors"][0]["code"], "unauthorized");
    assert!(!refused.1.to_string().contains("secret of the source"));
}

#[tokio::test]
async fn work_packages_come_with_their_hierarchy_and_relations() {
    let scene = Scene::new().await;
    let path = scene.read().await;
    let read = scene.ok(Method::GET, &path, None).await;
    assert_eq!(read["import"]["state"], "mapping", "{read}");
    assert_eq!(read["import"]["doneCount"], 6);
    assert_eq!(scene.state.lock().unwrap().asked, [1, 2, 3]);
    // Everyone once, whatever the number of pages.
    assert!(scene.state.lock().unwrap().people.values().all(|n| *n == 1));
    let people = read["catalog"]["people"].as_array().unwrap();
    assert!(
        people.iter().any(|p| p["email"] == "bob@example.test"),
        "{people:?}"
    );

    let checked = scene.checked(&path).await;
    assert_eq!(checked["import"]["state"], "checked", "{checked}");
    assert_eq!(checked["report"]["created"], 6, "{checked}");
    let foreseen = findings(&checked);
    for (loss, about) in [
        // What this version cannot represent, from both sides.
        ("link_kind_changed", "includes"),
        ("link_outside", "999"),
        ("parent_not_allowed", ""),
    ] {
        assert!(
            foreseen.iter().any(|(l, a, _)| l == loss && a == about),
            "{loss}: {foreseen:?}"
        );
    }
    assert!(
        !foreseen.iter().any(|(_, about, _)| about == "follows"),
        "{foreseen:?}"
    );
    assert_eq!(scene.scalar("SELECT count(*) FROM issue").await, 0);

    scene.ok(Method::POST, &format!("{path}/start"), None).await;
    scene.work().await;
    let done = scene.ok(Method::GET, &path, None).await;
    assert_eq!(done["import"]["state"], "completed", "{done}");
    assert_eq!(
        (&done["report"]["created"], &done["report"]["linked"]),
        (&json!(6), &json!(5)),
        "{done}"
    );

    // The ticket as it is at the source, under the same number.
    let task = scene
        .ok(Method::GET, "/api/v1/issues/SHOP-102?expand=parent,links", None)
        .await;
    assert_eq!(task["summary"], "Pay by card");
    let description = task["descriptionHtml"].as_str().unwrap();
    assert!(
        description.starts_with("<p><strong>Now</strong>, see <a href=\"http"),
        "{description}"
    );
    assert_eq!(task["status"]["category"], "in_progress");
    assert_eq!(task["priority"], "high");
    assert_eq!(task["parent"]["key"], "SHOP-101");
    assert_eq!(
        (&task["startDate"], &task["dueDate"]),
        (&json!("2025-05-01"), &json!("2025-05-20"))
    );
    assert_eq!(task["createdAt"], "2025-03-04T03:06:07Z");
    let fields = task["fields"].to_string();
    for value in ["Severe", "2.0", "7.5", "true"] {
        assert!(fields.contains(value), "{value}: {fields}");
    }
    assert_eq!(
        task["externalRefs"],
        json!([{"system": "openproject", "key": "102", "url": format!("{}/work_packages/102", scene.site)}])
    );
    let bug = scene
        .ok(Method::GET, "/api/v1/issues/SHOP-110?expand=parent", None)
        .await;
    assert_eq!(
        (&bug["parent"]["key"], &bug["status"]["category"]),
        (&json!("SHOP-101"), &json!("done"))
    );
    let alone = scene
        .ok(Method::GET, "/api/v1/issues/SHOP-121?expand=parent", None)
        .await;
    assert_eq!(alone["parent"], Value::Null);

    // Each relation once, in its direction, a dependency with its days.
    let stored = async |kind: &str, source: u32, target: u32| {
        scene
            .scalar(&format!(
                "SELECT coalesce(max(l.lag_days), -1)::bigint FROM issue_link l \
                 JOIN issue s ON s.id = l.source_id JOIN issue t ON t.id = l.target_id \
                 WHERE l.link_type = '{kind}' AND s.key_number = {source} AND t.key_number = {target}"
            ))
            .await
    };
    assert_eq!(stored("depends_on", 103, 102).await, 2);
    assert_eq!(stored("blocks", 110, 102).await, 0);
    assert_eq!(stored("depends_on", 120, 101).await, 0);
    assert_eq!(stored("duplicates", 110, 103).await, 0);
    assert_eq!(scene.scalar("SELECT count(*) FROM issue_link").await, 5);
    assert_eq!(
        scene
            .scalar("SELECT count(*) FROM issue_link WHERE link_type = 'relates_to'")
            .await,
        1,
        "what includes another is only linked to it"
    );
}

#[tokio::test]
async fn comments_time_and_files_follow_their_work_packages() {
    let scene = Scene::new().await;
    let path = scene.read().await;
    let checked = scene.checked(&path).await;
    let counts = |import: &Value| {
        ["comments", "timeEntries", "files", "filesLeft"].map(|n| import["report"][n].as_i64().unwrap())
    };
    assert_eq!(counts(&checked), [3, 2, 4, 0], "{checked}");
    let foreseen = findings(&checked);
    assert!(
        foreseen.contains(&("restriction_lost".to_owned(), String::new(), 1)),
        "{foreseen:?}"
    );
    scene.ok(Method::POST, &format!("{path}/start"), None).await;
    scene.work().await;
    let done = scene.ok(Method::GET, &path, None).await;
    assert_eq!(done["import"]["state"], "completed", "{done}");
    assert_eq!(counts(&done), [3, 2, 2, 0], "two files cannot be had");
    for name in ["odd.txt", "lost.txt"] {
        assert!(findings(&done).contains(&("file_unavailable".to_owned(), name.to_owned(), 1)));
    }

    let member = json!(scene.api.session(scene.tenant()).member.account_id);
    let comments = scene
        .ok(Method::GET, "/api/v1/issues/SHOP-102/comments", None)
        .await;
    let comments = comments.as_array().unwrap();
    assert_eq!(comments.len(), 3, "{comments:?}");
    assert!(comments.iter().all(|c| c["visibility"] == "internal"));
    assert_eq!(comments[0]["contentHtml"], "<p>We <em>look</em> at it</p>");
    assert_eq!(comments[0]["author"]["id"], member);
    assert_eq!(comments[1]["externalAuthor"], "Eve Gone");

    let time = scene
        .ok(Method::GET, "/api/v1/issues/SHOP-102/time-entries", None)
        .await;
    let mut minutes: Vec<i64> = time["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            assert_eq!(e["workDate"], "2025-03-10");
            e["minutes"].as_i64().unwrap()
        })
        .collect();
    minutes.sort_unstable();
    assert_eq!(minutes, [45, 90]);

    let files = scene
        .ok(Method::GET, "/api/v1/issues/SHOP-102/attachments", None)
        .await;
    let mut names: Vec<&str> = files
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["far.txt", "notes.txt"]);
}

#[tokio::test]
async fn older_versions_and_hidden_time_do_not_stop_an_import() {
    let scene = Scene::new().await;
    scene.state.lock().unwrap().old_time_filter = true;
    let path = scene.read().await;
    assert_eq!(scene.checked(&path).await["report"]["timeEntries"], 2);

    scene.state.lock().unwrap().no_time = true;
    let path = scene.read().await;
    let read = scene.ok(Method::GET, &path, None).await;
    assert_eq!(read["import"]["state"], "mapping", "{read}");
}

#[tokio::test]
async fn a_project_that_loses_work_packages_while_read_is_read_again() {
    let scene = Scene::new().await;
    scene.state.lock().unwrap().shrinks = true;
    let path = scene.read().await;
    let read = scene.ok(Method::GET, &path, None).await;
    assert_eq!(read["import"]["state"], "mapping", "{read}");
    // Five are left: none missed when those of page 2 moved to page 1.
    assert_eq!(scene.state.lock().unwrap().asked, [1, 2, 1, 2, 3]);
    assert_eq!(
        scene
            .scalar("SELECT count(*) FROM data_import_item WHERE external_id <> '101'")
            .await,
        5
    );
}

#[tokio::test]
async fn an_import_run_again_brings_the_changes_and_the_time() {
    let scene = Scene::new().await;
    let path = scene.read().await;
    scene.checked(&path).await;
    scene.ok(Method::POST, &format!("{path}/start"), None).await;
    scene.work().await;
    {
        // One changed; another one only has new time, which does not date it.
        let now = time::OffsetDateTime::now_utc() + time::Duration::hours(1);
        let now = json!(format!("{}T{:02}:00:00.000Z", now.date(), now.hour()));
        let mut source = scene.state.lock().unwrap();
        source.work_packages[3]["subject"] = json!("Card refused twice");
        source.work_packages[3]["updatedAt"] = now.clone();
        for (id, of) in [(604, 103), (605, 999)] {
            source.time_entries.push(json!({
                "_type": "TimeEntry", "id": id, "of": of.to_string(), "hours": "PT1H", "spentOn": "2025-06-10",
                "comment": {"format": "plain", "raw": ""}, "createdAt": now, "updatedAt": now,
                "_links": {"user": to("users", 5, "Bob Elsewhere"), "entity": to("work_packages", of, "?")}}));
        }
    }
    let new = scene.ok(Method::POST, &format!("{path}/again"), None).await;
    let new = format!("{IMPORTS}/{}", new["import"]["id"].as_str().unwrap());
    scene.work().await;
    let read = scene.ok(Method::GET, &new, None).await;
    assert_eq!(read["import"]["totalCount"], 2, "{read}");
    // What was chosen the last time holds: no need to map it again.
    scene.ok(Method::POST, &format!("{new}/check"), None).await;
    scene.work().await;
    scene.ok(Method::POST, &format!("{new}/start"), None).await;
    scene.work().await;
    let done = scene.ok(Method::GET, &new, None).await;
    assert_eq!(done["import"]["state"], "completed", "{done}");
    let count = |name: &str| done["report"][name].as_i64().unwrap();
    assert_eq!(
        (
            count("updated"),
            count("unchanged"),
            count("timeEntries"),
            count("comments")
        ),
        (1, 1, 1, 0),
        "{done}"
    );
    let bug = scene.ok(Method::GET, "/api/v1/issues/SHOP-110", None).await;
    assert_eq!(bug["summary"], "Card refused twice");
    let time = scene
        .ok(Method::GET, "/api/v1/issues/SHOP-103/time-entries", None)
        .await;
    assert_eq!(time["items"][0]["minutes"], 60, "{time}");
}
