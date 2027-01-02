//! Integration tests of the advanced conditions of transitions (P02-US02)
//! on real PostgreSQL and Valkey: groups of conditions saved in the
//! configuration, checked and named; each kind of condition (people, field
//! values, sub-tasks, linked tickets) deciding what a ticket is offered; a
//! refusal naming what is not met in the single, board and bulk paths, in
//! the language of the request; a tenant admin held by what is asked of the
//! ticket only.

#![allow(clippy::unwrap_used)]

mod common;

use common::{TestApi, json, multi};
use infra::accounts::TenantRole;
use infra::uuid::Uuid;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

type Session = (String, String);

async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
    json(request.send().await.unwrap()).await
}

fn assert_problem(status: u16, body: &Value, expected_status: u16, code: &str) {
    assert_eq!(status, expected_status, "{body}");
    assert_eq!(body["code"], code, "{body}");
}

fn by<'a>(items: &'a Value, field: &str, value: &str) -> &'a Value {
    items
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item[field] == value)
        .unwrap_or_else(|| panic!("no {field} {value} in {items}"))
}

/// A tenant, its project PLAT on a configuration of its own, and a
/// contributor of the project.
struct World<'a> {
    api: &'a TestApi,
    tenant: &'a SeedTenant,
    /// `/api/v1/project-configs/{id}`.
    config: String,
    project: String,
    contributor: Session,
    account: Uuid,
    manager: Uuid,
}

impl<'a> World<'a> {
    async fn new(db: &'a TestDb, api: &'a TestApi) -> Self {
        let tenant = &db.tenant_a;
        let account = db.add_member(tenant, TenantRole::Member).await.account_id;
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
        let role = async |label: &str| -> Uuid {
            infra::sqlx::query_scalar("SELECT id FROM role WHERE tenant_id = $1 AND label ->> 'en' = $2")
                .bind(tenant.id)
                .bind(label)
                .fetch_one(&db.owner_pool)
                .await
                .unwrap()
        };
        let mut world = World {
            api,
            tenant,
            config: String::new(),
            project: String::new(),
            contributor: (opened.token, opened.session.csrf_token),
            account,
            manager: role("Project manager").await,
        };
        let contributor = role("Contributor").await;
        let config = world
            .done(
                Method::POST,
                "/api/v1/project-configs",
                json!({"nameTranslations": {"en": "Guarded"}}),
            )
            .await;
        world.config = format!("/api/v1/project-configs/{}", config["id"].as_str().unwrap());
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
            .done(
                Method::POST,
                &format!("/api/v1/nodes/{}/grants", world.project),
                json!({"roleId": contributor, "accountId": account}),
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

    fn member(&self, method: Method, path: &str, language: &str) -> reqwest::RequestBuilder {
        self.api
            .anonymous(method, self.tenant, path)
            .header("accept-language", language)
            .header("if-match", "*")
            .header("cookie", format!("mlbpp_session={}", self.contributor.0))
            .header("x-csrf-token", &self.contributor.1)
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

    /// Adds a field to the draft: its id.
    async fn field(&self, body: Value) -> Value {
        let mut body = body;
        body["allTypes"] = json!(true);
        self.done(Method::POST, &format!("{}/fields", self.config), body)
            .await["id"]
            .clone()
    }

    /// Sets the conditions of the transition `name`: the status and the
    /// answer.
    async fn condition(&self, name: &str, conditions: &Value) -> (u16, Value) {
        let workflow = self.get(&format!("{}/workflows", self.config)).await["items"][0].clone();
        let transition = by(&workflow["transitions"], "name", name).clone();
        let path = format!(
            "{}/workflow-transitions/{}",
            self.config,
            transition["id"].as_str().unwrap()
        );
        send(self.admin(Method::PUT, &path).json(&json!({
            "nameTranslations": transition["nameTranslations"],
            "fromId": transition["fromId"],
            "toId": transition["toId"],
            "rules": {"conditions": conditions},
        })))
        .await
    }

    /// Publishes the configuration with these conditions on "Start".
    async fn start_takes(&self, conditions: Value) {
        let (status, saved) = self.condition("Start", &conditions).await;
        assert_eq!(status, 200, "{saved}");
        self.done(Method::POST, &format!("{}/publish", self.config), json!({}))
            .await;
    }

    /// A ticket of the type `kind`, under `parent`: its key and id.
    async fn ticket(&self, kind: &str, parent: Option<&Value>) -> (String, Value) {
        let form = self.get("/api/v1/projects/PLAT/issue-form").await;
        let mut body = json!({"typeId": by(&form["types"], "key", kind)["id"], "summary": kind});
        if let Some(parent) = parent {
            body["parentId"] = parent.clone();
        }
        let created = self
            .done(Method::POST, "/api/v1/projects/PLAT/issues", body)
            .await;
        (created["key"].as_str().unwrap().to_owned(), created["id"].clone())
    }

    async fn change(&self, key: &str, body: Value) {
        self.done(Method::PATCH, &format!("/api/v1/issues/{key}"), body)
            .await;
    }

    /// Whether the contributor is offered "Start" on `key`.
    async fn offered(&self, key: &str) -> bool {
        let path = format!("/api/v1/issues/{key}/transitions");
        let (status, offered) = send(self.member(Method::GET, &path, "en")).await;
        assert_eq!(status, 200, "{offered}");
        offered.as_array().unwrap().iter().any(|t| t["name"] == "Start")
    }

    /// The id of the published transition `name`.
    async fn transition(&self, name: &str) -> Value {
        let workflow = self.get("/api/v1/projects/PLAT/options").await["workflows"][0].clone();
        by(&workflow["transitions"], "name", name)["id"].clone()
    }

    /// The contributor runs "Start" on `key`.
    async fn start(&self, key: &str, language: &str) -> (u16, Value) {
        let path = format!("/api/v1/issues/{key}/transitions");
        let body = json!({"transitionId": self.transition("Start").await});
        send(self.member(Method::POST, &path, language).json(&body)).await
    }

    /// The admin cancels `ticket`: a status of the category "done".
    async fn finish(&self, ticket: &str) {
        let body = json!({"transitionId": self.transition("Cancel").await});
        let moved = self
            .done(
                Method::POST,
                &format!("/api/v1/issues/{ticket}/transitions"),
                body,
            )
            .await;
        assert_eq!(moved["status"]["category"], "done", "{moved}");
    }
}

fn all(conditions: &Value) -> Value {
    json!({"group": {"mode": "all", "conditions": conditions}})
}

#[tokio::test]
async fn groups_of_conditions_are_saved_named_and_checked() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let world = World::new(&db, &api).await;
    let cost = world
        .field(json!({"key": "cost", "labelTranslations": {"en": "Cost"}, "kind": "number"}))
        .await;
    let owner = world
        .field(json!({"key": "owner", "labelTranslations": {"en": "Owner"}, "kind": "user"}))
        .await;
    let condition = all(&json!([
        {"kind": "field", "fieldId": cost, "operator": "at_least", "value": 10.5},
        {"kind": "group", "group": {"mode": "any", "conditions": [
            {"kind": "roles", "roleIds": [world.manager]},
            {"kind": "assignee", "person": "current_user"},
            {"kind": "field", "fieldId": owner, "operator": "equals", "value": world.account},
        ]}},
        {"kind": "subtasks", "quantifier": "all", "statusCategories": ["done"]},
        {"kind": "links", "relation": "blocked_by", "quantifier": "none", "statusCategories": ["todo", "in_progress"]},
    ]));
    let (status, saved) = world.condition("Start", &condition).await;
    assert_eq!(status, 200, "{saved}");
    let mut expected = condition.clone();
    expected["roleIds"] = json!([]);
    expected["groupIds"] = json!([]);
    assert_eq!(
        by(&saved["transitions"], "name", "Start")["rules"]["conditions"],
        expected
    );
    // The list names the role and the member, a value of a user field.
    let list = world.get(&format!("{}/workflows", world.config)).await;
    assert_eq!(list["references"]["roles"][0]["id"], json!(world.manager));
    assert_eq!(list["references"]["members"][0]["id"], json!(world.account));

    // A field removed from the draft leaves the conditions.
    let path = format!("{}/fields/{}", world.config, cost.as_str().unwrap());
    let (status, _) = send(world.admin(Method::DELETE, &path)).await;
    assert!((200..300).contains(&status), "{status}");
    let workflow = world.get(&format!("{}/workflows", world.config)).await["items"][0].clone();
    let rest = &by(&workflow["transitions"], "name", "Start")["rules"]["conditions"]["group"]["conditions"];
    assert_eq!(rest.as_array().unwrap().len(), 3, "{rest}");

    // What only names roles and groups keeps its first form.
    let simple = json!({"roleIds": [world.manager], "groupIds": []});
    let as_group =
        json!({"group": {"mode": "any", "conditions": [{"kind": "roles", "roleIds": [world.manager]}]}});
    let empty = json!({"roleIds": [], "groupIds": []});
    for (given, kept) in [
        (&simple, &simple),
        (&as_group, &simple),
        (&all(&json!([])), &empty),
    ] {
        let (status, saved) = world.condition("Start", given).await;
        assert_eq!(status, 200, "{saved}");
        assert_eq!(
            by(&saved["transitions"], "name", "Start")["rules"]["conditions"],
            *kept
        );
    }

    // Each error at its place.
    let foreign = db.add_member(&db.tenant_b, TenantRole::Member).await.account_id;
    for (conditions, field, code) in [
        (
            all(&json!([{"kind": "group", "group": {"mode": "any", "conditions": []}}])),
            "rules.conditions.group.conditions[0].group.conditions",
            "required",
        ),
        (
            json!({"group": {"mode": "any", "conditions": [{"kind": "roles"}]}}),
            "rules.conditions.group.conditions[0].roleIds",
            "required",
        ),
        (
            all(&json!([{"kind": "group", "group": {"mode": "any", "conditions": [
                {"kind": "reporter", "person": "member", "accountId": foreign}]}}])),
            "rules.conditions.group.conditions[0].group.conditions[0].accountId",
            "unknown_member",
        ),
        (
            all(&json!([{"kind": "field", "fieldId": owner, "operator": "less_than", "value": 1}])),
            "rules.conditions.group.conditions[0].operator",
            "not_applicable",
        ),
        (
            all(&json!([{"kind": "field", "fieldId": cost, "operator": "is_empty"}])),
            "rules.conditions.group.conditions[0].fieldId",
            "not_found",
        ),
        (
            all(
                &json!([{"kind": "subtasks", "quantifier": "all", "statusCategories": ["done"], "relation": "blocks"}]),
            ),
            "rules.conditions.group.conditions[0].relation",
            "not_applicable",
        ),
        (
            json!({"roleIds": [world.manager], "group": {"mode": "all", "conditions": [{"kind": "assignee", "person": "nobody"}]}}),
            "rules.conditions.group",
            "not_applicable",
        ),
    ] {
        let (status, refused) = world.condition("Start", &conditions).await;
        assert_problem(status, &refused, 400, "validation_failed");
        assert_eq!(
            refused["errors"],
            json!([{"field": field, "code": code}]),
            "{conditions}"
        );
    }
}

#[tokio::test]
async fn each_kind_of_condition_decides_what_a_ticket_is_offered() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let world = World::new(&db, &api).await;
    let cost = world
        .field(json!({"key": "cost", "labelTranslations": {"en": "Cost", "fr": "Coût"}, "kind": "number"}))
        .await;
    let (story, story_id) = {
        world.start_takes(json!({})).await;
        world.ticket("story", None).await
    };
    assert!(world.offered(&story).await);

    // A value.
    world
        .start_takes(all(
            &json!([{"kind": "field", "fieldId": cost, "operator": "at_least", "value": 10}]),
        ))
        .await;
    assert!(!world.offered(&story).await);
    let (status, refused) = world.start(&story, "fr").await;
    assert_problem(status, &refused, 409, "transition.condition_not_met");
    assert_eq!(
        refused["conditions"],
        json!(["le champ « Coût » est au moins 10"])
    );
    assert_eq!(
        refused["detail"],
        "the transition takes that the field “Cost” is at least 10"
    );
    world
        .change(&story, json!({"fields": {cost.as_str().unwrap(): 12}}))
        .await;
    assert!(world.offered(&story).await);

    // People: assigned to whoever takes it, or reported by someone else.
    world
        .start_takes(all(&json!([{"kind": "assignee", "person": "current_user"}])))
        .await;
    assert!(!world.offered(&story).await);
    world.change(&story, json!({"assigneeId": world.account})).await;
    assert!(world.offered(&story).await);
    world
        .start_takes(all(&json!([{"kind": "reporter", "person": "current_user"}])))
        .await;
    assert!(!world.offered(&story).await, "the admin reported it");

    // Its sub-tasks: all done.
    world
        .start_takes(all(
            &json!([{"kind": "subtasks", "quantifier": "all", "statusCategories": ["done"]}]),
        ))
        .await;
    assert!(world.offered(&story).await, "none yet");
    let (subtask, _) = world.ticket("subtask", Some(&story_id)).await;
    assert!(!world.offered(&story).await);
    world.finish(&subtask).await;
    assert!(world.offered(&story).await);

    // The tickets blocking it: none open, whatever it blocks itself.
    world
        .start_takes(all(&json!([{
            "kind": "links", "relation": "blocked_by", "quantifier": "none",
            "statusCategories": ["todo", "in_progress"]
        }])))
        .await;
    let (blocker, _) = world.ticket("task", None).await;
    let (blocked, _) = world.ticket("task", None).await;
    for (relation, other) in [("blocks", &blocked), ("blocked_by", &blocker)] {
        assert!(world.offered(&story).await, "before {relation}");
        world
            .done(
                Method::POST,
                &format!("/api/v1/issues/{story}/links"),
                json!({"relation": relation, "issue": other}),
            )
            .await;
    }
    assert!(!world.offered(&story).await);
    let (status, refused) = world.start(&story, "en").await;
    assert_problem(status, &refused, 409, "transition.condition_not_met");
    assert_eq!(
        refused["conditions"],
        json!(["no ticket blocking this one is “To do” or “In progress”"])
    );
    // A tenant admin is held by it too: it asks nothing of them.
    let path = format!("/api/v1/issues/{story}/transitions");
    let (status, refused) = send(
        world
            .admin(Method::POST, &path)
            .json(&json!({"transitionId": world.transition("Start").await})),
    )
    .await;
    assert_problem(status, &refused, 409, "transition.condition_not_met");
    world.finish(&blocker).await;
    let (status, started) = world.start(&story, "en").await;
    assert_eq!(status, 200, "{started}");
    assert_eq!(started["status"]["key"], "in_progress");
}

#[tokio::test]
async fn nested_groups_refuse_with_what_misses_in_every_path() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let world = World::new(&db, &api).await;
    let agreed = world
        .field(json!({"key": "agreed", "labelTranslations": {"en": "Agreed"}, "kind": "checkbox"}))
        .await;
    // Agreed; and a project manager, or whoever it is assigned to.
    world
        .start_takes(all(&json!([
            {"kind": "field", "fieldId": agreed, "operator": "equals", "value": true},
            {"kind": "group", "group": {"mode": "any", "conditions": [
                {"kind": "roles", "roleIds": [world.manager]},
                {"kind": "assignee", "person": "current_user"},
            ]}},
        ])))
        .await;
    let (open, open_id) = world.ticket("task", None).await;
    let (ready, ready_id) = world.ticket("task", None).await;
    world
        .change(
            &ready,
            json!({"assigneeId": world.account, "fields": {agreed.as_str().unwrap(): true}}),
        )
        .await;
    let both = json!([
        "the field “Agreed” is ticked",
        "you have the role “Project manager”, or the ticket is assigned to you",
    ]);

    // The options of the project do not rule it out: it depends on the ticket.
    let (_, options) = send(world.member(Method::GET, "/api/v1/projects/PLAT/options", "en")).await;
    let start = by(&options["workflows"][0]["transitions"], "name", "Start");
    assert_eq!(start["allowed"], true, "{options}");

    // One ticket.
    let (status, refused) = world.start(&open, "en").await;
    assert_problem(status, &refused, 409, "transition.condition_not_met");
    assert_eq!(refused["conditions"], both);

    // A card dropped in a column.
    let board = world
        .done(
            Method::POST,
            "/api/v1/boards",
            json!({
                "nodeId": world.project, "name": "Team", "filter": "project = PLAT",
                "columns": [
                    {"name": "To do", "statuses": ["todo"]},
                    {"name": "In progress", "statuses": ["in_progress"]},
                ],
            }),
        )
        .await;
    let column = by(&board["columns"], "name", "In progress")["id"].clone();
    let moves = format!("/api/v1/boards/{}/moves", board["id"].as_str().unwrap());
    let (status, refused) = send(
        world
            .member(Method::POST, &moves, "en")
            .json(&json!({"issueId": open_id, "columnId": column})),
    )
    .await;
    assert_problem(status, &refused, 409, "transition.condition_not_met");
    assert_eq!(refused["conditions"], both);

    // Several tickets: each on its own.
    let (status, report) = send(
        world
            .member(Method::POST, "/api/v1/bulk-actions", "en")
            .json(&json!({
                "selection": {"issueIds": [open_id, ready_id]},
                "action": {"kind": "transition", "statusKey": "in_progress"}
            })),
    )
    .await;
    assert_eq!(status, 200, "{report}");
    let (left, moved) = (&report["items"][0], &report["items"][1]);
    assert_eq!(
        (&left["outcome"], &left["reason"]),
        (&json!("refused"), &json!("transition.condition_not_met"))
    );
    assert_eq!(left["conditions"], both);
    assert_eq!(moved["outcome"], "changed", "{report}");
    assert!(moved.get("conditions").is_none(), "{report}");
    // Read later in the other language.
    let path = format!("/api/v1/bulk-actions/{}", report["id"].as_str().unwrap());
    let (_, later) = send(world.member(Method::GET, &path, "fr")).await;
    assert_eq!(
        later["items"][0]["conditions"][0],
        "le champ « Agreed » est coché"
    );

    // Restricted to a role only: a permission, naming it.
    world
        .start_takes(json!({"roleIds": [world.manager], "groupIds": []}))
        .await;
    let (status, refused) = world.start(&open, "en").await;
    assert_problem(status, &refused, 403, "permission.denied");
    assert_eq!(
        refused["conditions"],
        json!(["you have the role “Project manager”"])
    );
}
