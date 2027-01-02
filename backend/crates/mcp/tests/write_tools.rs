//! Integration tests (L16-US04): an AI assistant creates, changes, moves
//! through their workflow and comments tickets, through a real API on
//! PostgreSQL (RLS) and Valkey: what the API refuses and why, a version
//! changed meanwhile, scopes, tenants, the history, and a tool list without
//! deletion or administration.

#![allow(clippy::unwrap_used)]

mod support;

use reqwest::Method;
use serde_json::{Value, json};
use support::{TestApi, TestMcp, admin_json, mcp_token, member_token, multi, start, start_mcp};
use testkit::{SeedTenant, TestDb};

const WRITE: &str = "tickets:read tickets:write";

/// The item of `list` whose `field` is `value`.
fn by<'a>(list: &'a Value, field: &str, value: &str) -> &'a Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|item| item[field] == value)
        .unwrap_or_else(|| panic!("no {field} {value} in {list}"))
}

/// The project PLAT, with its own configuration: the field `application`
/// (Directory or Mail) required to create a story, and the transition
/// Cancel for project managers only. Its id.
async fn project(db: &TestDb, api: &TestApi, t: &SeedTenant) -> String {
    let body = json!({"type": "project", "name": "Identity platform", "key": "PLAT"});
    let project = admin_json(api, t, Method::POST, "/api/v1/nodes", body).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let body = json!({"nameTranslations": {"en": "Software"}});
    let config = admin_json(api, t, Method::POST, "/api/v1/project-configs", body).await;
    let base = format!("/api/v1/project-configs/{}", config["id"].as_str().unwrap());
    let types = admin_json(api, t, Method::GET, &format!("{base}/issue-types"), Value::Null).await;
    let story = by(&types["items"], "key", "story")["id"].clone();
    let body = json!({
        "key": "application",
        "labelTranslations": {"en": "Application"},
        "kind": "single_select",
        "options": {"values": [{"labelTranslations": {"en": "Directory"}}, {"labelTranslations": {"en": "Mail"}}]},
        "issueTypeIds": [story],
        "rules": [{"issueTypeId": story, "statusId": null, "mode": "required"}],
    });
    admin_json(api, t, Method::POST, &format!("{base}/fields"), body).await;
    let manager: infra::uuid::Uuid = infra::sqlx::query_scalar(
        "SELECT id FROM role WHERE tenant_id = $1 AND label ->> 'en' = 'Project manager'",
    )
    .bind(t.id)
    .fetch_one(&db.owner_pool)
    .await
    .unwrap();
    let workflows = admin_json(api, t, Method::GET, &format!("{base}/workflows"), Value::Null).await;
    let cancel = by(&workflows["items"][0]["transitions"], "name", "Cancel").clone();
    let body = json!({
        "nameTranslations": cancel["nameTranslations"],
        "fromId": cancel["fromId"],
        "toId": cancel["toId"],
        "rules": {"conditions": {"roleIds": [manager], "groupIds": []}, "validators": [], "postFunctions": [], "screenId": null},
    });
    let path = format!("{base}/workflow-transitions/{}", cancel["id"].as_str().unwrap());
    admin_json(api, t, Method::PUT, &path, body).await;
    admin_json(api, t, Method::POST, &format!("{base}/publish"), json!({})).await;
    let path = format!("/api/v1/nodes/{project}/configuration");
    admin_json(api, t, Method::PUT, &path, json!({"configId": config["id"]})).await;
    project
}

/// A story of PLAT created by the admin through the API: its key.
async fn story(api: &TestApi, t: &SeedTenant, summary: &str) -> String {
    let path = "/api/v1/projects/PLAT/options";
    let options = admin_json(api, t, Method::GET, path, Value::Null).await;
    let story = by(&options["types"], "key", "story");
    let application = by(&options["fields"], "key", "application");
    let body = json!({
        "typeId": story["id"],
        "summary": summary,
        "fields": {application["fieldId"].as_str().unwrap(): application["values"][0]["id"]},
    });
    admin_json(api, t, Method::POST, "/api/v1/projects/PLAT/issues", body).await["key"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The answer of the tool `name`; a panic when it fails.
async fn done(mcp: &TestMcp, t: &SeedTenant, token: &str, name: &str, arguments: Value) -> Value {
    let (failed, answer) = mcp.tool(t, token, name, arguments.clone()).await;
    assert!(!failed, "{name} {arguments}: {answer}");
    answer
}

/// The error of the tool `name`; a panic when it succeeds.
async fn refused(mcp: &TestMcp, t: &SeedTenant, token: &str, name: &str, arguments: Value) -> Value {
    let (failed, error) = mcp.tool(t, token, name, arguments.clone()).await;
    assert!(failed, "{name} {arguments}: {error}");
    error
}

/// The ticket `key` as the admin reads it through the API.
async fn ticket(api: &TestApi, t: &SeedTenant, key: &str) -> Value {
    admin_json(api, t, Method::GET, &format!("/api/v1/issues/{key}"), Value::Null).await
}

/// Where the last change of the ticket `key` came from.
async fn last_origin(api: &TestApi, t: &SeedTenant, key: &str) -> (Value, Value) {
    let path = format!("/api/v1/issues/{key}/activity");
    let activity = admin_json(api, t, Method::GET, &path, Value::Null).await;
    let last = &activity["items"][0];
    (last["action"].clone(), last["origin"].clone())
}

fn field<'a>(ticket: &'a Value, key: &str) -> &'a Value {
    by(&ticket["fields"], "key", key)
}

#[tokio::test]
async fn a_ticket_is_created_in_its_first_status_as_made_through_mcp() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let plat = project(&db, &api, t).await;
    let writer = member_token(&db, &api, t, &plat, "Contributor", WRITE).await;

    // A required field missing: the API's answer, the field by its key.
    let base = json!({"project": "plat", "type": "story", "summary": "Migrate to OIDC"});
    let error = refused(&mcp, t, &writer.access, "create_ticket", base.clone()).await;
    assert_eq!(error["code"], "validation_failed", "{error}");
    assert_eq!(
        error["errors"],
        json!([{"field": "fields.application", "code": "required"}])
    );
    // A type or a value that is not there: what there is.
    let mut wrong = base.clone();
    wrong["type"] = json!("feature");
    let error = refused(&mcp, t, &writer.access, "create_ticket", wrong).await;
    assert_eq!(error["code"], "invalid_arguments");
    assert!(
        error["detail"]
            .as_str()
            .unwrap()
            .starts_with("no type `feature` in PLAT; there are: "),
        "{error}"
    );

    let mut arguments = base.clone();
    arguments["description"] = json!("Replace the local accounts.\n\nKeep LDAP until March.");
    arguments["assignee"] = json!("me");
    arguments["priority"] = json!("High");
    arguments["due"] = json!("2099-01-15");
    arguments["fields"] = json!({"application": "mail", "story_points": 3});
    let created = done(&mcp, t, &writer.access, "create_ticket", arguments).await;
    let found = ticket(&api, t, "PLAT-1").await;
    let me = found["assignee"]["name"].clone();
    assert!(me.is_string(), "{found}");
    assert_eq!(found["assignee"], found["reporter"], "assigned to the writer");
    assert_eq!(
        created,
        json!({
            "key": "PLAT-1", "summary": "Migrate to OIDC", "type": "story", "status": "todo",
            "status_category": "todo", "priority": "high", "assignee": me, "due": "2099-01-15",
            "version": 1,
        })
    );
    assert_eq!(field(&found, "application")["display"], "Mail", "{found}");
    assert_eq!(field(&found, "story_points")["value"], 3);
    assert_eq!(
        found["description"]["content"].as_array().unwrap().len(),
        2,
        "{found}"
    );
    assert_eq!(
        last_origin(&api, t, "PLAT-1").await,
        (json!("created"), json!("mcp"))
    );

    // A sub-task under it, by the key of its parent.
    let subtask = json!({"project": "PLAT", "type": "subtask", "summary": "Inventory the accounts", "parent": "PLAT-1"});
    let created = done(&mcp, t, &writer.access, "create_ticket", subtask).await;
    assert_eq!(
        (&created["key"], &created["parent"]),
        (&json!("PLAT-2"), &json!("PLAT-1"))
    );

    // Without the scope, or in another tenant: nothing.
    let reader = member_token(&db, &api, t, &plat, "Contributor", "tickets:read").await;
    let mut again = base.clone();
    again["fields"] = json!({"application": "Directory"});
    let error = refused(&mcp, t, &reader.access, "create_ticket", again.clone()).await;
    assert_eq!(error["code"], "insufficient_scope", "{error}");
    let b = &db.tenant_b;
    let other = mcp_token(&api, b, WRITE).await;
    let error = refused(&mcp, b, &other.access, "create_ticket", again).await;
    assert_eq!(error["code"], "not_found", "{error}");
    let search = json!({"query": "project = PLAT"});
    let found = admin_json(&api, t, Method::POST, "/api/v1/search", search).await;
    assert_eq!(found["total"], 2, "{found}");
}

#[tokio::test]
async fn a_value_of_a_long_list_fed_by_a_source_is_searched() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    project(&db, &api, t).await;
    let source = json!({"name": "Sites", "kind": "csv", "keyField": "code", "labelField": "name"});
    let source = admin_json(&api, t, Method::POST, "/api/v1/external-sources", source).await["id"].clone();
    let lines: Vec<String> = (1..=120).map(|i| format!("S{i:03},Site {i:03}")).collect();
    let file = format!("/api/v1/external-sources/{}/file", source.as_str().unwrap());
    let content = json!({"content": format!("code,name\n{}", lines.join("\n"))});
    admin_json(&api, t, Method::PUT, &file, content).await;
    let configs = admin_json(&api, t, Method::GET, "/api/v1/project-configs", Value::Null).await;
    let config = by(&configs["items"], "name", "Software")["id"].clone();
    let base = format!("/api/v1/project-configs/{}", config.as_str().unwrap());
    let body = json!({"key": "site", "labelTranslations": {"en": "Site"}, "kind": "single_select",
                      "options": {"sourceId": source}, "allTypes": true});
    admin_json(&api, t, Method::POST, &format!("{base}/fields"), body).await;
    admin_json(&api, t, Method::POST, &format!("{base}/publish"), json!({})).await;
    let granted = mcp_token(&api, t, WRITE).await;

    let listed = json!({"project": "PLAT", "field": "site"});
    let listed = done(&mcp, t, &granted.access, "list_options", listed).await;
    let site = by(&listed["fields"], "key", "site");
    assert_eq!(site["searchable"], true);
    assert_eq!(site["values"].as_array().unwrap().len(), 50);
    let found = json!({"project": "PLAT", "field": "site", "value": "site 12"});
    let found = done(&mcp, t, &granted.access, "list_options", found).await;
    let values = &by(&found["fields"], "key", "site")["values"];
    assert_eq!(values.as_array().unwrap().len(), 1, "{values}");
    assert_eq!(values[0]["label"], "Site 120");

    let create = |site: &str| {
        json!({"project": "PLAT", "type": "story", "summary": "Visit",
               "fields": {"application": "Mail", "site": site}})
    };
    let created = done(&mcp, t, &granted.access, "create_ticket", create("site 120")).await;
    let key = created["key"].as_str().unwrap();
    assert_eq!(field(&ticket(&api, t, key).await, "site")["display"], "Site 120");
    let error = refused(&mcp, t, &granted.access, "create_ticket", create("Site 999")).await;
    assert!(
        error["detail"].as_str().unwrap().contains("no value `Site 999`"),
        "{error}"
    );
}

#[tokio::test]
async fn a_change_is_refused_when_the_ticket_changed_meanwhile() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let plat = project(&db, &api, t).await;
    let key = story(&api, t, "Migrate to OIDC").await;
    let writer = member_token(&db, &api, t, &plat, "Contributor", WRITE).await;

    let read = done(&mcp, t, &writer.access, "get_ticket", json!({"key": key})).await;
    assert_eq!(read["version"], 1);
    // Someone else changes it.
    let path = format!("/api/v1/issues/{key}");
    admin_json(
        &api,
        t,
        Method::PATCH,
        &path,
        json!({"summary": "Migrate to SAML"}),
    )
    .await;

    let change = json!({"key": key, "version": 1, "summary": "Migrate to OIDC and SCIM"});
    let error = refused(&mcp, t, &writer.access, "update_ticket", change).await;
    assert_eq!(error["code"], "conflict", "{error}");
    assert!(
        error["detail"]
            .as_str()
            .unwrap()
            .starts_with("the ticket changed since version 1: nothing was written"),
        "{error}"
    );
    assert_eq!(ticket(&api, t, &key).await["summary"], "Migrate to SAML");

    // With the version read again.
    let change = json!({
        "key": key, "version": 2, "summary": "Migrate to OIDC and SCIM", "assignee": "me",
        "start": "2099-01-04", "due": "2099-01-15", "fields": {"story_points": 5, "application": "Mail"},
    });
    let updated = done(&mcp, t, &writer.access, "update_ticket", change).await;
    let found = ticket(&api, t, &key).await;
    assert_eq!(
        (&updated["summary"], &updated["assignee"], &updated["version"]),
        (
            &json!("Migrate to OIDC and SCIM"),
            &found["assignee"]["name"],
            &json!(3)
        )
    );
    assert!(found["assignee"]["name"].is_string(), "{found}");
    assert_eq!(field(&found, "story_points")["value"], 5);
    assert_eq!(field(&found, "application")["display"], "Mail");
    assert_eq!(last_origin(&api, t, &key).await.1, "mcp");

    // `null` empties; what is not given stays.
    let change =
        json!({"key": key, "version": 3, "assignee": null, "start": null, "fields": {"story_points": null}});
    let updated = done(&mcp, t, &writer.access, "update_ticket", change).await;
    assert_eq!(updated.get("assignee"), None, "{updated}");
    assert_eq!(updated["due"], "2099-01-15");
    let emptied = ticket(&api, t, &key).await;
    let keys: Vec<&Value> = emptied["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| &f["key"])
        .collect();
    assert_eq!(keys, [&json!("application")], "an empty field is not listed");

    // What the API refuses, named as the tool names it.
    let change = json!({"key": key, "version": 4, "due": "2098-12-31", "start": "2099-01-04"});
    let error = refused(&mcp, t, &writer.access, "update_ticket", change).await;
    assert_eq!(error["code"], "validation_failed", "{error}");
    assert_eq!(error["errors"][0]["field"], "due", "{error}");
    let error = refused(
        &mcp,
        t,
        &writer.access,
        "update_ticket",
        json!({"key": key, "version": 4}),
    )
    .await;
    assert_eq!(error["detail"], "nothing to change");
    // Read only: refused.
    let reader = member_token(&db, &api, t, &plat, "Reader", WRITE).await;
    let change = json!({"key": key, "version": 4, "summary": "Mine"});
    let error = refused(&mcp, t, &reader.access, "update_ticket", change).await;
    assert_eq!(error["code"], "permission.denied", "{error}");
}

#[tokio::test]
async fn a_transition_runs_through_the_workflow_or_is_refused_with_the_reason() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let plat = project(&db, &api, t).await;
    let key = story(&api, t, "Migrate to OIDC").await;
    let writer = member_token(&db, &api, t, &plat, "Contributor", WRITE).await;
    let run = async |arguments: Value| mcp.tool(t, &writer.access, "transition_ticket", arguments).await;

    let (failed, moved) = run(json!({"key": key, "to": "in_progress", "version": 1})).await;
    assert!(!failed, "{moved}");
    assert_eq!(
        (&moved["status"], &moved["version"]),
        (&json!("in_progress"), &json!(2))
    );
    assert_eq!(last_origin(&api, t, &key).await.1, "mcp");

    // Done is reached from In review only: the API says so.
    let (failed, error) = run(json!({"key": key, "to": "done"})).await;
    assert!(failed);
    assert_eq!(error["code"], "validation_failed", "{error}");
    assert_eq!(
        error["errors"],
        json!([{"field": "transition", "code": "not_found"}])
    );
    let available: Vec<&Value> = error["available"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| &t["to"])
        .collect();
    assert_eq!(available, [&json!("in_review")], "{error}");
    // Cancel is for project managers.
    let (failed, error) = run(json!({"key": key, "to": "cancelled"})).await;
    assert!(failed);
    assert_eq!(
        (&error["code"], &error["detail"]),
        (
            &json!("permission.denied"),
            &json!("the transition is restricted")
        )
    );
    // And says for whom it is.
    assert_eq!(error["conditions"].as_array().unwrap().len(), 1, "{error}");
    // Nothing of the workflow leads there.
    let (failed, error) = run(json!({"key": key, "to": "archived"})).await;
    assert!(failed);
    assert_eq!(
        error["detail"],
        "no transition of the workflow of this ticket leads from `in_progress` to `archived`"
    );
    // Moved meanwhile.
    let (failed, error) = run(json!({"key": key, "to": "in_review", "version": 1})).await;
    assert!(failed);
    assert_eq!(error["code"], "conflict", "{error}");
    assert_eq!(ticket(&api, t, &key).await["status"]["key"], "in_progress");

    // A project manager may cancel it.
    let manager = member_token(&db, &api, t, &plat, "Project manager", WRITE).await;
    let cancelled = done(
        &mcp,
        t,
        &manager.access,
        "transition_ticket",
        json!({"key": key, "to": "cancelled"}),
    )
    .await;
    assert_eq!(cancelled["status_category"], "done");
}

#[tokio::test]
async fn a_condition_the_ticket_does_not_meet_is_named() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let plat = project(&db, &api, t).await;
    let key = story(&api, t, "Migrate to OIDC").await;
    let writer = member_token(&db, &api, t, &plat, "Contributor", WRITE).await;
    // "Start" takes an assigned ticket.
    let path = format!("/api/v1/nodes/{plat}/configuration");
    let used = admin_json(&api, t, Method::GET, &path, Value::Null).await;
    let base = format!("/api/v1/project-configs/{}", used["id"].as_str().unwrap());
    let workflows = admin_json(&api, t, Method::GET, &format!("{base}/workflows"), Value::Null).await;
    let start = by(&workflows["items"][0]["transitions"], "name", "Start").clone();
    let body = json!({
        "nameTranslations": start["nameTranslations"], "fromId": start["fromId"], "toId": start["toId"],
        "rules": {"conditions": {"group": {"mode": "all", "conditions": [{"kind": "assignee", "person": "somebody"}]}}},
    });
    let path = format!("{base}/workflow-transitions/{}", start["id"].as_str().unwrap());
    admin_json(&api, t, Method::PUT, &path, body).await;
    admin_json(&api, t, Method::POST, &format!("{base}/publish"), json!({})).await;

    let move_on = json!({"key": key, "to": "in_progress"});
    let error = refused(&mcp, t, &writer.access, "transition_ticket", move_on).await;
    assert_eq!(error["code"], "transition.condition_not_met", "{error}");
    assert_eq!(
        error["detail"],
        "the transition takes that the ticket is assigned"
    );
    assert_eq!(error["conditions"].as_array().unwrap().len(), 1, "{error}");
    assert!(error["available"].is_array(), "{error}");
}

#[tokio::test]
async fn a_comment_is_internal_unless_asked_public() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let plat = project(&db, &api, t).await;
    let key = story(&api, t, "Migrate to OIDC").await;
    let writer = member_token(&db, &api, t, &plat, "Contributor", WRITE).await;

    let internal = json!({"key": key, "text": "Checked on staging.\n\nSee PLAT-1."});
    let first = done(&mcp, t, &writer.access, "add_comment", internal).await;
    assert_eq!(
        (&first["ticket"], &first["visibility"]),
        (&json!(key), &json!("internal"))
    );
    let public = json!({"key": key, "text": "Deployed.", "visibility": "public"});
    let second = done(&mcp, t, &writer.access, "add_comment", public).await;
    assert_eq!(second["visibility"], "public");

    let path = format!("/api/v1/issues/{key}/comments");
    let comments = admin_json(&api, t, Method::GET, &path, Value::Null).await;
    let written: Vec<(&Value, &Value)> = comments
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (&c["id"], &c["visibility"]))
        .collect();
    assert_eq!(
        written,
        [
            (&first["id"], &json!("internal")),
            (&second["id"], &json!("public"))
        ]
    );
    assert_eq!(comments[0]["content"]["content"].as_array().unwrap().len(), 2);

    for (arguments, code) in [
        (json!({"key": key, "text": "  "}), "invalid_arguments"),
        (
            json!({"key": key, "text": "x", "visibility": "everyone"}),
            "invalid_arguments",
        ),
        (json!({"key": "PLAT-99", "text": "x"}), "not_found"),
    ] {
        let error = refused(&mcp, t, &writer.access, "add_comment", arguments).await;
        assert_eq!(error["code"], code, "{error}");
    }
    let reader = member_token(&db, &api, t, &plat, "Contributor", "tickets:read").await;
    let error = refused(
        &mcp,
        t,
        &reader.access,
        "add_comment",
        json!({"key": key, "text": "x"}),
    )
    .await;
    assert_eq!(error["code"], "insufficient_scope");
}

/// The 12 tools of the specification (§16), exactly: none deletes or
/// administers anything.
#[tokio::test]
async fn the_tools_change_tickets_but_never_delete_or_administer() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let token = mcp_token(&api, t, WRITE).await;
    let listed = mcp.call(t, &token.access, "tools/list", json!({})).await;
    let tools = listed["tools"].as_array().unwrap();
    let mut names: Vec<&str> = tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "add_comment",
            "assign_resource",
            "browse_hierarchy",
            "create_ticket",
            "find_availability",
            "get_resource_load",
            "get_ticket",
            "list_options",
            "log_time",
            "search_tickets",
            "transition_ticket",
            "update_ticket",
        ]
    );
    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        let writes = [
            "add_comment",
            "assign_resource",
            "create_ticket",
            "log_time",
            "transition_ticket",
            "update_ticket",
        ]
        .contains(&name);
        let annotations = &tool["annotations"];
        assert_eq!(annotations["readOnlyHint"], !writes, "{tool}");
        assert_eq!(annotations["openWorldHint"], false, "{tool}");
        if writes {
            assert_eq!(annotations["destructiveHint"], false, "{tool}");
        }
        for word in ["delete", "remove", "admin", "config", "role", "tenant"] {
            assert!(!name.contains(word), "{name}");
        }
    }
}

/// Blocking overloads without tolerance, and the resource Camille Martin
/// with 4 h on Wednesday 13 January 2027 through a story of PLAT: its id.
async fn busy_camille(api: &TestApi, t: &SeedTenant) -> String {
    let path = "/api/v1/tenant/workload-settings";
    let settings = admin_json(api, t, Method::GET, path, Value::Null).await;
    let body = json!({
        "defaultCapacityMinutes": settings["defaultCapacityMinutes"],
        "overloadTolerancePercent": 0,
        "overloadMode": "blocking",
    });
    admin_json(api, t, Method::PUT, path, body).await;
    let body = json!({"kind": "generic", "displayName": "Camille Martin"});
    let camille = admin_json(api, t, Method::POST, "/api/v1/resources", body).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let key = story(api, t, "Directory sync").await;
    let body = json!({"resourceId": camille, "segments": [
        {"start": "2027-01-13", "end": "2027-01-13", "mode": "hours_per_day", "value": 240}]});
    let path = format!("/api/v1/issues/{key}/assignments");
    admin_json(api, t, Method::POST, &path, body).await;
    camille
}

#[tokio::test]
async fn time_is_logged_by_the_member_for_themselves() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let plat = project(&db, &api, t).await;
    let key = story(&api, t, "Migrate to OIDC").await;
    let scope = "tickets:read time:write";
    let writer = member_token(&db, &api, t, &plat, "Contributor", scope).await;

    let arguments = json!({"key": key.to_lowercase(), "date": "2026-12-14", "duration": "1h30",
                           "comment": "OIDC client set up", "billable": true});
    let entry = done(&mcp, t, &writer.access, "log_time", arguments).await;
    assert_eq!(
        (
            &entry["ticket"],
            &entry["date"],
            &entry["hours"],
            &entry["billable"]
        ),
        (&json!(key), &json!("2026-12-14"), &json!(1.5), &json!(true)),
        "{entry}"
    );
    assert_eq!(
        last_origin(&api, t, &key).await,
        (json!("time_logged"), json!("mcp"))
    );
    let path = format!("/api/v1/issues/{key}/time-entries");
    let entries = admin_json(&api, t, Method::GET, &path, Value::Null).await;
    let logged = &entries["items"][0];
    assert_eq!(
        (&logged["id"], &logged["minutes"], &logged["origin"]),
        (&entry["id"], &json!(90), &json!("mcp")),
        "{entries}"
    );

    // The API's rules, its errors named as the tool's arguments.
    for (arguments, field, code) in [
        (
            json!({"date": "2026-12-14", "duration": "23h"}),
            "duration",
            "day_limit",
        ),
        (
            json!({"date": "2099-01-04", "duration": "1h"}),
            "date",
            "in_future",
        ),
        (
            json!({"date": "2026-12-14", "duration": "soon"}),
            "duration",
            "invalid",
        ),
    ] {
        let mut arguments = arguments;
        arguments["key"] = json!(key);
        let error = refused(&mcp, t, &writer.access, "log_time", arguments).await;
        assert_eq!(error["code"], "validation_failed", "{error}");
        assert_eq!(
            error["errors"],
            json!([{"field": field, "code": code}]),
            "{error}"
        );
    }
    let error = refused(
        &mcp,
        t,
        &writer.access,
        "log_time",
        json!({"key": key, "date": "14/12/2026", "duration": "1h"}),
    )
    .await;
    assert_eq!(error["code"], "invalid_arguments", "{error}");

    // A reader may not log time; a client without the scope may not either.
    let reader = member_token(&db, &api, t, &plat, "Reader", scope).await;
    let arguments = json!({"key": key, "date": "2026-12-14", "duration": "1h"});
    let error = refused(&mcp, t, &reader.access, "log_time", arguments.clone()).await;
    assert_eq!(error["code"], "permission.denied", "{error}");
    let unscoped = member_token(&db, &api, t, &plat, "Contributor", WRITE).await;
    let error = refused(&mcp, t, &unscoped.access, "log_time", arguments.clone()).await;
    assert_eq!(error["code"], "insufficient_scope", "{error}");
    // Nor another organization's ticket.
    let other = mcp_token(&api, &db.tenant_b, scope).await;
    let error = refused(&mcp, &db.tenant_b, &other.access, "log_time", arguments).await;
    assert_eq!(error["code"], "not_found", "{error}");
}

#[tokio::test]
async fn an_overloading_assignment_is_refused_with_its_days_unless_forced() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let plat = project(&db, &api, t).await;
    let camille = busy_camille(&api, t).await;
    let body = json!({"kind": "generic", "displayName": "Nathan Roux"});
    admin_json(&api, t, Method::POST, "/api/v1/resources", body).await;
    let key = story(&api, t, "Migrate to OIDC").await;
    let scope = "tickets:read workload:write";
    let manager = member_token(&db, &api, t, &plat, "Project manager", scope).await;

    // 4 h more on the Wednesday: 8 h for 7 h, refused with the day.
    let overloading = json!({"key": key, "resource": "camille martin", "segments": [
        {"start": "2027-01-11", "end": "2027-01-15", "hours_per_day": 4}]});
    let error = refused(&mcp, t, &manager.access, "assign_resource", overloading.clone()).await;
    assert_eq!(error["code"], "workload.overload", "{error}");
    assert_eq!(
        error["days"],
        json!([{"date": "2027-01-13", "planned_hours": 8.0, "limit_hours": 7.0, "capacity_hours": 7.0}])
    );
    assert_eq!(error["forceable"], true);
    let path = format!("/api/v1/issues/{key}/assignments");
    let assignments = admin_json(&api, t, Method::GET, &path, Value::Null).await;
    assert_eq!(assignments["items"], json!([]), "nothing written: {assignments}");

    // Someone free: written, 50 % of 7 h over five days.
    let free = json!({"key": key, "resource": "Nathan", "provisional": true, "segments": [
        {"start": "2027-01-11", "end": "2027-01-15", "percent": 50}]});
    let assigned = done(&mcp, t, &manager.access, "assign_resource", free).await;
    assert_eq!(
        (
            &assigned["resource"],
            &assigned["hours"],
            &assigned["provisional"]
        ),
        (&json!("Nathan Roux"), &json!(17.5), &json!(true)),
        "{assigned}"
    );
    assert_eq!(assigned["segments"][0]["working_days"], 5);
    assert!(assigned.get("overloaded_days").is_none(), "{assigned}");

    // Forced by a project manager: written, its days listed, traced as made through MCP.
    let mut forced = overloading.clone();
    forced["resource"] = json!(camille);
    forced["force"] = json!(true);
    let assigned = done(&mcp, t, &manager.access, "assign_resource", forced).await;
    assert_eq!(assigned["overloaded_days"][0]["date"], "2027-01-13", "{assigned}");
    assert_eq!(
        last_origin(&api, t, &key).await,
        (json!("overload_forced"), json!("mcp"))
    );

    // The API's refusals, named as the tool's arguments.
    let mut again = overloading.clone();
    again["force"] = json!(true);
    let error = refused(&mcp, t, &manager.access, "assign_resource", again).await;
    assert_eq!(error["code"], "assignment.resource_taken", "{error}");
    let mut unknown = overloading.clone();
    unknown["resource"] = json!("Zoé");
    let error = refused(&mcp, t, &manager.access, "assign_resource", unknown).await;
    assert_eq!(error["code"], "not_found", "{error}");
    let mut weekend = overloading.clone();
    weekend["resource"] = json!("Nathan Roux");
    weekend["segments"] = json!([{"start": "2027-01-16", "end": "2027-01-17", "total_hours": 2}]);
    let other = story(&api, t, "Mail relay").await;
    weekend["key"] = json!(other);
    let error = refused(&mcp, t, &manager.access, "assign_resource", weekend).await;
    assert_eq!(error["code"], "validation_failed", "{error}");
    assert_eq!(
        error["errors"],
        json!([{"field": "segments.0.start", "code": "no_working_day"}]),
        "{error}"
    );

    // A contributor may not assign; a client without the scope may not either.
    let contributor = member_token(&db, &api, t, &plat, "Contributor", scope).await;
    let free = json!({"key": key, "resource": "Nathan Roux", "segments": [
        {"start": "2027-01-18", "end": "2027-01-18", "hours_per_day": 1}]});
    let error = refused(&mcp, t, &contributor.access, "assign_resource", free.clone()).await;
    assert_eq!(error["code"], "permission.denied", "{error}");
    let unscoped = member_token(&db, &api, t, &plat, "Project manager", WRITE).await;
    let error = refused(&mcp, t, &unscoped.access, "assign_resource", free).await;
    assert_eq!(error["code"], "insufficient_scope", "{error}");
}
