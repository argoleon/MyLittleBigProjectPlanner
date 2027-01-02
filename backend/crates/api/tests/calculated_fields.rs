//! Integration tests of the calculated fields (P02-US04) on real PostgreSQL
//! and Valkey, the worker running the jobs: formulas checked when they are
//! saved and tried on a ticket; values that follow every write of the
//! ticket, never entered; searched, sorted and exported like any field;
//! calculated again in the background when the formula changes or the
//! project gets another configuration, without an edit of the tickets.

#![allow(clippy::unwrap_used)]

mod common;

use common::{TestApi, json, multi};
use infra::accounts::TenantRole;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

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

fn codes(problem: &Value) -> Vec<(String, String)> {
    problem["errors"]
        .as_array()
        .unwrap_or_else(|| panic!("no errors in {problem}"))
        .iter()
        .map(|e| {
            (
                e["field"].as_str().unwrap().to_owned(),
                e["code"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn pair(field: &str, code: &str) -> (String, String) {
    (field.to_owned(), code.to_owned())
}

/// A tenant and its project PLAT on a configuration of its own.
struct World<'a> {
    db: &'a TestDb,
    api: &'a TestApi,
    tenant: &'a SeedTenant,
    config_id: String,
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
            config_id: String::new(),
            config: String::new(),
            project: String::new(),
        };
        world.config_id = world.configuration("Calculated").await;
        world.config = format!("/api/v1/project-configs/{}", world.config_id);
        world.project = world.project("Platform", "PLAT", &world.config_id).await;
        world
    }

    async fn configuration(&self, name: &str) -> String {
        let body = json!({"nameTranslations": {"en": name}});
        id(&self.done(Method::POST, "/api/v1/project-configs", body).await)
    }

    async fn project(&self, name: &str, key: &str, config: &str) -> String {
        let body = json!({"type": "project", "name": name, "key": key});
        let project = id(&self.done(Method::POST, "/api/v1/nodes", body).await);
        self.assign(&project, config).await;
        project
    }

    async fn assign(&self, project: &str, config: &str) {
        let path = format!("/api/v1/nodes/{project}/configuration");
        self.done(Method::PUT, &path, json!({"configId": config})).await;
    }

    fn admin(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        self.api
            .request(method, self.tenant, path)
            .header("accept-language", "en")
            .header("if-match", "*")
    }

    async fn ask(&self, method: Method, path: &str, body: &Value) -> (u16, Value) {
        let mut request = self.admin(method.clone(), path);
        if method != Method::GET && method != Method::DELETE {
            request = request.json(body);
        }
        send(request).await
    }

    /// What the admin is answered, successfully.
    async fn done(&self, method: Method, path: &str, body: Value) -> Value {
        let (status, answer) = self.ask(method.clone(), path, &body).await;
        assert!((200..300).contains(&status), "{method} {path}: {status} {answer}");
        answer
    }

    async fn get(&self, path: &str) -> Value {
        self.done(Method::GET, path, Value::Null).await
    }

    /// Adds a field for every type to the draft: its id.
    async fn field(&self, name: &str, kind: &str, options: Value) -> String {
        let path = format!("{}/fields", self.config);
        id(&self
            .done(Method::POST, &path, field_body(name, kind, &options))
            .await)
    }

    /// Why a field is refused.
    async fn field_refused(&self, name: &str, kind: &str, options: Value) -> Vec<(String, String)> {
        let path = format!("{}/fields", self.config);
        let (status, refused) = self
            .ask(Method::POST, &path, &field_body(name, kind, &options))
            .await;
        assert_eq!(status, 400, "{refused}");
        codes(&refused)
    }

    fn settings(name: &str, options: &Value) -> Value {
        json!({"labelTranslations": {"en": name}, "options": options, "allTypes": true})
    }

    async fn publish(&self) {
        self.done(Method::POST, &format!("{}/publish", self.config), json!({}))
            .await;
    }

    async fn type_id(&self, project: &str, kind: &str) -> Value {
        let form = self.get(&format!("/api/v1/projects/{project}/issue-form")).await;
        by(&form["types"], "key", kind)["id"].clone()
    }

    /// A ticket of `kind` in PLAT with the values of `more`: its key.
    async fn ticket(&self, kind: &str, more: Value) -> String {
        let mut body = json!({"typeId": self.type_id("PLAT", kind).await, "summary": "Login fails"});
        for (name, value) in more.as_object().unwrap() {
            body[name] = value.clone();
        }
        self.done(Method::POST, "/api/v1/projects/PLAT/issues", body)
            .await["key"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn change(&self, ticket: &str, body: Value) {
        self.done(Method::PATCH, &format!("/api/v1/issues/{ticket}"), body)
            .await;
    }

    async fn issue(&self, ticket: &str) -> Value {
        self.get(&format!("/api/v1/issues/{ticket}")).await
    }

    /// The value of the field `name` of `ticket`; null when empty.
    async fn value(&self, ticket: &str, name: &str) -> Value {
        let issue = self.issue(ticket).await;
        issue["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["key"] == name)
            .map(|f| f["value"].clone())
            .unwrap_or_default()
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

    /// Runs the queued jobs as the worker does.
    async fn work(&self) {
        let jobs = worker::jobs::Jobs {
            mailer: infra::email::Mailer::new(
                &infra::config::Secret::new(testkit::smtp_url()),
                "Planner <noreply@example.org>",
            )
            .unwrap(),
            exports: infra::exports::ExportStore::new(self.api.valkey.clone(), self.api.key_prefix.clone()),
            storage: None,
            clamav: None,
            public_url: None,
            events: None,
            automation_runs_per_hour: domain::automation::DEFAULT_RUNS_PER_HOUR,
        };
        let runner = worker::jobs::JobRunner::new(self.db.app_pool.clone());
        while runner.next_batch(&jobs).await == worker::Batch::Processed {}
    }
}

fn id(view: &Value) -> String {
    view["id"].as_str().unwrap().to_owned()
}

fn field_body(name: &str, kind: &str, options: &Value) -> Value {
    json!({
        "key": name, "labelTranslations": {"en": name}, "kind": kind, "options": options, "allTypes": true,
    })
}

#[tokio::test]
async fn a_formula_is_checked_when_it_is_saved() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let formula = |text: &str| json!({"formula": text});
    let refused = |code: &str| vec![pair("options.formula", code)];

    assert_eq!(
        w.field_refused("gap", "number", formula("nothing + 1")).await,
        refused("unknown_field")
    );
    assert_eq!(
        w.field_refused("gap", "number", formula("gap + 1")).await,
        refused("formula_cycle")
    );
    assert_eq!(
        w.field_refused("gap", "number", formula("due")).await,
        refused("formula_result")
    );
    assert_eq!(
        w.field_refused("gap", "number", formula(" ")).await,
        refused("required")
    );
    assert_eq!(
        w.field_refused("gap", "user", formula("1")).await,
        refused("not_applicable")
    );
    let mut required = field_body("gap", "number", &formula("due - start"));
    required["rules"] =
        json!([{"issueTypeId": w.type_id("PLAT", "story").await, "statusId": null, "mode": "required"}]);
    let fields = format!("{}/fields", w.config);
    let (status, answer) = w.ask(Method::POST, &fields, &required).await;
    assert_eq!(status, 400, "{answer}");
    assert_eq!(codes(&answer), [pair("rules[0].mode", "calculated")]);

    // One reads the other: the other can neither read it back nor go.
    let gap = w.field("gap", "number", formula(" due - start ")).await;
    let read = w.get(&format!("{fields}/{gap}")).await;
    assert_eq!(read["options"]["formula"], "due - start");
    let late = w.field("is_long", "checkbox", formula("gap > 10")).await;
    let change = |field: &str, options: Value| {
        let path = format!("{fields}/{field}");
        let body = World::settings("Changed", &options);
        let w = &w;
        async move { w.ask(Method::PUT, &path, &body).await }
    };
    let (status, answer) = change(&gap, formula("if(is_long, 1, 2)")).await;
    assert_eq!((status, codes(&answer)), (400, refused("formula_cycle")));
    let (status, answer) = w
        .ask(Method::DELETE, &format!("{fields}/{gap}"), &Value::Null)
        .await;
    assert_eq!(
        (status, &answer["code"]),
        (409, &json!("config_field.used_in_formula"))
    );
    assert_eq!(codes(&answer), [pair("is_long", "used_in_formula")]);

    // Calculated or not, for good; the formula itself changes.
    let (status, answer) = change(&gap, json!({})).await;
    assert_eq!((status, codes(&answer)), (400, refused("required")));
    let plain = w.field("effort", "number", json!({})).await;
    let (status, answer) = change(&plain, formula("1")).await;
    assert_eq!((status, codes(&answer)), (400, refused("not_applicable")));
    let (status, answer) = change(&gap, formula("due - start + 1")).await;
    assert_eq!(status, 200, "{answer}");

    for field in [&late, &gap] {
        let (status, _) = w
            .ask(Method::DELETE, &format!("{fields}/{field}"), &Value::Null)
            .await;
        assert_eq!(status, 204, "once nothing reads it");
    }
}

#[tokio::test]
async fn a_formula_is_tried_on_a_ticket_before_it_is_saved() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let ticket = w
        .ticket(
            "story",
            json!({"startDate": "2027-01-04", "dueDate": "2027-01-15"}),
        )
        .await;
    let gap = w.field("gap", "number", json!({"formula": "due - start"})).await;
    let path = format!("{}/formula-preview", w.config);
    let preview = |body: Value| {
        let (w, path) = (&w, &path);
        async move { w.done(Method::POST, path, body).await }
    };

    // The draft counts, its other calculated fields included.
    let tried = preview(json!({
        "key": "double", "kind": "number", "options": {"formula": "gap * 2"}, "issue": ticket,
    }))
    .await;
    assert_eq!(tried, json!({"issueKey": ticket, "value": 22}));
    let tried = preview(json!({
        "fieldId": gap, "kind": "date", "options": {"formula": "due + 1"}, "issue": ticket,
    }))
    .await;
    assert_eq!(tried["value"], "2027-01-16");
    // Without a ticket, or wrong: what and where.
    let checked = preview(json!({"kind": "number", "options": {"formula": "due - start"}})).await;
    assert_eq!(checked, json!({"value": null}));
    let wrong = preview(json!({
        "key": "self", "kind": "number", "options": {"formula": "1 + nope"}, "issue": ticket,
    }))
    .await;
    assert_eq!(
        wrong["problem"],
        json!({"code": "unknown_field", "position": 4, "length": 4})
    );
    assert_eq!(wrong["value"], Value::Null);
    let itself = preview(json!({"fieldId": gap, "kind": "number", "options": {"formula": "gap"}})).await;
    assert_eq!(itself["problem"]["code"], "formula_cycle");
    let none = preview(json!({"kind": "number", "options": {}})).await;
    assert_eq!(none["problem"]["code"], "required");

    // Nothing was saved.
    assert_eq!(w.value(&ticket, "gap").await, Value::Null);

    // A ticket they see, of a project of the configuration.
    w.project("Customers", "CRM", &w.configuration("Other").await)
        .await;
    let body = json!({"typeId": w.type_id("CRM", "story").await, "summary": "Elsewhere"});
    w.done(Method::POST, "/api/v1/projects/CRM/issues", body).await;
    for (issue, code) in [("PLAT-99", "not_found"), ("CRM-1", "other_configuration")] {
        let body = json!({"kind": "number", "options": {"formula": "1"}, "issue": issue});
        let (status, refused) = w.ask(Method::POST, &path, &body).await;
        assert_eq!((status, codes(&refused)), (400, vec![pair("issue", code)]));
    }
    let (status, refused) = w
        .ask(
            Method::POST,
            &path,
            &json!({"kind": "user", "options": {"formula": "1"}}),
        )
        .await;
    assert_eq!(
        (status, codes(&refused)),
        (400, vec![pair("kind", "not_applicable")])
    );

    // Configuration admins only, in their tenant.
    let member = db.add_member(w.tenant, TenantRole::Member).await;
    let session = infra::sessions::SessionStore::new(
        api.valkey.clone(),
        api.key_prefix.clone(),
        infra::sessions::SessionLifetime {
            idle: common::session_settings().idle,
            max_age: common::session_settings().max_age,
        },
    )
    .create(member.account_id, w.tenant.id)
    .await
    .unwrap();
    let body = json!({"kind": "number", "options": {"formula": "1"}});
    let (status, refused) = send(
        api.anonymous(Method::POST, w.tenant, &path)
            .header("cookie", format!("mlbpp_session={}", session.token))
            .header("x-csrf-token", &session.session.csrf_token)
            .json(&body),
    )
    .await;
    assert_eq!((status, &refused["code"]), (403, &json!("forbidden")));
    let (status, _) = send(api.request(Method::POST, &db.tenant_b, &path).json(&body)).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn values_follow_the_ticket_and_are_never_entered() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let effort = w.field("effort", "number", json!({"decimals": 1})).await;
    let gap = w.field("gap", "number", json!({"formula": "due - start"})).await;
    w.field(
        "per_day",
        "number",
        json!({"formula": "effort / gap", "decimals": 2}),
    )
    .await;
    w.field(
        "badge",
        "short_text",
        json!({"formula": "upper(priority) & ': ' & summary"}),
    )
    .await;
    // For bugs only.
    let bug = w.type_id("PLAT", "bug").await;
    let mut urgent = field_body(
        "urgent",
        "checkbox",
        &json!({"formula": "priority = 'highest' or gap < 3"}),
    );
    urgent["allTypes"] = json!(false);
    urgent["issueTypeIds"] = json!([bug]);
    w.done(Method::POST, &format!("{}/fields", w.config), urgent)
        .await;
    w.publish().await;

    let dated = json!({
        "startDate": "2027-01-04", "dueDate": "2027-01-14", "fields": {&effort: 2.5},
    });
    let story = w.ticket("story", dated).await;
    assert_eq!(w.value(&story, "gap").await, 10);
    assert_eq!(w.value(&story, "per_day").await, 0.25, "after the one it reads");
    assert_eq!(w.value(&story, "badge").await, "MEDIUM: Login fails");
    assert_eq!(w.value(&story, "urgent").await, Value::Null, "not of its type");

    // Each change is followed at once, in the same version of the ticket.
    let before = w.issue(&story).await["version"].as_i64().unwrap();
    w.change(
        &story,
        json!({"dueDate": "2027-01-09", "priority": "high", "fields": {&effort: 8}}),
    )
    .await;
    assert_eq!(w.issue(&story).await["version"], before + 1);
    assert_eq!(w.value(&story, "gap").await, 5);
    assert_eq!(w.value(&story, "per_day").await, 1.6);
    assert_eq!(w.value(&story, "badge").await, "HIGH: Login fails");
    w.change(&story, json!({"dueDate": "2027-01-04"})).await;
    assert_eq!(
        w.value(&story, "per_day").await,
        Value::Null,
        "a division by zero"
    );
    assert_eq!(w.value(&story, "gap").await, 0);

    // The history tells what people changed, not what follows.
    let activity = w
        .get(&format!("/api/v1/issues/{story}/activity"))
        .await
        .to_string();
    assert!(
        activity.contains("dueDate") && !activity.contains(&gap),
        "{activity}"
    );

    // Nobody writes it, even to clear it.
    for value in [json!(3), Value::Null] {
        let (status, refused) = w
            .ask(
                Method::PATCH,
                &format!("/api/v1/issues/{story}"),
                &json!({"fields": {&gap: value}}),
            )
            .await;
        assert_eq!(
            (status, codes(&refused)),
            (400, vec![pair(&format!("fields.{gap}"), "calculated")])
        );
    }
    let (status, refused) = w
        .ask(
            Method::POST,
            "/api/v1/projects/PLAT/issues",
            &json!({"typeId": bug, "summary": "Forced", "fields": {&gap: 3}}),
        )
        .await;
    assert_eq!(
        (status, codes(&refused)),
        (400, vec![pair(&format!("fields.{gap}"), "calculated")])
    );

    // The forms: absent from the creation, read-only on the ticket.
    let form = w.get("/api/v1/projects/PLAT/issue-form").await;
    assert!(
        form["fields"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["key"] != "gap")
    );
    let edit = w.get(&format!("/api/v1/issues/{story}/edit-form")).await;
    assert_eq!(by(&edit["fields"], "key", "gap")["calculated"], true);
    assert_eq!(by(&edit["fields"], "key", "effort")["calculated"], false);
    let options = w.get("/api/v1/projects/PLAT/options").await;
    assert_eq!(by(&options["fields"], "key", "gap")["calculated"], true);
}

#[tokio::test]
async fn a_calculated_field_is_searched_sorted_and_exported_like_any_other() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    w.field("gap", "number", json!({"formula": "due - start"})).await;
    w.field("review_on", "date", json!({"formula": "due - 2"})).await;
    w.field("is_long", "checkbox", json!({"formula": "gap >= 10"}))
        .await;
    w.field("code", "short_text", json!({"formula": "'G' & gap"}))
        .await;
    w.publish().await;
    for due in ["2027-01-14", "2027-01-06", "2027-01-24"] {
        w.ticket("story", json!({"startDate": "2027-01-04", "dueDate": due}))
            .await;
    }
    w.ticket("story", json!({})).await;

    assert_eq!(w.search("gap > 5 ORDER BY gap DESC").await, ["PLAT-3", "PLAT-1"]);
    assert_eq!(
        w.search("gap IS NOT EMPTY ORDER BY gap ASC").await,
        ["PLAT-2", "PLAT-1", "PLAT-3"]
    );
    assert_eq!(w.search("gap IS EMPTY").await, ["PLAT-4"]);
    assert_eq!(w.search("gap = 2").await, ["PLAT-2"]);
    assert_eq!(
        w.search("review_on <= 2027-01-12 ORDER BY review_on ASC").await,
        ["PLAT-2", "PLAT-1"]
    );
    assert_eq!(w.search("code ~ G20").await, ["PLAT-3"]);
    assert_eq!(
        w.search("is_long = true ORDER BY key ASC").await,
        ["PLAT-1", "PLAT-3"]
    );

    // A file of the same query, in the same order.
    let (status, export) = w
        .ask(
            Method::POST,
            "/api/v1/exports",
            &json!({"query": "gap > 5 ORDER BY gap DESC", "columns": ["key"], "name": "long"}),
        )
        .await;
    assert_eq!(status, 201, "{export}");
    assert_eq!(export["rows"], 2, "{export}");
}

#[tokio::test]
async fn a_new_formula_is_applied_to_every_ticket_in_the_background() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    w.ticket(
        "story",
        json!({"startDate": "2027-01-04", "dueDate": "2027-01-14"}),
    )
    .await;
    // More than a batch of the job.
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, w.tenant.id)
        .await
        .unwrap();
    infra::sqlx::query(
        r#"
        INSERT INTO issue (id, tenant_id, project_id, key_number, key, type_id, status_id, summary,
                           start_date, due_date, created_at, updated_at)
        SELECT uuidv7(), tenant_id, project_id, s, 'PLAT-' || s, type_id, status_id, 'Copy ' || s,
               start_date, start_date + s, '2026-01-01', '2026-01-02'
        FROM issue, generate_series(2, 620) AS s
        WHERE key = 'PLAT-1'
        "#,
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let gap = w.field("gap", "number", json!({"formula": "due - start"})).await;
    w.publish().await;
    assert_eq!(w.value("PLAT-2", "gap").await, Value::Null, "not before the job");
    w.work().await;
    assert_eq!(w.value("PLAT-1", "gap").await, 10);
    assert_eq!(w.search("gap = 620").await, ["PLAT-620"], "the last of them too");
    assert!(w.search("gap IS EMPTY").await.is_empty());

    // Another formula: the values of the old one go.
    let path = format!("{}/fields/{gap}", w.config);
    let doubled = World::settings(
        "gap",
        &json!({"formula": "if(due - start > 600, empty, (due - start) * 2)"}),
    );
    w.done(Method::PUT, &path, doubled).await;
    w.work().await;
    assert_eq!(w.value("PLAT-2", "gap").await, 2, "a draft changes nothing");
    w.publish().await;
    w.work().await;
    assert_eq!(w.value("PLAT-2", "gap").await, 4);
    assert_eq!(w.value("PLAT-620", "gap").await, Value::Null);

    // No edit of the tickets: nobody is told their version is stale.
    let untouched = w.issue("PLAT-2").await;
    assert_eq!(untouched["version"], 1, "{untouched}");
    assert!(
        untouched["updatedAt"].as_str().unwrap().starts_with("2026-01-02"),
        "{untouched}"
    );
    // While an edit still dates it.
    w.change("PLAT-2", json!({"priority": "high"})).await;
    assert!(
        !w.issue("PLAT-2").await["updatedAt"]
            .as_str()
            .unwrap()
            .starts_with("2026-01-02")
    );
}

#[tokio::test]
async fn values_follow_the_formulas_of_the_project_a_ticket_is_in() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let gap = w.field("gap", "number", json!({"formula": "due - start"})).await;
    w.publish().await;
    let dated = json!({"startDate": "2027-01-04", "dueDate": "2027-01-14"});
    w.ticket("story", dated.clone()).await;
    w.ticket("story", dated).await;

    // The same field with another formula, in a copy of the configuration.
    let copy = w
        .done(
            Method::POST,
            &format!("{}/duplicate", w.config),
            json!({"nameTranslations": {"en": "Copy"}}),
        )
        .await;
    let copy = id(&copy);
    let other = format!("/api/v1/project-configs/{copy}");
    let tripled = World::settings("gap", &json!({"formula": "(due - start) * 3"}));
    w.done(Method::PUT, &format!("{other}/fields/{gap}"), tripled)
        .await;
    w.done(Method::POST, &format!("{other}/publish"), json!({})).await;
    w.project("Customers", "CRM", &copy).await;

    // A ticket moved there: not a value lost, a value calculated again.
    let plan = w
        .done(
            Method::POST,
            "/api/v1/issues/PLAT-1/move-plan",
            json!({"projectKey": "CRM"}),
        )
        .await;
    assert!(!plan.to_string().contains(&gap), "{plan}");
    w.done(
        Method::POST,
        "/api/v1/issues/PLAT-1/move",
        json!({"projectKey": "CRM"}),
    )
    .await;
    assert_eq!(w.value("CRM-1", "gap").await, 30);

    // The whole project on that configuration.
    w.assign(&w.project, &copy).await;
    w.work().await;
    assert_eq!(w.value("PLAT-2", "gap").await, 30);
}
