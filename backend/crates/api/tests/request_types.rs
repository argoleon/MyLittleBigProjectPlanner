//! Integration tests of the request types of portals and their public
//! status labels (L13-US02) on real PostgreSQL and Valkey: forms built from
//! the project's fields, required fields kept, order, versions, the project
//! locked, forms following configuration changes, requesters' language,
//! tenant admins only and tenant isolation.

#![allow(clippy::unwrap_used)]

mod common;

use common::{TestApi, json, multi};
use infra::accounts::{AccountType, TenantRole};
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

const PORTALS: &str = "/api/v1/portals";

async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
    json(request.send().await.unwrap()).await
}

/// A request by the tenant admin of `tenant`.
fn admin(api: &TestApi, tenant: &SeedTenant, method: Method, path: &str) -> reqwest::RequestBuilder {
    api.request(method, tenant, path)
}

async fn get(api: &TestApi, tenant: &SeedTenant, path: &str) -> Value {
    let (status, body) = send(admin(api, tenant, Method::GET, path).header("accept-language", "en")).await;
    assert_eq!(status, 200, "{path}: {body}");
    body
}

fn by<'a>(items: &'a Value, key: &str, value: &str) -> &'a Value {
    items
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i[key] == value)
        .unwrap_or_else(|| panic!("no {key} = {value} in {items}"))
}

struct Setup {
    project: String,
    config: String,
    portal: Value,
    /// Item ids of the configuration's types, by key.
    types: Value,
    application: String,
    notes: String,
    reviewers: String,
}

impl Setup {
    fn type_id(&self, key: &str) -> Value {
        by(&self.types, "key", key)["id"].clone()
    }

    fn base(&self) -> String {
        format!("{PORTALS}/{}", self.portal["id"].as_str().unwrap())
    }
}

async fn add_field(api: &TestApi, tenant: &SeedTenant, config: &str, body: &Value) -> String {
    let path = format!("/api/v1/project-configs/{config}/fields");
    let (status, field) = send(admin(api, tenant, Method::POST, &path).json(body)).await;
    assert_eq!(status, 201, "{field}");
    field["id"].as_str().unwrap().to_owned()
}

async fn publish(api: &TestApi, tenant: &SeedTenant, config: &str) {
    let path = format!("/api/v1/project-configs/{config}/publish");
    let (status, published) = send(admin(api, tenant, Method::POST, &path).header("if-match", "*")).await;
    assert_eq!(status, 200, "{published}");
}

/// A project under a "Software" configuration with an Application list
/// required on bugs at creation, a Notes text for every type and a
/// Reviewers user field; and an unpublished portal on it.
async fn setup(api: &TestApi, tenant: &SeedTenant) -> Setup {
    let body = json!({"type": "project", "name": "Support", "key": "SUP"});
    let (status, node) = send(admin(api, tenant, Method::POST, "/api/v1/nodes").json(&body)).await;
    assert_eq!(status, 201, "{node}");
    let project = node["id"].as_str().unwrap().to_owned();
    let body = json!({"nameTranslations": {"en": "Software"}});
    let (status, config) =
        send(admin(api, tenant, Method::POST, "/api/v1/project-configs").json(&body)).await;
    assert_eq!(status, 201, "{config}");
    let config = config["id"].as_str().unwrap().to_owned();
    let types = get(
        api,
        tenant,
        &format!("/api/v1/project-configs/{config}/issue-types"),
    )
    .await["items"]
        .clone();
    let bug = by(&types, "key", "bug")["id"].clone();
    let application = add_field(
        api,
        tenant,
        &config,
        &json!({
            "key": "application",
            "labelTranslations": {"fr": "Application", "en": "Application"},
            "kind": "single_select",
            "options": {"values": [
                {"labelTranslations": {"fr": "Annuaire", "en": "Directory"}},
                {"labelTranslations": {"fr": "Messagerie", "en": "Mail"}},
            ]},
            "issueTypeIds": [by(&types, "key", "story")["id"], bug],
            "rules": [{"issueTypeId": bug, "statusId": null, "mode": "required"}],
        }),
    )
    .await;
    let notes = add_field(
        api,
        tenant,
        &config,
        &json!({"key": "notes", "labelTranslations": {"fr": "Remarques", "en": "Notes"}, "kind": "short_text", "allTypes": true}),
    )
    .await;
    let reviewers = add_field(
        api,
        tenant,
        &config,
        &json!({"key": "reviewers", "labelTranslations": {"en": "Reviewers"}, "kind": "user", "allTypes": true}),
    )
    .await;
    publish(api, tenant, &config).await;
    let path = format!("/api/v1/nodes/{project}/configuration");
    let (status, moved) =
        send(admin(api, tenant, Method::PUT, &path).json(&json!({"configId": config}))).await;
    assert_eq!(status, 200, "{moved}");
    let body = json!({
        "name": "IT support", "slug": "it-support", "projectId": project,
        "visibility": "public", "anonymousEnabled": true
    });
    let (status, portal) = send(admin(api, tenant, Method::POST, PORTALS).json(&body)).await;
    assert_eq!(status, 201, "{portal}");
    Setup {
        project,
        config,
        portal,
        types,
        application,
        notes,
        reviewers,
    }
}

/// A bug report form: summary, the required Application, optional Notes
/// with French labels only.
fn incident(s: &Setup) -> Value {
    json!({
        "nameTranslations": {"fr": "Signaler un incident", "en": "Report an incident"},
        "descriptionTranslations": {"en": "Something does not work."},
        "icon": "report",
        "issueTypeId": s.type_id("bug"),
        "fields": [
            {"builtin": "summary", "required": true, "labelTranslations": {"en": "Subject"}},
            {"fieldId": s.application, "required": true},
            {"fieldId": s.notes, "labelTranslations": {"fr": "Précisions"}, "helpTranslations": {"fr": "Facultatif"}},
            {"builtin": "due_date"}
        ]
    })
}

fn question(s: &Setup) -> Value {
    json!({
        "nameTranslations": {"en": "Ask a question"},
        "icon": "help",
        "issueTypeId": s.type_id("task"),
        "fields": [{"builtin": "summary", "required": true}, {"builtin": "description"}]
    })
}

async fn create(api: &TestApi, tenant: &SeedTenant, s: &Setup, body: &Value) -> Value {
    let path = format!("{}/request-types", s.base());
    let (status, created) = send(admin(api, tenant, Method::POST, &path).json(body)).await;
    assert_eq!(status, 201, "{created}");
    created
}

#[tokio::test]
async fn an_admin_builds_request_types_from_the_project_fields() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let s = setup(&api, a).await;

    // The options: no sub-task or milestone type; for bugs, the built-in
    // fields then Application (required) and Notes, not Reviewers.
    let options = get(&api, a, &format!("{}/request-type-options", s.base())).await;
    let keys: Vec<&str> = options["issueTypes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["label"].as_str().unwrap())
        .collect();
    assert_eq!(keys, vec!["Epic", "Story", "Task", "Bug"]);
    let bug = by(&options["issueTypes"], "id", s.type_id("bug").as_str().unwrap());
    assert_eq!(bug["offerable"], true);
    let offered: Vec<(Value, Value, bool)> = bug["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["builtin"].clone(),
                f["label"].clone(),
                f["requiredByConfiguration"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        offered,
        vec![
            (json!("summary"), json!("Summary"), true),
            (json!("description"), json!("Description"), false),
            (json!("priority"), json!("Priority"), false),
            (json!("due_date"), json!("Due date"), false),
            (Value::Null, json!("Application"), true),
            (Value::Null, json!("Notes"), false),
        ]
    );

    // Created last, with its ETag and address.
    let path = format!("{}/request-types", s.base());
    let res = admin(&api, a, Method::POST, &path)
        .header("accept-language", "en")
        .json(&incident(&s))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 201);
    assert_eq!(res.headers()["etag"], "\"1\"");
    let location = res.headers()["location"].to_str().unwrap().to_owned();
    let created: Value = res.json().await.unwrap();
    assert_eq!(location, format!("{path}/{}", created["id"].as_str().unwrap()));
    assert_eq!(created["name"], "Report an incident");
    assert_eq!(created["availability"], "available");
    assert_eq!(created["issueType"]["label"], "Bug");
    assert_eq!(created["position"], 0);
    let fields = created["fields"].as_array().unwrap();
    assert_eq!(fields.len(), 4);
    assert_eq!(fields[0]["label"], "Subject");
    assert_eq!(fields[1]["fieldId"], s.application.as_str());
    assert_eq!(fields[1]["requiredByConfiguration"], true);
    assert_eq!(fields[1]["kind"], "single_select");
    assert_eq!(
        fields[2]["label"], "Précisions",
        "French only: the tenant's language"
    );
    assert_eq!(fields[2]["dropped"], false);
    let question = create(&api, a, &s, &question(&s)).await;
    assert_eq!(question["position"], 1);

    // The portal counts them, and its project stays.
    let portal = get(&api, a, &s.base()).await;
    assert_eq!(portal["requestTypeCount"], 2);
    let body = json!({"type": "project", "name": "Ops", "key": "OPS"});
    let (_, other) = send(admin(&api, a, Method::POST, "/api/v1/nodes").json(&body)).await;
    let body = json!({"name": "IT support", "slug": "it-support", "projectId": other["id"]});
    let (status, problem) = send(
        admin(&api, a, Method::PUT, &s.base())
            .header("if-match", "*")
            .json(&body),
    )
    .await;
    assert_eq!(status, 409, "{problem}");
    assert_eq!(problem["code"], "portal.project_locked");

    // Read, with ETags; changed with If-Match.
    let one = format!("{path}/{}", created["id"].as_str().unwrap());
    let res = admin(&api, a, Method::GET, &one)
        .header("if-none-match", "\"1\"")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 304);
    let mut changed = incident(&s);
    changed["icon"] = json!("bug_report");
    let (status, _) = send(admin(&api, a, Method::PUT, &one).json(&changed)).await;
    assert_eq!(status, 428);
    let (status, _) = send(
        admin(&api, a, Method::PUT, &one)
            .header("if-match", "\"7\"")
            .json(&changed),
    )
    .await;
    assert_eq!(status, 412);
    let (status, updated) = send(
        admin(&api, a, Method::PUT, &one)
            .header("if-match", "\"1\"")
            .json(&changed),
    )
    .await;
    assert_eq!(status, 200, "{updated}");
    assert_eq!(updated["icon"], "bug_report");
    assert_eq!(updated["version"], 2);
    assert_eq!(updated["position"], 0);

    // Reordered: every one once.
    let order = format!("{path}/order");
    let (status, problem) =
        send(admin(&api, a, Method::PUT, &order).json(&json!({"ids": [question["id"]]}))).await;
    assert_eq!(status, 400, "{problem}");
    assert_eq!(problem["errors"][0]["code"], "not_a_permutation");
    let (status, list) = send(
        admin(&api, a, Method::PUT, &order)
            .header("accept-language", "en")
            .json(&json!({"ids": [question["id"], created["id"]]})),
    )
    .await;
    assert_eq!(status, 200, "{list}");
    let ids: Vec<&Value> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| &i["id"])
        .collect();
    assert_eq!(ids, vec![&question["id"], &created["id"]]);
    assert_eq!(get(&api, a, &path).await, list);

    // Removed; then the project may change.
    for removed in [&question, &updated] {
        let removed_path = format!("{path}/{}", removed["id"].as_str().unwrap());
        let (status, _) = send(admin(&api, a, Method::DELETE, &removed_path).header("if-match", "*")).await;
        assert_eq!(status, 204);
    }
    let (status, _) = send(admin(&api, a, Method::GET, &one)).await;
    assert_eq!(status, 404);
    let (status, moved) = send(
        admin(&api, a, Method::PUT, &s.base())
            .header("if-match", "*")
            .json(&body),
    )
    .await;
    assert_eq!(status, 200, "{moved}");
}

#[tokio::test]
async fn forms_keep_the_fields_the_configuration_requires() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let s = setup(&api, a).await;
    let path = format!("{}/request-types", s.base());
    let errors = |problem: &Value| -> Vec<(String, String)> {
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
    };
    let refused = |field: &str, code: &str| vec![(field.to_owned(), code.to_owned())];

    let mut body = incident(&s);
    body["fields"].as_array_mut().unwrap().remove(1);
    let (status, problem) = send(admin(&api, a, Method::POST, &path).json(&body)).await;
    assert_eq!(status, 400, "{problem}");
    assert_eq!(errors(&problem), refused("fields", "missing_required"));

    let mut body = incident(&s);
    body["fields"][1]["required"] = json!(false);
    let (_, problem) = send(admin(&api, a, Method::POST, &path).json(&body)).await;
    assert_eq!(
        errors(&problem),
        refused("fields[1].required", "required_by_configuration")
    );

    let mut body = incident(&s);
    body["fields"]
        .as_array_mut()
        .unwrap()
        .push(json!({"fieldId": s.reviewers}));
    body["fields"]
        .as_array_mut()
        .unwrap()
        .push(json!({"builtin": "priority", "fieldId": s.notes}));
    body["fields"]
        .as_array_mut()
        .unwrap()
        .push(json!({"builtin": "summary", "required": true}));
    let (_, problem) = send(admin(&api, a, Method::POST, &path).json(&body)).await;
    assert_eq!(errors(&problem), refused("fields[5]", "builtin_or_field_id"));
    body["fields"].as_array_mut().unwrap().remove(5);
    let (_, problem) = send(admin(&api, a, Method::POST, &path).json(&body)).await;
    assert_eq!(
        errors(&problem),
        vec![
            ("fields[4].field".to_owned(), "not_offered".to_owned()),
            ("fields[5]".to_owned(), "duplicate".to_owned()),
        ]
    );

    for (issue_type, code) in [
        (s.type_id("subtask"), "not_allowed"),
        (s.type_id("milestone"), "not_allowed"),
        (json!(infra::id::new_id()), "not_found"),
    ] {
        let mut body = question(&s);
        body["issueTypeId"] = issue_type;
        let (status, problem) = send(admin(&api, a, Method::POST, &path).json(&body)).await;
        assert_eq!(status, 400, "{problem}");
        assert_eq!(errors(&problem), refused("issueTypeId", code));
    }
    // Applications are not for tasks.
    let mut body = question(&s);
    body["fields"]
        .as_array_mut()
        .unwrap()
        .push(json!({"fieldId": s.application}));
    let (_, problem) = send(admin(&api, a, Method::POST, &path).json(&body)).await;
    assert_eq!(errors(&problem), refused("fields[2].field", "not_offered"));

    assert!(get(&api, a, &path).await["items"].as_array().unwrap().is_empty());
}

/// Changes the rules of the field `field` of `s`'s configuration and
/// publishes it.
async fn set_rules(api: &TestApi, tenant: &SeedTenant, s: &Setup, field: &str, body: &Value) {
    let path = format!("/api/v1/project-configs/{}/fields/{field}", s.config);
    let (status, changed) = send(
        admin(api, tenant, Method::PUT, &path)
            .header("if-match", "*")
            .json(body),
    )
    .await;
    assert_eq!(status, 200, "{changed}");
    publish(api, tenant, &s.config).await;
}

#[tokio::test]
async fn requesters_get_the_forms_in_their_language_as_the_configuration_is_now() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let s = setup(&api, a).await;
    create(&api, a, &s, &incident(&s)).await;
    create(&api, a, &s, &question(&s)).await;
    let site = "/api/v1/portal/it-support/request-types";

    // Unpublished: only tenant admins see it.
    let (status, _) = send(api.anonymous(Method::GET, a, site)).await;
    assert_eq!(status, 404);
    let preview = get(&api, a, site).await;
    assert_eq!(preview["items"].as_array().unwrap().len(), 2);
    let (status, _) = send(
        admin(&api, a, Method::PUT, &format!("{}/publication", s.base()))
            .header("if-match", "*")
            .json(&json!({"published": true})),
    )
    .await;
    assert_eq!(status, 200);

    let (status, english) = send(
        api.anonymous(Method::GET, a, site)
            .header("accept-language", "en-GB"),
    )
    .await;
    assert_eq!(status, 200, "{english}");
    let incident = &english["items"][0];
    assert_eq!(incident["name"], "Report an incident");
    assert_eq!(incident["description"], "Something does not work.");
    assert_eq!(incident["icon"], "report");
    let fields = incident["fields"].as_array().unwrap();
    let labels: Vec<&Value> = fields.iter().map(|f| &f["label"]).collect();
    assert_eq!(labels, vec!["Subject", "Application", "Précisions", "Due date"]);
    assert_eq!(fields[0]["builtin"], "summary");
    assert_eq!(fields[0]["required"], true);
    assert_eq!(fields[1]["required"], true);
    assert_eq!(fields[1]["field"]["kind"], "single_select");
    let values: Vec<&Value> = fields[1]["field"]["values"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| &v["label"])
        .collect();
    assert_eq!(values, vec!["Directory", "Mail"]);
    assert_eq!(fields[2]["help"], "Facultatif");
    assert_eq!(fields[2]["required"], false);
    assert_eq!(english["items"][1]["name"], "Ask a question");

    let (_, french) = send(
        api.anonymous(Method::GET, a, site)
            .header("accept-language", "fr"),
    )
    .await;
    let labels: Vec<&Value> = french["items"][0]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| &f["label"])
        .collect();
    assert_eq!(labels, vec!["Subject", "Application", "Précisions", "Échéance"]);
    assert_eq!(french["items"][0]["name"], "Signaler un incident");
    assert_eq!(
        french["items"][1]["name"], "Ask a question",
        "English only: the only label"
    );

    // Notes now required at creation on bugs: required on the form.
    let bug = s.type_id("bug");
    set_rules(
        &api,
        a,
        &s,
        &s.notes,
        &json!({
            "labelTranslations": {"fr": "Remarques", "en": "Notes"}, "allTypes": true,
            "rules": [{"issueTypeId": bug, "statusId": null, "mode": "required"}]
        }),
    )
    .await;
    let (_, now) = send(api.anonymous(Method::GET, a, site)).await;
    assert_eq!(now["items"][0]["fields"][2]["required"], true);

    // Notes then hidden at creation on bugs: left out of the form, and
    // flagged to admins.
    set_rules(
        &api,
        a,
        &s,
        &s.notes,
        &json!({
            "labelTranslations": {"fr": "Remarques", "en": "Notes"}, "allTypes": true,
            "rules": [{"issueTypeId": bug, "statusId": null, "mode": "hidden"}]
        }),
    )
    .await;
    let (_, now) = send(api.anonymous(Method::GET, a, site)).await;
    let kept: Vec<&Value> = now["items"][0]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| &f["label"])
        .collect();
    assert_eq!(kept, vec!["Subject", "Application", "Échéance"]);
    let admin_view = get(&api, a, &format!("{}/request-types", s.base())).await;
    assert_eq!(admin_view["items"][0]["fields"][2]["dropped"], true);
    assert_eq!(admin_view["items"][0]["availability"], "available");

    // Reviewers now required on bugs: a portal cannot offer it, the request
    // type is hidden from requesters.
    set_rules(
        &api,
        a,
        &s,
        &s.reviewers,
        &json!({
            "labelTranslations": {"en": "Reviewers"}, "allTypes": true,
            "rules": [{"issueTypeId": bug, "statusId": null, "mode": "required"}]
        }),
    )
    .await;
    let (_, now) = send(api.anonymous(Method::GET, a, site)).await;
    let names: Vec<&Value> = now["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| &i["name"])
        .collect();
    assert_eq!(names, vec!["Ask a question"]);
    let admin_view = get(&api, a, &format!("{}/request-types", s.base())).await;
    assert_eq!(
        admin_view["items"][0]["availability"],
        "required_field_not_offerable"
    );
    let options = get(&api, a, &format!("{}/request-type-options", s.base())).await;
    let bug_option = by(&options["issueTypes"], "id", bug.as_str().unwrap());
    assert_eq!(bug_option["offerable"], false);
}

#[tokio::test]
async fn requesters_see_public_status_labels() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let s = setup(&api, a).await;
    let path = format!("{}/status-labels", s.base());
    assert!(
        get(&api, a, &path).await["items"].as_array().unwrap().is_empty(),
        "no request types, no statuses"
    );

    create(&api, a, &s, &question(&s)).await;
    let list = get(&api, a, &path).await;
    let rows: Vec<(String, String, String)> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["status"].as_str().unwrap().to_owned(),
                i["category"].as_str().unwrap().to_owned(),
                i["label"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    // The default workflow's portal labels.
    assert_eq!(
        rows,
        vec![
            ("To do".to_owned(), "todo".to_owned(), "Received".to_owned()),
            (
                "In progress".to_owned(),
                "in_progress".to_owned(),
                "Being processed".to_owned()
            ),
            (
                "In review".to_owned(),
                "in_progress".to_owned(),
                "Being processed".to_owned()
            ),
            ("Done".to_owned(), "done".to_owned(), "Resolved".to_owned()),
            ("Cancelled".to_owned(), "done".to_owned(), "Closed".to_owned()),
        ]
    );
    let review = by(&list["items"], "status", "In review")["statusId"].clone();
    let done = by(&list["items"], "status", "Done")["statusId"].clone();

    let body = json!({"labels": [
        {"statusId": review, "labelTranslations": {"fr": "Vérification", "en": "Being checked"}},
        {"statusId": done, "labelTranslations": {"en": "  "}}
    ]});
    let (status, set) = send(
        admin(&api, a, Method::PUT, &path)
            .header("accept-language", "en")
            .json(&body),
    )
    .await;
    assert_eq!(status, 200, "{set}");
    let review_row = by(&set["items"], "statusId", review.as_str().unwrap());
    assert_eq!(review_row["label"], "Being checked");
    assert_eq!(review_row["configurationLabel"], "Being processed");
    assert_eq!(
        review_row["labelTranslations"],
        json!({"fr": "Vérification", "en": "Being checked"})
    );
    assert_eq!(
        by(&set["items"], "statusId", done.as_str().unwrap())["label"],
        "Resolved"
    );
    assert_eq!(get(&api, a, &path).await, set);

    for (labels, field, code) in [
        (
            json!([{"statusId": infra::id::new_id()}]),
            "labels[0].statusId",
            "not_found",
        ),
        (
            json!([{"statusId": review}, {"statusId": review}]),
            "labels[1].statusId",
            "duplicate",
        ),
        (
            json!([{"statusId": review, "labelTranslations": {"en": "x".repeat(61)}}]),
            "labels[0].labelTranslations.en",
            "too_long",
        ),
    ] {
        let (status, problem) =
            send(admin(&api, a, Method::PUT, &path).json(&json!({"labels": labels}))).await;
        assert_eq!(status, 400, "{problem}");
        assert_eq!(problem["errors"][0]["field"], field);
        assert_eq!(problem["errors"][0]["code"], code);
    }

    // Without any label: the configuration's are used again.
    let (status, cleared) = send(admin(&api, a, Method::PUT, &path).json(&json!({"labels": []}))).await;
    assert_eq!(status, 200);
    assert!(
        cleared["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["labelTranslations"] == json!({}))
    );
}

#[tokio::test]
async fn only_tenant_admins_of_the_tenant_manage_request_types() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let s = setup(&api, a).await;
    let created = create(&api, a, &s, &question(&s)).await;
    let one = format!("{}/request-types/{}", s.base(), created["id"].as_str().unwrap());
    let paths = [
        (Method::GET, format!("{}/request-types", s.base())),
        (Method::GET, format!("{}/request-type-options", s.base())),
        (Method::GET, format!("{}/status-labels", s.base())),
        (Method::GET, one.clone()),
        (Method::DELETE, one.clone()),
    ];

    for account_type in [AccountType::Internal, AccountType::External] {
        let account = db
            .add_member_with(a, TenantRole::Member, account_type)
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
        .create(account, a.id)
        .await
        .unwrap();
        for (method, path) in &paths {
            let (status, problem) = send(
                api.anonymous(method.clone(), a, path)
                    .header("cookie", format!("mlbpp_session={}", opened.token))
                    .header("x-csrf-token", &opened.session.csrf_token)
                    .header("if-match", "*"),
            )
            .await;
            assert_eq!(status, 403, "{account_type:?} {method} {path}: {problem}");
        }
    }

    // Another tenant's admin finds nothing.
    for (method, path) in &paths {
        let (status, _) = send(admin(&api, b, method.clone(), path).header("if-match", "*")).await;
        assert_eq!(status, 404, "{method} {path}");
    }
    let (status, _) =
        send(admin(&api, b, Method::POST, &format!("{}/request-types", s.base())).json(&question(&s))).await;
    assert_eq!(status, 404);
    let (status, _) = send(api.anonymous(Method::GET, b, "/api/v1/portal/it-support/request-types")).await;
    assert_eq!(status, 404);
    // Still there in its tenant.
    assert_eq!(get(&api, a, &one).await["id"], created["id"]);
    let _ = (&s.project, &s.portal);
}
