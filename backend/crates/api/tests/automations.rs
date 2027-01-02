//! Integration tests of the automations (P02-US03) on real PostgreSQL and
//! Valkey, the worker running the jobs: rules saved in the configuration,
//! checked and published; each trigger and each action; a rule refused as a
//! whole, a loop stopped, the limit of the organization; a job run again
//! without effect; a schedule run once a day; the try on a ticket that
//! leaves nothing; the log, the history and the isolation of tenants.

#![allow(clippy::unwrap_used)]

mod common;

use common::{TestApi, json, multi};
use infra::accounts::TenantRole;
use infra::uuid::Uuid;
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
        let config = world
            .done(
                Method::POST,
                "/api/v1/project-configs",
                json!({"nameTranslations": {"en": "Automated"}}),
            )
            .await;
        world.config_id = config["id"].as_str().unwrap().to_owned();
        world.config = format!("/api/v1/project-configs/{}", world.config_id);
        let project = world
            .done(
                Method::POST,
                "/api/v1/nodes",
                json!({"type": "project", "name": "Platform", "key": "PLAT"}),
            )
            .await;
        world.project = project["id"].as_str().unwrap().to_owned();
        world
            .done(
                Method::PUT,
                &format!("/api/v1/nodes/{}/configuration", world.project),
                json!({"configId": config["id"]}),
            )
            .await;
        world
    }

    fn admin(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        self.api
            .request(method, self.tenant, path)
            .header("accept-language", "en")
            .header("if-match", "*")
    }

    async fn post(&self, path: &str, body: Value) -> (u16, Value) {
        send(self.admin(Method::POST, path).json(&body)).await
    }

    /// What the admin is answered, successfully.
    async fn done(&self, method: Method, path: &str, body: Value) -> Value {
        let mut request = self.admin(method.clone(), path);
        if method != Method::GET {
            request = request.json(&body);
        }
        let (status, answer) = send(request).await;
        assert!((200..300).contains(&status), "{method} {path}: {status} {answer}");
        answer
    }

    async fn get(&self, path: &str) -> Value {
        self.done(Method::GET, path, Value::Null).await
    }

    /// Adds a rule to the draft: its id.
    async fn rule(&self, name: &str, trigger: Value, condition: &str, actions: Value) -> String {
        let body = json!({
            "nameTranslations": {"en": name}, "trigger": trigger, "condition": condition, "actions": actions,
        });
        self.done(Method::POST, &format!("{}/automations", self.config), body)
            .await["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn publish(&self) {
        self.done(Method::POST, &format!("{}/publish", self.config), json!({}))
            .await;
    }

    /// The id of the type `kind`.
    async fn kind(&self, kind: &str) -> Value {
        let form = self.get("/api/v1/projects/PLAT/issue-form").await;
        by(&form["types"], "key", kind)["id"].clone()
    }

    /// The id of the status named `name`.
    async fn status(&self, name: &str) -> Value {
        let workflow = self.get(&format!("{}/workflows", self.config)).await["items"][0].clone();
        by(&workflow["statuses"], "label", name)["id"].clone()
    }

    /// A story: its key.
    async fn ticket(&self, summary: &str) -> String {
        let body = json!({"typeId": self.kind("story").await, "summary": summary});
        self.done(Method::POST, "/api/v1/projects/PLAT/issues", body)
            .await["key"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn issue(&self, ticket: &str) -> Value {
        self.get(&format!("/api/v1/issues/{ticket}")).await
    }

    async fn change(&self, ticket: &str, body: Value) {
        self.done(Method::PATCH, &format!("/api/v1/issues/{ticket}"), body)
            .await;
    }

    /// The runs logged, newest first.
    async fn runs(&self, query: &str) -> Vec<Value> {
        self.get(&format!("{}/automation-runs{query}", self.config)).await["items"]
            .as_array()
            .unwrap()
            .clone()
    }

    async fn work(&self) {
        self.work_within(domain::automation::DEFAULT_RUNS_PER_HOUR).await;
    }

    /// Runs the queued jobs as the worker does.
    async fn work_within(&self, limit: u32) {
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
            automation_runs_per_hour: limit,
        };
        let runner = worker::jobs::JobRunner::new(self.db.app_pool.clone());
        while runner.next_batch(&jobs).await == worker::Batch::Processed {}
    }

    async fn count(&self, sql: &'static str) -> i64 {
        // As the application: the owner sees no row of some tables.
        let mut tx = infra::db::begin_tenant_tx(&self.db.app_pool, self.tenant.id)
            .await
            .unwrap();
        infra::sqlx::query_scalar(sql).fetch_one(&mut *tx).await.unwrap()
    }
}

fn set_priority(priority: &str) -> Value {
    json!({"kind": "set_field", "field": "priority", "value": priority})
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

#[tokio::test]
async fn rules_are_checked_versioned_and_published() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let path = format!("{}/automations", w.config);

    let (status, refused) = w
        .post(
            &path,
            json!({
                "nameTranslations": {"en": "Bad"},
                "trigger": {"kind": "transitioned", "statusIds": [Uuid::nil()]},
                "condition": "assignee = currentUser()",
                "actions": [set_priority("urgent"), {"kind": "comment", "text": " "}],
            }),
        )
        .await;
    assert_eq!(status, 400, "{refused}");
    assert_eq!(
        codes(&refused),
        [
            pair("trigger.statusIds[0]", "not_found"),
            pair("condition", "current_user"),
            pair("actions[0].value", "invalid"),
            pair("actions[1].text", "required"),
        ]
    );

    let field = w
        .done(
            Method::POST,
            &format!("{}/fields", w.config),
            json!({"key": "score", "labelTranslations": {"en": "Score"}, "kind": "number", "allTypes": true}),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let rule = w
        .rule(
            "Score it",
            json!({"kind": "created"}),
            "",
            json!([{"kind": "set_field", "field": format!("fields.{field}"), "value": 3}]),
        )
        .await;
    let list = w.get(&path).await;
    assert_eq!(list["stage"], "draft");
    assert_eq!(list["items"][0]["name"], "Score it");
    assert_eq!(list["items"][0]["enabled"], true);
    assert_eq!(list["items"][0]["lastRun"], Value::Null);

    // Not published: nothing runs.
    let before = w.ticket("Before").await;
    w.work().await;
    assert!(w.runs("").await.is_empty());
    assert_eq!(w.issue(&before).await["version"], 1);

    w.publish().await;
    let after = w.ticket("After").await;
    w.work().await;
    assert_eq!(
        by(&w.issue(&after).await["fields"], "fieldId", &field)["value"],
        json!(3.0)
    );
    assert_eq!(w.get(&path).await["items"][0]["lastRun"]["status"], "done");

    // A rule left naming a removed field keeps the draft from being published.
    w.done(
        Method::DELETE,
        &format!("{}/fields/{field}", w.config),
        json!(null),
    )
    .await;
    let impact = w.get(&format!("{}/publish-impact", w.config)).await;
    assert_eq!(impact["automationProblems"][0]["automationId"], rule);
    assert_eq!(impact["automationProblems"][0]["field"], "actions[0].field");
    let (status, refused) = w.post(&format!("{}/publish", w.config), json!({})).await;
    assert_eq!(
        (status, &refused["code"]),
        (409, &json!("automation.invalid")),
        "{refused}"
    );
    w.done(Method::DELETE, &format!("{path}/{rule}"), json!(null))
        .await;
    w.publish().await;
    assert_eq!(w.get(&path).await["items"], json!([]));

    // A member who administers nothing reads none of it.
    let member = db.add_member(&db.tenant_a, TenantRole::Member).await;
    let settings = common::session_settings();
    let opened = infra::sessions::SessionStore::new(
        api.valkey.clone(),
        api.key_prefix.clone(),
        infra::sessions::SessionLifetime {
            idle: settings.idle,
            max_age: settings.max_age,
        },
    )
    .create(member.account_id, db.tenant_a.id)
    .await
    .unwrap();
    for path in [path, format!("{}/automation-runs", w.config)] {
        let (status, refused) = send(
            api.anonymous(Method::GET, &db.tenant_a, &path)
                .header("cookie", format!("mlbpp_session={}", opened.token)),
        )
        .await;
        assert_eq!(
            (status, &refused["code"]),
            (403, &json!("forbidden")),
            "{refused}"
        );
    }
}

#[tokio::test]
async fn each_change_starts_its_rules_and_each_action_is_done() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let (started, subtask, story) = (
        w.status("In progress").await,
        w.kind("subtask").await,
        w.kind("story").await,
    );
    w.rule(
        "On creation",
        json!({"kind": "created"}),
        "summary ~ \"urgent\"",
        json!([
            set_priority("highest"),
            {"kind": "set_field", "field": "dueDate", "inDays": 7},
            {"kind": "assign", "assignTo": "author"},
        ]),
    )
    .await;
    w.rule(
        "On priority",
        json!({"kind": "field_changed", "fields": ["priority"]}),
        "priority = low",
        json!([{"kind": "transition", "statusId": started}]),
    )
    .await;
    w.rule(
        "On start",
        json!({"kind": "transitioned", "statusIds": [started]}),
        "",
        json!([
            {"kind": "comment", "text": "{ticket} started", "public": false},
            {"kind": "create_ticket", "typeId": subtask, "summary": "Review {title}", "place": "under"},
            {"kind": "create_ticket", "typeId": story, "summary": "Document {ticket}", "place": "linked"},
        ]),
    )
    .await;
    w.rule(
        "On comment",
        json!({"kind": "commented"}),
        "priority = medium",
        json!([{"kind": "notify", "message": "See {ticket}", "recipients": {"recipientKinds": ["reporter"]}}]),
    )
    .await;
    w.publish().await;

    let plain = w.ticket("Plain").await;
    let urgent = w.ticket("An urgent matter").await;
    w.work().await;
    assert_eq!(
        w.issue(&plain).await["priority"],
        "medium",
        "its condition does not hold"
    );
    let issue = w.issue(&urgent).await;
    assert_eq!(issue["priority"], "highest");
    assert!(issue["dueDate"].is_string());
    assert_eq!(issue["assignee"]["id"], issue["reporter"]["id"]);

    // The history says which rule did it.
    let history = w.get(&format!("/api/v1/issues/{urgent}/activity")).await;
    let entry = &history["items"][0];
    assert_eq!(
        (&entry["origin"], &entry["rule"], &entry["actor"]["name"]),
        (&json!("automation"), &json!("On creation"), &json!("Automation"))
    );
    let created = history["items"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (&created["action"], &created["rule"]),
        (&json!("created"), &Value::Null)
    );

    // One rule starts another: the priority, the transition, its tickets.
    w.change(&plain, json!({"priority": "low"})).await;
    w.work().await;
    let issue = w.issue(&plain).await;
    assert_eq!(issue["status"]["id"], started);
    let comments = w.get(&format!("/api/v1/issues/{plain}/comments")).await;
    let text = comments.to_string();
    assert!(
        text.contains(" started") && text.contains("Automation"),
        "{comments}"
    );
    let runs = w.runs("?status=done").await;
    let on_start = by(&json!(runs), "automationName", "On start").clone();
    assert_eq!(on_start["issueKey"], plain.as_str());
    let (under, linked) = (
        on_start["actions"][1]["issueKey"].as_str().unwrap(),
        on_start["actions"][2]["issueKey"].as_str().unwrap(),
    );
    let under = w.issue(under).await;
    assert_eq!(under["summary"], "Review Plain");
    assert_eq!(under["parentId"], issue["id"]);
    assert_eq!(under["reporter"]["name"], "Automation");
    let links = w.get(&format!("/api/v1/issues/{linked}?expand=links")).await;
    assert!(links.to_string().contains(&plain), "{links}");

    // A comment: its rule notifies the reporter, who wrote it.
    let calm = w.ticket("Calm").await;
    w.done(
        Method::POST,
        &format!("/api/v1/issues/{calm}/comments"),
        json!({"content": {"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "Hi"}]}]}}),
    )
    .await;
    w.work().await;
    let mine = w.get("/api/v1/me/notifications").await;
    let told = by(&mine["items"], "event", "automation");
    assert_eq!(told["issueKey"], calm.as_str());
    assert!(told.to_string().contains(&format!("See {calm}")), "{told}");
}

#[tokio::test]
async fn a_rule_refused_changes_nothing_and_says_why() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let done = w.status("Done").await;
    w.rule(
        "Close at once",
        json!({"kind": "created"}),
        "",
        json!([set_priority("low"), {"kind": "transition", "statusId": done}]),
    )
    .await;
    w.publish().await;
    let ticket = w.ticket("Open").await;
    w.work().await;
    let issue = w.issue(&ticket).await;
    assert_eq!(
        (&issue["priority"], &issue["version"]),
        (&json!("medium"), &json!(1)),
        "all or nothing"
    );
    let runs = w.runs("").await;
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["status"], "failed");
    assert_eq!(runs[0]["failure"]["code"], "no_transition");
    assert_eq!(runs[0]["failure"]["action"], 1);
    assert_eq!(runs[0]["actions"], json!([]));
}

#[tokio::test]
async fn a_loop_is_stopped_and_the_organization_has_a_limit() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let on_priority = json!({"kind": "field_changed", "fields": ["priority"]});
    w.rule(
        "Ping",
        on_priority.clone(),
        "priority = low",
        json!([set_priority("high")]),
    )
    .await;
    let pong = w
        .rule(
            "Pong",
            on_priority,
            "priority = high",
            json!([set_priority("low")]),
        )
        .await;
    w.publish().await;
    let ticket = w.ticket("Ball").await;
    w.change(&ticket, json!({"priority": "low"})).await;
    w.work().await;
    let runs = w.runs("").await;
    let of = |status: &str| runs.iter().filter(|r| r["status"] == status).count();
    assert_eq!(of("stopped"), 1, "{runs:?}");
    assert_eq!(of("done"), 5, "{runs:?}");
    assert_eq!(runs[0]["status"], "stopped");

    // Switched off at once, without publishing: it goes no further.
    w.done(
        Method::PUT,
        &format!("{}/automations/{pong}/switch", w.config),
        json!({"enabled": false}),
    )
    .await;
    let other = w.ticket("Second").await;
    w.change(&other, json!({"priority": "low"})).await;
    w.work().await;
    assert_eq!(w.issue(&other).await["priority"], "high");
    assert_eq!(w.runs("").await.len(), runs.len() + 1);

    // No run left this hour: said once, whatever the changes.
    for _ in 0..2 {
        w.change(&other, json!({"priority": "low"})).await;
        w.work_within(1).await;
        assert_eq!(w.issue(&other).await["priority"], "low");
        w.change(&other, json!({"priority": "medium"})).await;
        w.work_within(1).await;
    }
    assert_eq!(w.runs("?status=limited").await.len(), 1);
}

#[tokio::test]
async fn a_job_run_again_does_nothing_twice() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    w.rule(
        "Greet",
        json!({"kind": "created"}),
        "",
        json!([{"kind": "comment", "text": "Hello"}]),
    )
    .await;
    w.publish().await;
    w.ticket("One").await;
    w.work().await;
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, db.tenant_a.id)
        .await
        .unwrap();
    let event: Uuid =
        infra::sqlx::query_scalar("SELECT id FROM outbox_event WHERE kind = 'issue.created' LIMIT 1")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    drop(tx);
    for _ in 0..2 {
        let mut tx = infra::db::begin_tenant_tx(&db.app_pool, db.tenant_a.id)
            .await
            .unwrap();
        let job = infra::automation_runs::EventJob { event_id: event };
        let ran = infra::automation_runs::run_event(&mut tx, &job, 100)
            .await
            .unwrap();
        assert_eq!(ran, infra::automation_runs::Ran::default());
        tx.commit().await.unwrap();
    }
    assert_eq!(w.count("SELECT count(*) FROM comment").await, 1);
    assert_eq!(w.count("SELECT count(*) FROM automation_run").await, 1);

    // Nor does another tenant reach the event.
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, db.tenant_b.id)
        .await
        .unwrap();
    let job = infra::automation_runs::EventJob { event_id: event };
    infra::automation_runs::run_event(&mut tx, &job, 100)
        .await
        .unwrap();
    let seen: i64 = infra::sqlx::query_scalar("SELECT count(*) FROM automation_run")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(seen, 0);
}

#[tokio::test]
async fn a_schedule_runs_once_a_day_on_the_tickets_it_names() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let daily = json!({"kind": "scheduled", "frequency": "daily", "time": "00:00"});
    let (status, refused) = w
        .post(
            &format!("{}/automations", w.config),
            json!({"nameTranslations": {"en": "All"}, "trigger": daily, "actions": [set_priority("low")]}),
        )
        .await;
    assert_eq!(
        (status, codes(&refused)),
        (400, vec![pair("condition", "required")])
    );
    let rule = w
        .rule(
            "Every night",
            daily,
            "priority = high",
            json!([set_priority("low")]),
        )
        .await;
    w.publish().await;
    let (high, medium) = (w.ticket("High").await, w.ticket("Medium").await);
    w.change(&high, json!({"priority": "high"})).await;
    w.work().await;

    let due = async || {
        let mut conn = db.app_pool.acquire().await.unwrap();
        infra::automation_runs::queue_due(&mut conn).await.unwrap()
    };
    // Midnight had passed when it was published.
    assert_eq!(due().await, 0);
    infra::sqlx::query("UPDATE project_config_version SET published_at = now() - interval '3 days'")
        .execute(&db.owner_pool)
        .await
        .unwrap();
    // Off, the day passes without it, even switched on since.
    let switch = format!("{}/automations/{rule}/switch", w.config);
    w.done(Method::PUT, &switch, json!({"enabled": false})).await;
    assert_eq!(due().await, 0);
    w.done(Method::PUT, &switch, json!({"enabled": true})).await;
    assert_eq!(due().await, 0);

    infra::sqlx::query("DELETE FROM automation_slot")
        .execute(&db.owner_pool)
        .await
        .unwrap();
    assert_eq!(due().await, 1);
    assert_eq!(due().await, 0, "once a day");
    w.work().await;
    assert_eq!(w.issue(&high).await["priority"], "low");
    assert_eq!(w.issue(&medium).await["version"], 1);
    let runs = w.runs(&format!("?automation={rule}")).await;
    assert_eq!(runs.len(), 1);
    assert_eq!(
        (&runs[0]["trigger"], &runs[0]["issueKey"]),
        (&json!("scheduled"), &json!(high))
    );
}

#[tokio::test]
async fn a_try_on_a_ticket_tells_what_it_would_do_and_leaves_nothing() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let w = World::new(&db, &api).await;
    let (started, story) = (w.status("In progress").await, w.kind("story").await);
    let rule = w
        .rule(
            "Start",
            json!({"kind": "commented"}),
            "priority = medium",
            json!([
                {"kind": "transition", "statusId": started},
                {"kind": "assign", "assignTo": "author"},
                {"kind": "create_ticket", "typeId": story, "summary": "Next", "place": "alone"},
                {"kind": "notify", "message": "x", "recipients": {"recipientKinds": ["reporter"]}},
            ]),
        )
        .await;
    let ticket = w.ticket("Tried").await;
    w.work().await;
    let test = format!("{}/automations/{rule}/test", w.config);
    let counts = async || {
        (
            w.count("SELECT count(*) FROM issue").await,
            w.count("SELECT count(*) FROM outbox_event").await,
            w.count("SELECT count(*) FROM job").await,
            w.count("SELECT count(*) FROM audit_log").await,
            w.count("SELECT count(*) FROM automation_run").await,
        )
    };
    let before = counts().await;
    let (status, tried) = w.post(&test, json!({"issue": ticket})).await;
    assert_eq!(status, 200, "{tried}");
    assert_eq!(tried["conditionMet"], true);
    assert_eq!(tried["failure"], Value::Null);
    assert_eq!(tried["actions"].as_array().unwrap().len(), 4);
    assert_eq!(tried["actions"][0]["changed"], true);
    assert_eq!(counts().await, before);
    assert_eq!(w.issue(&ticket).await["version"], 1);

    w.change(&ticket, json!({"priority": "low"})).await;
    let (_, tried) = w.post(&test, json!({"issue": ticket})).await;
    assert_eq!(
        (&tried["conditionMet"], &tried["actions"]),
        (&json!(false), &json!([]))
    );
    let (status, refused) = w.post(&test, json!({"issue": "PLAT-999"})).await;
    assert_eq!((status, codes(&refused)), (400, vec![pair("issue", "not_found")]));
}
