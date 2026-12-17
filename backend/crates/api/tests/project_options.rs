//! Integration tests of the options of a project (L16-US02) on real
//! PostgreSQL and Valkey: the types, statuses, transitions and fields of
//! its published configuration, for whoever sees the project; which
//! transitions the member may run; confidential and archived projects,
//! tenant isolation.

#![allow(clippy::unwrap_used)]

mod common;

use common::{TestApi, json, multi};
use infra::accounts::TenantRole;
use infra::uuid::Uuid;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

const OPTIONS: &str = "/api/v1/projects/PLAT/options";

type Session = (String, String);

async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
    json(request.send().await.unwrap()).await
}

fn admin(api: &TestApi, tenant: &SeedTenant, method: Method, path: &str) -> reqwest::RequestBuilder {
    api.request(method, tenant, path).header("accept-language", "en")
}

async fn created(request: reqwest::RequestBuilder) -> Value {
    let (status, body) = send(request).await;
    assert!(status == 200 || status == 201, "{status}: {body}");
    body
}

async fn member(db: &TestDb, api: &TestApi, tenant: &SeedTenant) -> (Uuid, Session) {
    let account_id = db.add_member(tenant, TenantRole::Member).await.account_id;
    let settings = common::session_settings();
    let opened = infra::sessions::SessionStore::new(
        api.valkey.clone(),
        api.key_prefix.clone(),
        infra::sessions::SessionLifetime {
            idle: settings.idle,
            max_age: settings.max_age,
        },
    )
    .create(account_id, tenant.id)
    .await
    .unwrap();
    (account_id, (opened.token, opened.session.csrf_token))
}

async fn options_of(api: &TestApi, tenant: &SeedTenant, session: &Session) -> (u16, Value) {
    send(
        api.anonymous(Method::GET, tenant, OPTIONS)
            .header("accept-language", "en")
            .header("cookie", format!("mlbpp_session={}", session.0)),
    )
    .await
}

async fn role(db: &TestDb, tenant: &SeedTenant, label: &str) -> Uuid {
    infra::sqlx::query_scalar("SELECT id FROM role WHERE tenant_id = $1 AND label ->> 'en' = $2")
        .bind(tenant.id)
        .bind(label)
        .fetch_one(&db.owner_pool)
        .await
        .unwrap()
}

async fn grant(db: &TestDb, api: &TestApi, tenant: &SeedTenant, node: &str, label: &str, account: Uuid) {
    let role = role(db, tenant, label).await;
    let path = format!("/api/v1/nodes/{node}/grants");
    created(admin(api, tenant, Method::POST, &path).json(&json!({"roleId": role, "accountId": account})))
        .await;
}

async fn project(api: &TestApi, tenant: &SeedTenant) -> String {
    let body = json!({"type": "project", "name": "Identity platform", "key": "PLAT"});
    created(admin(api, tenant, Method::POST, "/api/v1/nodes").json(&body)).await["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn by<'a>(items: &'a Value, field: &str, value: &str) -> &'a Value {
    items
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item[field] == value)
        .unwrap_or_else(|| panic!("no {field} {value} in {items}"))
}

/// The names of the transitions the member may run.
fn runnable(options: &Value) -> Vec<&str> {
    options["workflows"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|w| w["transitions"].as_array().unwrap())
        .filter(|t| t["allowed"] == true)
        .map(|t| t["name"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn whoever_sees_a_project_reads_its_types_statuses_transitions_and_fields() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let plat = project(&api, t).await;

    // A configuration of its own: an "Application" list on stories, one of
    // its values deactivated, required at creation; Validate for project
    // managers only.
    let config = created(
        admin(&api, t, Method::POST, "/api/v1/project-configs")
            .json(&json!({"nameTranslations": {"en": "Software"}})),
    )
    .await;
    let base = format!("/api/v1/project-configs/{}", config["id"].as_str().unwrap());
    let types = created(admin(&api, t, Method::GET, &format!("{base}/issue-types"))).await["items"].clone();
    let story = by(&types, "key", "story")["id"].clone();
    let field = created(
        admin(&api, t, Method::POST, &format!("{base}/fields")).json(&json!({
            "key": "application",
            "labelTranslations": {"en": "Application", "fr": "Application métier"},
            "kind": "single_select",
            "options": {"values": [
                {"labelTranslations": {"en": "Directory"}},
                {"labelTranslations": {"en": "Mainframe"}, "active": false},
            ]},
            "issueTypeIds": [story],
            "rules": [{"issueTypeId": story, "statusId": null, "mode": "required"}],
        })),
    )
    .await;
    let workflows = created(admin(&api, t, Method::GET, &format!("{base}/workflows"))).await["items"].clone();
    let validate = by(&workflows[0]["transitions"], "name", "Validate").clone();
    let manager = role(&db, t, "Project manager").await;
    created(
        admin(
            &api,
            t,
            Method::PUT,
            &format!("{base}/workflow-transitions/{}", validate["id"].as_str().unwrap()),
        )
        .header("if-match", "*")
        .json(&json!({
            "nameTranslations": validate["nameTranslations"],
            "fromId": validate["fromId"],
            "toId": validate["toId"],
            "rules": {"conditions": {"roleIds": [manager], "groupIds": []}, "validators": [],
                      "postFunctions": [], "screenId": null},
        })),
    )
    .await;
    let path = format!("/api/v1/nodes/{plat}/configuration");
    created(admin(&api, t, Method::POST, &format!("{base}/publish")).header("if-match", "*")).await;
    created(admin(&api, t, Method::PUT, &path).json(&json!({"configId": config["id"]}))).await;

    // A reader may not create tickets nor read the configuration itself,
    // and still learns what the tickets can be.
    let (reader, reading) = member(&db, &api, t).await;
    grant(&db, &api, t, &plat, "Reader", reader).await;
    let (status, options) = options_of(&api, t, &reading).await;
    assert_eq!(status, 200, "{options}");
    assert_eq!(options["project"]["key"], "PLAT");
    assert_eq!(by(&options["types"], "key", "story")["id"], story);
    let workflow = &options["workflows"][0];
    assert!(workflow["typeIds"].as_array().unwrap().contains(&story));
    let statuses: Vec<(&str, &str, bool)> = workflow["statuses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["status"]["key"].as_str().unwrap(),
                s["status"]["category"].as_str().unwrap(),
                s["isInitial"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(statuses[0], ("todo", "todo", true), "{statuses:?}");
    assert!(
        statuses.contains(&("in_progress", "in_progress", false)),
        "{statuses:?}"
    );
    assert!(statuses.contains(&("done", "done", false)), "{statuses:?}");
    let shown = by(&workflow["transitions"], "name", "Validate");
    assert_eq!(shown["toStatusId"], validate["toId"]);
    assert_eq!(shown["fromStatusId"], validate["fromId"]);
    assert_eq!(
        by(&workflow["transitions"], "name", "Cancel")["fromStatusId"],
        Value::Null
    );
    let application = by(&options["fields"], "key", "application");
    assert_eq!(application["fieldId"], field["id"]);
    assert_eq!(application["label"], "Application");
    assert_eq!(
        (&application["allTypes"], &application["typeIds"]),
        (&json!(false), &json!([story]))
    );
    assert_eq!(application["rules"][0]["mode"], "required");
    assert_eq!(application["rules"][0]["statusId"], Value::Null);
    let values: Vec<&str> = application["values"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["label"].as_str().unwrap())
        .collect();
    assert_eq!(values, ["Directory"]);
    assert_eq!(by(&options["fields"], "key", "story_points")["kind"], "number");

    // Which transitions each may run: none without `edit`, those whose
    // condition they meet with it.
    assert_eq!(runnable(&options), Vec::<&str>::new());
    let (contributor, contributing) = member(&db, &api, t).await;
    grant(&db, &api, t, &plat, "Contributor", contributor).await;
    let (_, options) = options_of(&api, t, &contributing).await;
    assert!(runnable(&options).contains(&"Start"), "{options}");
    assert!(!runnable(&options).contains(&"Validate"), "{options}");
    let (lead, leading) = member(&db, &api, t).await;
    grant(&db, &api, t, &plat, "Project manager", lead).await;
    let (_, options) = options_of(&api, t, &leading).await;
    assert!(runnable(&options).contains(&"Validate"), "{options}");
    let options = created(admin(&api, t, Method::GET, OPTIONS)).await;
    assert!(runnable(&options).contains(&"Validate"), "{options}");

    // In the language asked.
    let french = created(
        api.request(Method::GET, t, OPTIONS)
            .header("accept-language", "fr"),
    )
    .await;
    assert_eq!(
        by(&french["fields"], "key", "application")["label"],
        "Application métier"
    );
}

#[tokio::test]
async fn a_project_the_member_does_not_see_has_no_options() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    project(&api, t).await;

    let (_, stranger) = member(&db, &api, t).await;
    let (status, problem) = options_of(&api, t, &stranger).await;
    assert_eq!(
        (status, &problem["code"]),
        (404, &json!("not_found")),
        "{problem}"
    );
    // Another tenant has no such project.
    let (status, problem) = send(admin(&api, &db.tenant_b, Method::GET, OPTIONS)).await;
    assert_eq!(
        (status, &problem["code"]),
        (404, &json!("not_found")),
        "{problem}"
    );
    let (status, problem) = send(api.anonymous(Method::GET, t, OPTIONS)).await;
    assert_eq!(
        (status, &problem["code"]),
        (401, &json!("unauthenticated")),
        "{problem}"
    );
}

#[tokio::test]
async fn a_confidential_project_gives_its_options_to_its_own_members_only() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let body = json!({"type": "portfolio", "name": "Digital", "key": "DIG"});
    let portfolio = created(admin(&api, t, Method::POST, "/api/v1/nodes").json(&body)).await;
    let portfolio = portfolio["id"].as_str().unwrap();
    let plat = project(&api, t).await;
    let path = format!("/api/v1/nodes/{plat}/parents/{portfolio}");
    created(admin(&api, t, Method::PUT, &path).json(&json!({}))).await;

    // Two members of the portfolio, who inherit their role on the project,
    // and one of the project itself.
    let (reader, reading) = member(&db, &api, t).await;
    grant(&db, &api, t, portfolio, "Reader", reader).await;
    let (manager, managing) = member(&db, &api, t).await;
    grant(&db, &api, t, portfolio, "Node admin", manager).await;
    let (direct, inside) = member(&db, &api, t).await;
    grant(&db, &api, t, &plat, "Reader", direct).await;
    for session in [&reading, &managing, &inside] {
        let (status, options) = options_of(&api, t, session).await;
        assert_eq!(status, 200, "{options}");
    }

    // Once confidential, it does not exist for those above it, even those
    // who administer the portfolio.
    let path = format!("/api/v1/nodes/{plat}/confidentiality");
    created(
        admin(&api, t, Method::PUT, &path)
            .header("if-match", "*")
            .json(&json!({"confidential": true})),
    )
    .await;
    for session in [&reading, &managing] {
        let (status, problem) = options_of(&api, t, session).await;
        assert_eq!(
            (status, &problem["code"]),
            (404, &json!("not_found")),
            "{problem}"
        );
        assert!(!problem.to_string().contains("Identity platform"), "{problem}");
    }
    let (status, options) = options_of(&api, t, &inside).await;
    assert_eq!(status, 200, "{options}");
}

#[tokio::test]
async fn nothing_moves_in_an_archived_project() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let t = &db.tenant_a;
    let plat = project(&api, t).await;
    let options = created(admin(&api, t, Method::GET, OPTIONS)).await;
    assert!(!runnable(&options).is_empty(), "{options}");

    let path = format!("/api/v1/nodes/{plat}/archiving");
    created(
        admin(&api, t, Method::PUT, &path)
            .header("if-match", "*")
            .json(&json!({"archived": true})),
    )
    .await;
    let options = created(admin(&api, t, Method::GET, OPTIONS)).await;
    assert_eq!(runnable(&options), Vec::<&str>::new());
}
