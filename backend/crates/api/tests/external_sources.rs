//! Integration tests of the sources that feed list fields (P02-US05) on real
//! PostgreSQL and Valkey, the worker reading a local HTTP server: values
//! added, renamed, removed and back; a source that fails and keeps its last
//! values; addresses the server may not reach; CSV files; who may do what,
//! and what becomes of the secret; long lists searched on the server.

#![allow(clippy::unwrap_used, clippy::too_many_lines)]

mod common;

use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use common::{TestApi, TestSession, json, multi, start, start_with};
use infra::accounts::TenantRole;
use infra::http_client::{HttpClient, Outbound};
use infra::sqlx;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};
use worker::Batch;
use worker::external_sources::SourceReader;

const SOURCES: &str = "/api/v1/external-sources";

// --- The other system ---------------------------------------------------------

#[derive(Debug)]
struct Served {
    status: u16,
    body: String,
    /// The `Authorization` header of each request.
    asked: Vec<Option<String>>,
}

#[derive(Debug, Clone)]
struct Erp {
    site: String,
    state: Arc<Mutex<Served>>,
}

async fn answer(State(state): State<Arc<Mutex<Served>>>, headers: HeaderMap) -> Response {
    let mut served = state.lock().unwrap();
    served.asked.push(
        headers
            .get("authorization")
            .map(|v| v.to_str().unwrap().to_owned()),
    );
    (
        StatusCode::from_u16(served.status).unwrap(),
        [("content-type", "application/json")],
        served.body.clone(),
    )
        .into_response()
}

impl Erp {
    async fn start() -> Self {
        let state = Arc::new(Mutex::new(Served {
            status: 200,
            body: String::new(),
            asked: Vec::new(),
        }));
        let app = axum::Router::new()
            .fallback(axum::routing::get(answer))
            .with_state(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self { site, state }
    }

    /// Lists `customers`: their code and name.
    fn gives(&self, customers: &[(&str, &str)]) {
        let items: Vec<Value> = customers
            .iter()
            .map(|(code, name)| json!({"code": code, "name": name}))
            .collect();
        self.answers(200, &json!({"data": {"items": items}}).to_string());
    }

    fn answers(&self, status: u16, body: &str) {
        let mut state = self.state.lock().unwrap();
        state.status = status;
        body.clone_into(&mut state.body);
    }

    fn asked(&self) -> Vec<Option<String>> {
        std::mem::take(&mut self.state.lock().unwrap().asked)
    }
}

// --- The organization ---------------------------------------------------------

async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
    json(request.send().await.unwrap()).await
}

fn by<'a>(items: &'a Value, field: &str, value: &str) -> &'a Value {
    items
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item[field] == value)
        .unwrap_or_else(|| panic!("no {field} {value} in {items}"))
}

fn labels(values: &Value) -> Vec<&str> {
    values
        .as_array()
        .unwrap_or_else(|| panic!("no list: {values}"))
        .iter()
        .map(|v| v["label"].as_str().unwrap())
        .collect()
}

fn errors(problem: &Value) -> Vec<(&str, &str)> {
    problem["errors"]
        .as_array()
        .unwrap_or_else(|| panic!("no errors in {problem}"))
        .iter()
        .map(|e| (e["field"].as_str().unwrap(), e["code"].as_str().unwrap()))
        .collect()
}

fn id(view: &Value) -> String {
    view["id"].as_str().unwrap().to_owned()
}

fn outbound(allowed: bool) -> Outbound {
    Outbound {
        allow_http: allowed,
        allow_private: allowed,
    }
}

struct World<'a> {
    db: &'a TestDb,
    api: &'a TestApi,
    tenant: &'a SeedTenant,
    reader: SourceReader,
    /// `/api/v1/project-configs/{id}`.
    config: String,
    project: String,
}

impl<'a> World<'a> {
    async fn new(db: &'a TestDb, api: &'a TestApi) -> Self {
        let mut world = World {
            db,
            api,
            tenant: &db.tenant_a,
            reader: reader(db, true),
            config: String::new(),
            project: String::new(),
        };
        let body = json!({"nameTranslations": {"en": "Fed"}});
        let config = id(&world.done(Method::POST, "/api/v1/project-configs", body).await);
        let body = json!({"type": "project", "name": "Platform", "key": "PLAT"});
        world.project = id(&world.done(Method::POST, "/api/v1/nodes", body).await);
        let path = format!("/api/v1/nodes/{}/configuration", world.project);
        world.done(Method::PUT, &path, json!({"configId": config})).await;
        world.config = format!("/api/v1/project-configs/{config}");
        world
    }

    async fn ask(&self, method: Method, path: &str, body: &Value) -> (u16, Value) {
        let mut request = self
            .api
            .request(method.clone(), self.tenant, path)
            .header("accept-language", "en")
            .header("if-match", "*");
        if method != Method::GET && method != Method::DELETE {
            request = request.json(body);
        }
        send(request).await
    }

    async fn done(&self, method: Method, path: &str, body: Value) -> Value {
        let (status, answer) = self.ask(method.clone(), path, &body).await;
        assert!((200..300).contains(&status), "{method} {path}: {status} {answer}");
        answer
    }

    async fn get(&self, path: &str) -> Value {
        self.done(Method::GET, path, Value::Null).await
    }

    async fn add(&self, body: Value) -> String {
        id(&self.done(Method::POST, SOURCES, body).await)
    }

    /// Reads every source due, as the worker does.
    async fn work(&self) {
        while self.reader.next().await == Batch::Processed {}
    }

    async fn sync(&self, source: &str) -> Value {
        let path = format!("{SOURCES}/{source}");
        let asked = self
            .done(Method::POST, &format!("{path}/sync"), Value::Null)
            .await;
        assert_eq!(asked["pending"], true);
        self.work().await;
        let read = self.get(&path).await;
        assert_eq!(read["pending"], false, "{read}");
        read
    }

    /// Publishes a list field for every type, fed by `source`: its id.
    async fn field(&self, key: &str, kind: &str, source: &str) -> String {
        let body = field_body(key, kind, &json!({"sourceId": source}));
        let field = id(&self
            .done(Method::POST, &format!("{}/fields", self.config), body)
            .await);
        self.done(Method::POST, &format!("{}/publish", self.config), json!({}))
            .await;
        field
    }

    async fn form(&self) -> Value {
        self.get("/api/v1/projects/PLAT/issue-form").await
    }

    /// What the form offers for the field `key`.
    async fn offered(&self, key: &str) -> Value {
        by(&self.form().await["fields"], "key", key)["values"].clone()
    }

    async fn create(&self, field: &str, value: &Value) -> (u16, Value) {
        let kind = by(&self.form().await["types"], "key", "task")["id"].clone();
        let body = json!({"typeId": kind, "summary": "Invoice", "fields": {field: value}});
        self.ask(Method::POST, "/api/v1/projects/PLAT/issues", &body)
            .await
    }

    async fn ticket(&self, field: &str, value: &Value) -> String {
        let (status, ticket) = self.create(field, value).await;
        assert_eq!(status, 201, "{ticket}");
        ticket["key"].as_str().unwrap().to_owned()
    }

    /// The view of the field `key` of `ticket`.
    async fn held(&self, ticket: &str, key: &str) -> Value {
        by(
            &self.get(&format!("/api/v1/issues/{ticket}")).await["fields"],
            "key",
            key,
        )
        .clone()
    }

    async fn search(&self, query: &str) -> Vec<String> {
        let page = self
            .done(Method::POST, "/api/v1/search", json!({"query": query}))
            .await;
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["key"].as_str().unwrap().to_owned())
            .collect()
    }

    /// The emails waiting to be sent to `to`.
    async fn emails(&self, to: &str) -> Vec<Value> {
        sqlx::query_scalar(
            "SELECT payload FROM job WHERE kind = 'email.send' AND payload ->> 'to' = $1 ORDER BY created_at, id",
        )
        .bind(to)
        .fetch_all(&self.db.owner_pool)
        .await
        .unwrap()
    }

    async fn member(&self, role: TenantRole) -> TestSession {
        let member = self.db.add_member(self.tenant, role).await;
        let settings = common::session_settings();
        let opened = infra::sessions::SessionStore::new(
            self.api.valkey.clone(),
            self.api.key_prefix.clone(),
            infra::sessions::SessionLifetime {
                idle: settings.idle,
                max_age: settings.max_age,
            },
        )
        .create(member.account_id, self.tenant.id)
        .await
        .unwrap();
        TestSession {
            member,
            token: opened.token,
            csrf_token: opened.session.csrf_token,
        }
    }

    async fn ask_as(&self, session: &TestSession, method: Method, path: &str, body: &Value) -> (u16, Value) {
        let request = self
            .api
            .anonymous(method.clone(), self.tenant, path)
            .header("cookie", format!("mlbpp_session={}", session.token))
            .header("x-csrf-token", &session.csrf_token)
            .header("if-match", "*");
        send(if method == Method::GET {
            request
        } else {
            request.json(body)
        })
        .await
    }
}

fn reader(db: &TestDb, allowed: bool) -> SourceReader {
    SourceReader::new(
        db.app_pool.clone(),
        common::data_cipher(),
        HttpClient::new(outbound(allowed)).unwrap(),
        Some("https://{tenant}.example.test".to_owned()),
    )
}

fn field_body(key: &str, kind: &str, options: &Value) -> Value {
    json!({"key": key, "labelTranslations": {"en": key}, "kind": kind, "options": options, "allTypes": true})
}

fn customers(site: &str) -> Value {
    json!({
        "name": "Customers", "kind": "json", "url": format!("{site}/customers?active=1"),
        "itemsPath": "data.items", "keyField": "code", "labelField": "name", "frequency": "daily",
    })
}

fn csv(name: &str) -> Value {
    json!({"name": name, "kind": "csv", "keyField": "code", "labelField": "name"})
}

// --- The values follow the source -----------------------------------------------

#[tokio::test]
async fn the_values_offered_follow_the_address() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let erp = Erp::start().await;
    erp.gives(&[("C1", "Acme"), ("C2", "Beta"), ("C3", "Gamma")]);

    let created = w.done(Method::POST, SOURCES, customers(&erp.site)).await;
    assert_eq!(
        (&created["pending"], &created["valueCount"]),
        (&json!(true), &json!(0))
    );
    let source = id(&created);
    w.work().await;
    let path = format!("{SOURCES}/{source}");
    let read = w.get(&path).await;
    assert_eq!(read["valueCount"], 3, "{read}");
    assert!(read["syncedAt"].is_string() && read.get("failure").is_none());
    assert_eq!(erp.asked(), [None], "no secret: no header");

    let customer = w.field("customer", "single_select", &source).await;
    let others = w.field("others", "multi_select", &source).await;
    let offered = w.offered("customer").await;
    assert_eq!(labels(&offered), ["Acme", "Beta", "Gamma"]);
    let value = |label: &str| by(&offered, "label", label)["id"].clone();
    let (acme, beta, gamma) = (value("Acme"), value("Beta"), value("Gamma"));
    let ticket = w.ticket(&customer, &beta).await;
    let several = w.ticket(&others, &json!([acme, beta])).await;

    // Renamed, removed, added, in another order.
    erp.gives(&[("C4", "Delta"), ("C1", "Acme Industries"), ("C3", "Gamma")]);
    let read = w.sync(&source).await;
    assert_eq!(
        (&read["valueCount"], &read["obsoleteCount"]),
        (&json!(3), &json!(1))
    );
    let now = w.offered("customer").await;
    assert_eq!(labels(&now), ["Delta", "Acme Industries", "Gamma"]);
    assert_eq!(
        by(&now, "label", "Acme Industries")["id"],
        acme,
        "the same key keeps its id"
    );

    // The value gone stays on the tickets that hold it, marked.
    let held = w.held(&ticket, "customer").await;
    assert_eq!(
        (&held["display"], &held["obsolete"]),
        (&json!("Beta"), &json!([{"id": beta, "label": "Beta"}]))
    );
    let held = w.held(&several, "others").await;
    assert_eq!(held["display"], "Acme Industries, Beta");
    assert_eq!(held["obsolete"], json!([{"id": beta, "label": "Beta"}]));
    let edit = w.get(&format!("/api/v1/issues/{ticket}/edit-form")).await;
    let field = by(&edit["fields"], "key", "customer");
    assert_eq!(by(&field["values"], "label", "Beta")["obsolete"], true);
    assert!(
        by(&field["values"], "label", "Gamma").get("obsolete").is_none(),
        "{field}"
    );

    // It may stay there, not go to another ticket.
    let issue = format!("/api/v1/issues/{ticket}");
    w.done(
        Method::PATCH,
        &issue,
        json!({"summary": "Paid", "fields": {customer.as_str(): beta}}),
    )
    .await;
    let (status, refused) = w.create(&customer, &beta).await;
    assert_eq!(status, 400);
    assert_eq!(
        errors(&refused),
        [(format!("fields.{customer}").as_str(), "inactive_value")]
    );

    // Found by its label, obsolete or not.
    assert_eq!(w.search("customer = \"Beta\"").await, [ticket.as_str()]);
    assert_eq!(w.search("others = \"Acme Industries\"").await, [several.as_str()]);

    // Back at the source: the same value, offered again.
    erp.gives(&[("C2", "Beta"), ("C3", "Gamma")]);
    w.sync(&source).await;
    let back = w.offered("customer").await;
    assert_eq!(labels(&back), ["Beta", "Gamma"]);
    assert_eq!(
        (&back[0]["id"], &back[1]["id"]),
        (&beta, &gamma),
        "ids are kept for good"
    );
    assert!(w.held(&ticket, "customer").await.get("obsolete").is_none());
}

#[tokio::test]
async fn a_source_that_fails_keeps_its_values_and_tells_the_admins_once() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let erp = Erp::start().await;
    erp.gives(&[("C1", "Acme"), ("C2", "Beta")]);
    let source = w.add(customers(&erp.site)).await;
    w.work().await;
    w.field("customer", "single_select", &source).await;
    let admin = api.session(w.tenant).member.email.clone();
    let other = api.session(&db.tenant_b).member.email.clone();

    for (status, body, failure) in [
        (503, "", "unavailable"),
        (401, "", "unauthorized"),
        (404, "", "not_found"),
        (200, "<html>", "unexpected_answer"),
        (200, "{\"data\": 1}", "not_a_list"),
        (200, "{\"data\": {\"items\": []}}", "empty"),
        (200, "{\"data\": {\"items\": [{\"name\": \"x\"}]}}", "no_key"),
    ] {
        erp.answers(status, body);
        let read = w.sync(&source).await;
        assert_eq!(read["failure"], failure, "{read}");
        assert!(read["failingSince"].is_string());
        assert_eq!(read["valueCount"], 2, "the last values stay");
        assert_eq!(labels(&w.offered("customer").await), ["Acme", "Beta"]);
    }
    let told = w.emails(&admin).await;
    assert_eq!(told.len(), 1, "one email for the streak: {told:?}");
    let email: infra::email::EmailJob = serde_json::from_value(told[0].clone()).unwrap();
    let text = infra::email::render(&email.message, "en").text;
    assert!(
        text.contains("“Customers”") && text.contains("does not answer"),
        "{text}"
    );
    assert!(
        text.contains(&format!("https://{}.example.test/admin/sources", w.tenant.slug)),
        "{text}"
    );
    assert!(w.emails(&other).await.is_empty(), "not the other organization");

    // It works again, then fails again: another streak, another email.
    erp.gives(&[("C1", "Acme")]);
    let read = w.sync(&source).await;
    assert!(
        read.get("failure").is_none() && read.get("failingSince").is_none(),
        "{read}"
    );
    erp.answers(500, "");
    w.sync(&source).await;
    assert_eq!(w.emails(&admin).await.len(), 2);

    // It is tried again within the hour, whatever its frequency.
    let soon: bool = sqlx::query_scalar(
        "SELECT next_sync_at BETWEEN now() + interval '50 minutes' AND now() + interval '61 minutes' FROM external_source",
    )
    .fetch_one(&db.owner_pool)
    .await
    .unwrap();
    assert!(soon);
}

#[tokio::test]
async fn a_source_is_read_at_its_pace_by_one_worker() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let erp = Erp::start().await;
    erp.gives(&[("C1", "Acme")]);
    w.add(customers(&erp.site)).await;
    w.work().await;
    assert_eq!(erp.asked().len(), 1);
    assert_eq!(w.reader.next().await, Batch::Idle, "not before tomorrow");

    db.exec_as_owner("UPDATE external_source SET next_sync_at = now() - interval '1 second'")
        .await;
    let second = reader(&db, true);
    tokio::join!(w.reader.next(), second.next());
    assert_eq!(erp.asked().len(), 1, "read once");

    // A worker that stopped leaves it to another once its lease is over.
    db.exec_as_owner(
        "UPDATE external_source SET next_sync_at = now(), locked_until = now() + interval '1 minute'",
    )
    .await;
    assert_eq!(w.reader.next().await, Batch::Idle);
    db.exec_as_owner("UPDATE external_source SET locked_until = now() - interval '1 second'")
        .await;
    assert_eq!(w.reader.next().await, Batch::Processed);
    assert_eq!(erp.asked().len(), 1);

    // Nothing is read for an organization being deleted.
    db.exec_as_owner("UPDATE external_source SET next_sync_at = now()")
        .await;
    db.exec_as_owner("UPDATE tenant SET status = 'deleting'").await;
    assert_eq!(w.reader.next().await, Batch::Idle);
}

#[tokio::test]
async fn addresses_inside_the_network_are_refused() {
    let db = TestDb::new().await;
    // As in production: public HTTPS addresses only.
    let api = start_with(&db, multi(), |state, settings| {
        api::app(
            state.with_import_sources(infra::config::ImportSources::default()),
            settings,
        )
    })
    .await;
    let w = World::new(&db, &api).await;
    let (status, refused) = w
        .ask(Method::POST, SOURCES, &customers("http://erp.example.org"))
        .await;
    assert_eq!((status, errors(&refused)), (400, vec![("url", "format")]));

    for site in [
        "https://127.0.0.1:1",
        "https://10.0.0.8",
        "https://169.254.169.254",
        "https://[::1]",
    ] {
        let mut tried = customers(site);
        for field in ["name", "frequency"] {
            tried.as_object_mut().unwrap().remove(field);
        }
        let (status, refused) = w.ask(Method::POST, &format!("{SOURCES}/test"), &tried).await;
        assert_eq!(status, 502, "{site}: {refused}");
        assert_eq!(refused["code"], "external_source.unreadable");
        assert_eq!(errors(&refused), [("url", "address_refused")], "{site}");
    }

    let source = w.add(customers("https://127.0.0.1:1")).await;
    let strict = reader(&db, false);
    assert_eq!(strict.next().await, Batch::Processed);
    let read = w.get(&format!("{SOURCES}/{source}")).await;
    assert_eq!(read["failure"], "address_refused", "{read}");
    assert_eq!(read["valueCount"], 0);
}

#[tokio::test]
async fn a_name_of_the_internal_network_is_never_asked() {
    let db = TestDb::new().await;
    let only_http = infra::config::ImportSources {
        allow_http: true,
        allow_private: false,
    };
    let api = start_with(&db, multi(), |state, settings| {
        api::app(state.with_import_sources(only_http), settings)
    })
    .await;
    let w = World::new(&db, &api).await;
    let erp = Erp::start().await;
    erp.gives(&[("C1", "Acme")]);
    let by_name = erp.site.replace("127.0.0.1", "localhost");
    let mut tried = customers(&by_name);
    for field in ["name", "frequency"] {
        tried.as_object_mut().unwrap().remove(field);
    }
    let (status, refused) = w.ask(Method::POST, &format!("{SOURCES}/test"), &tried).await;
    // As if it did not answer: nothing is said of the internal network.
    assert_eq!((status, errors(&refused)), (502, vec![("url", "unavailable")]));

    let source = w.add(customers(&by_name)).await;
    let strict = SourceReader::new(
        db.app_pool.clone(),
        common::data_cipher(),
        HttpClient::new(only_http.outbound()).unwrap(),
        None,
    );
    assert_eq!(strict.next().await, Batch::Processed);
    let read = w.get(&format!("{SOURCES}/{source}")).await;
    assert_eq!(read["failure"], "unavailable", "{read}");
    assert!(erp.asked().is_empty(), "no request left the server");
    // The same server answers when the internal network is allowed.
    w.sync(&source).await;
    assert_eq!(erp.asked().len(), 1);
}

// --- Files ----------------------------------------------------------------------

#[tokio::test]
async fn a_file_replaces_the_values() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let source = w.add(csv("Sites")).await;
    let file = format!("{SOURCES}/{source}/file");

    // Tried first, without keeping anything.
    let tried = json!({"kind": "csv", "keyField": "code", "labelField": "name",
                       "content": "code;name\nP;Paris\nL;Lyon\n;Nowhere\n"});
    let test = format!("{SOURCES}/test");
    let result = w.done(Method::POST, &test, tried).await;
    assert_eq!(
        result,
        json!({"count": 2, "skipped": 1, "values": [
            {"key": "P", "label": "Paris"}, {"key": "L", "label": "Lyon"}]})
    );
    assert_eq!(w.get(&format!("{SOURCES}/{source}")).await["valueCount"], 0);

    let sent = w
        .done(
            Method::PUT,
            &file,
            json!({"content": "code;name\nP;Paris\nL;Lyon\n;Nowhere\n"}),
        )
        .await;
    assert_eq!(
        (&sent["valueCount"], &sent["skippedCount"]),
        (&json!(2), &json!(1))
    );
    let site = w.field("site", "single_select", &source).await;
    let lyon = by(&w.offered("site").await, "label", "Lyon")["id"].clone();
    let ticket = w.ticket(&site, &lyon).await;

    // What is no list changes nothing.
    for (content, code) in [
        ("", "empty"),
        ("code;name\n", "empty"),
        ("id;name\n1;Paris", "no_key"),
        ("code;city\n1;Paris", "no_label"),
        ("code;name\n1;\"Paris", "not_a_list"),
    ] {
        let (status, refused) = w.ask(Method::PUT, &file, &json!({"content": content})).await;
        assert_eq!((status, errors(&refused)), (400, vec![("content", code)]));
    }
    assert_eq!(labels(&w.offered("site").await), ["Paris", "Lyon"]);

    w.done(
        Method::PUT,
        &file,
        json!({"content": "code,name\nP,Paris\nN,Nantes"}),
    )
    .await;
    assert_eq!(labels(&w.offered("site").await), ["Paris", "Nantes"]);
    assert_eq!(
        w.held(&ticket, "site").await["obsolete"],
        json!([{"id": lyon, "label": "Lyon"}])
    );

    // A file has no address to read, and an address takes no file.
    let (status, refused) = w
        .ask(Method::POST, &format!("{SOURCES}/{source}/sync"), &Value::Null)
        .await;
    assert_eq!(
        (status, errors(&refused)),
        (400, vec![("kind", "not_applicable")])
    );
    let address = w.add(customers("http://127.0.0.1:1")).await;
    let (status, refused) = w
        .ask(
            Method::PUT,
            &format!("{SOURCES}/{address}/file"),
            &json!({"content": "code\n1"}),
        )
        .await;
    assert_eq!(
        (status, errors(&refused)),
        (400, vec![("content", "not_applicable")])
    );
}

// --- Settings --------------------------------------------------------------------

#[tokio::test]
async fn the_secret_goes_to_its_site_only_and_never_comes_back() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let (erp, elsewhere) = (Erp::start().await, Erp::start().await);
    for server in [&erp, &elsewhere] {
        server.gives(&[("C1", "Acme")]);
    }
    let mut body = customers(&erp.site);
    body["authorization"] = json!("Bearer s3cret");
    let created = w.done(Method::POST, SOURCES, body).await;
    assert_eq!(created["hasAuthorization"], true);
    assert!(!created.to_string().contains("s3cret"), "{created}");
    let source = id(&created);
    w.work().await;
    assert_eq!(erp.asked(), [Some("Bearer s3cret".to_owned())]);
    let stored: Vec<u8> = sqlx::query_scalar("SELECT secret_ciphertext FROM external_source")
        .fetch_one(&db.owner_pool)
        .await
        .unwrap();
    assert!(!stored.windows(6).any(|w| w == b"s3cret"), "encrypted");

    // A test of the saved source uses it on its site, not on another.
    let test = format!("{SOURCES}/test");
    let tried = |site: &str| {
        let mut body = customers(site);
        for field in ["name", "frequency"] {
            body.as_object_mut().unwrap().remove(field);
        }
        body["sourceId"] = json!(source);
        body
    };
    let result = w.done(Method::POST, &test, tried(&erp.site)).await;
    assert_eq!(result["values"], json!([{"key": "C1", "label": "Acme"}]));
    w.done(Method::POST, &test, tried(&elsewhere.site)).await;
    assert_eq!(erp.asked(), [Some("Bearer s3cret".to_owned())]);
    assert_eq!(elsewhere.asked(), [None]);

    // Nor does a change of address.
    let path = format!("{SOURCES}/{source}");
    let (status, refused) = w.ask(Method::PUT, &path, &customers(&elsewhere.site)).await;
    assert_eq!(
        (status, errors(&refused)),
        (400, vec![("authorization", "required")])
    );
    let mut renamed = customers(&erp.site);
    renamed["name"] = json!("Clients");
    let kept = w.done(Method::PUT, &path, renamed).await;
    assert_eq!(
        (&kept["name"], &kept["hasAuthorization"]),
        (&json!("Clients"), &json!(true))
    );
    w.work().await;
    assert_eq!(erp.asked(), [Some("Bearer s3cret".to_owned())]);

    // Given empty, it is forgotten.
    let mut moved = customers(&elsewhere.site);
    moved["authorization"] = json!("");
    assert_eq!(w.done(Method::PUT, &path, moved).await["hasAuthorization"], false);
    w.work().await;
    assert_eq!(elsewhere.asked(), [None]);
}

#[tokio::test]
async fn sources_are_for_tenant_admins_and_picked_by_configuration_admins() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let source = w.add(csv("Sites")).await;
    let address = w.add(customers("http://127.0.0.1:1")).await;
    let path = format!("{SOURCES}/{source}");
    w.done(
        Method::PUT,
        &format!("{path}/file"),
        json!({"content": "code,name\nP,Paris"}),
    )
    .await;

    let config_admin = w.member(TenantRole::ConfigurationAdmin).await;
    let (status, list) = w.ask_as(&config_admin, Method::GET, SOURCES, &Value::Null).await;
    assert_eq!(status, 200);
    let names: Vec<&str> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Customers", "Sites"]);
    assert!(
        by(&list["items"], "name", "Customers").get("url").is_none(),
        "addresses are for tenant admins"
    );
    assert!(by(&w.get(SOURCES).await["items"], "name", "Customers")["url"].is_string());
    let (status, values) = w
        .ask_as(
            &config_admin,
            Method::GET,
            &format!("{path}/values?search=par"),
            &Value::Null,
        )
        .await;
    assert_eq!((status, labels(&values)), (200, vec!["Paris"]));

    let member = w.member(TenantRole::Member).await;
    let writes = [
        (Method::POST, SOURCES.to_owned(), csv("New")),
        (Method::PUT, path.clone(), csv("Sites")),
        (Method::DELETE, path.clone(), Value::Null),
        (
            Method::PUT,
            format!("{path}/file"),
            json!({"content": "code,name\nP,Paris"}),
        ),
        (Method::POST, format!("{SOURCES}/{address}/sync"), Value::Null),
        (
            Method::POST,
            format!("{SOURCES}/test"),
            json!({"kind": "csv", "keyField": "code", "labelField": "name", "content": "code,name\nP,Paris"}),
        ),
    ];
    for (method, target, body) in &writes {
        for session in [&config_admin, &member] {
            let (status, refused) = w.ask_as(session, method.clone(), target, body).await;
            assert_eq!(status, 403, "{method} {target}: {refused}");
        }
    }
    for target in [SOURCES.to_owned(), path.clone(), format!("{path}/values")] {
        let (status, _) = w.ask_as(&member, Method::GET, &target, &Value::Null).await;
        assert_eq!(status, 403, "{target}");
        if target != SOURCES {
            let (status, _) = send(api.request(Method::GET, &db.tenant_b, &target)).await;
            assert_eq!(status, 404, "another organization: {target}");
        }
    }
    let (_, other) = send(api.request(Method::GET, &db.tenant_b, SOURCES)).await;
    assert_eq!(other["items"], json!([]));
}

#[tokio::test]
async fn a_source_keeps_its_kind_its_name_and_its_fields() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let source = w.add(csv("Sites")).await;
    let path = format!("{SOURCES}/{source}");
    let (status, taken) = w.ask(Method::POST, SOURCES, &csv("SITES")).await;
    assert_eq!(
        (status, &taken["code"]),
        (409, &json!("external_source.name_taken"))
    );
    let (status, refused) = w.ask(Method::PUT, &path, &customers("http://127.0.0.1:1")).await;
    assert_eq!((status, errors(&refused)), (400, vec![("kind", "immutable")]));
    let stale = api
        .request(Method::PUT, w.tenant, &path)
        .header("if-match", "\"7\"")
        .json(&csv("Sites"));
    assert_eq!(send(stale).await.0, 412);
    let missing = api.request(Method::DELETE, w.tenant, &path);
    assert_eq!(send(missing).await.0, 428);

    // A field names a source of the organization, instead of values.
    let fields = format!("{}/fields", w.config);
    let unknown = infra::id::new_id().to_string();
    for (kind, options, error) in [
        (
            "single_select",
            json!({"sourceId": unknown}),
            ("options.sourceId", "not_found"),
        ),
        (
            "cascading_select",
            json!({"sourceId": source}),
            ("options.sourceId", "not_applicable"),
        ),
        (
            "single_select",
            json!({"sourceId": source, "values": [{"labelTranslations": {"en": "x"}}]}),
            ("options.values", "not_applicable"),
        ),
    ] {
        let (status, refused) = w
            .ask(Method::POST, &fields, &field_body("site", kind, &options))
            .await;
        assert_eq!(status, 400, "{refused}");
        assert!(errors(&refused).contains(&error), "{refused}");
    }
    let field = w.field("site", "single_select", &source).await;
    let one = format!("{fields}/{field}");
    let saved = w.get(&one).await;
    assert_eq!(
        saved["options"],
        json!({"sourceId": source}),
        "its values stay with the source"
    );
    let settings =
        |options: Value| json!({"labelTranslations": {"en": "Site"}, "options": options, "allTypes": true});
    w.done(Method::PUT, &one, settings(json!({"sourceId": source})))
        .await;
    let (status, refused) = w
        .ask(
            Method::PUT,
            &one,
            &settings(json!({"values": [{"labelTranslations": {"en": "x"}}]})),
        )
        .await;
    assert_eq!(
        (status, errors(&refused)),
        (400, vec![("options.sourceId", "immutable")])
    );

    // Removed once no field takes its values, draft included.
    let (status, used) = w.ask(Method::DELETE, &path, &Value::Null).await;
    assert_eq!((status, &used["code"]), (409, &json!("external_source.in_use")));
    assert_eq!(errors(&used), [("site", "in_use")]);
    w.done(Method::DELETE, &one, Value::Null).await;
    assert_eq!(
        w.ask(Method::DELETE, &path, &Value::Null).await.0,
        409,
        "still published"
    );
    w.done(Method::POST, &format!("{}/publish", w.config), json!({}))
        .await;
    w.done(Method::DELETE, &path, Value::Null).await;
    assert_eq!(w.ask(Method::GET, &path, &Value::Null).await.0, 404);
}

// --- Long lists -------------------------------------------------------------------

#[tokio::test]
async fn a_long_list_is_searched_on_the_server() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let source = w.add(csv("Sites")).await;
    let content: String = std::iter::once("code,name\n".to_owned())
        .chain((1..=120).map(|i| format!("S{i:03},Site {i:03}\n")))
        .collect();
    w.done(
        Method::PUT,
        &format!("{SOURCES}/{source}/file"),
        json!({"content": content}),
    )
    .await;
    let field = w.field("site", "single_select", &source).await;

    // The form holds the first ones and says there are more.
    let form = w.form().await;
    let shown = by(&form["fields"], "key", "site");
    assert_eq!(shown["searchable"], true);
    assert_eq!(labels(&shown["values"]).len(), 50);
    let options = w.get("/api/v1/projects/PLAT/options").await;
    let shown = by(&options["fields"], "key", "site");
    assert_eq!(
        (&shown["searchable"], labels(&shown["values"]).len()),
        (&json!(true), 50)
    );

    // The others are found by label or key; by label first.
    let values = format!("/api/v1/projects/PLAT/fields/{field}/values");
    assert_eq!(
        labels(&w.get(&format!("{values}?search=site%2011")).await),
        [
            "Site 110", "Site 111", "Site 112", "Site 113", "Site 114", "Site 115", "Site 116", "Site 117",
            "Site 118", "Site 119"
        ]
    );
    let found = w.get(&format!("{values}?search=s120")).await;
    assert_eq!(labels(&found), ["Site 120"]);
    assert_eq!(labels(&w.get(&values).await).len(), 50);
    assert_eq!(w.get(&format!("{values}?search=%25")).await, json!([]));

    // One found is taken, and comes with the form of its ticket.
    let last = found[0]["id"].clone();
    let ticket = w.ticket(&field, &last).await;
    assert_eq!(w.held(&ticket, "site").await["display"], "Site 120");
    let edit = w.get(&format!("/api/v1/issues/{ticket}/edit-form")).await;
    let shown = by(&edit["fields"], "key", "site");
    assert_eq!(labels(&shown["values"]).len(), 51);
    assert_eq!(by(&shown["values"], "label", "Site 120")["id"], last);

    // By id, for the conditions of a configuration.
    let named = w
        .get(&format!(
            "{SOURCES}/{source}/values?ids={}",
            last.as_str().unwrap()
        ))
        .await;
    assert_eq!(
        named,
        json!([{"id": last, "label": "Site 120", "obsolete": false}])
    );
    let (status, _) = w
        .ask(
            Method::GET,
            &format!("{SOURCES}/{source}/values?ids=x"),
            &Value::Null,
        )
        .await;
    assert_eq!(status, 400);

    // Suggested in queries.
    let suggested = w
        .done(
            Method::POST,
            "/api/v1/search/suggestions",
            json!({"query": "site = \"Site 12"}),
        )
        .await;
    assert!(suggested.to_string().contains("Site 120"), "{suggested}");

    // Another organization, or a field without source.
    let (status, _) = send(api.request(Method::GET, &db.tenant_b, &values)).await;
    assert_eq!(status, 404);
    let points = by(&options["fields"], "key", "story_points")["fieldId"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, _) = w
        .ask(
            Method::GET,
            &format!("/api/v1/projects/PLAT/fields/{points}/values"),
            &Value::Null,
        )
        .await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn a_requester_searches_the_fields_of_the_forms_only() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let source = w.add(csv("Sites")).await;
    w.done(
        Method::PUT,
        &format!("{SOURCES}/{source}/file"),
        json!({"content": "code,name\nP,Paris\nL,Lyon"}),
    )
    .await;
    let asked = w.field("site", "single_select", &source).await;
    let hidden = w.field("internal", "single_select", &source).await;
    let portal = json!({"name": "Help", "slug": "help", "projectId": w.project,
                        "visibility": "public", "anonymousEnabled": true});
    let portal = id(&w.done(Method::POST, "/api/v1/portals", portal).await);
    let values = |field: &str| format!("/api/v1/portal/help/fields/{field}/values?search=ly");
    let visitor = |path: String| send(api.anonymous(Method::GET, w.tenant, &path));
    assert_eq!(visitor(values(&asked)).await.0, 404, "not published");

    let kind = by(&w.form().await["types"], "key", "task")["id"].clone();
    let form = json!({"nameTranslations": {"en": "Ask"}, "icon": "help", "issueTypeId": kind,
                      "fields": [{"builtin": "summary", "required": true}, {"fieldId": asked}]});
    w.done(
        Method::POST,
        &format!("/api/v1/portals/{portal}/request-types"),
        form,
    )
    .await;
    w.done(
        Method::PUT,
        &format!("/api/v1/portals/{portal}/publication"),
        json!({"published": true}),
    )
    .await;
    let (status, found) = visitor(values(&asked)).await;
    assert_eq!((status, labels(&found)), (200, vec!["Lyon"]), "{found}");
    assert_eq!(visitor(values(&hidden)).await.0, 404, "on no form");
}
