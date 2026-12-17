//! Integration tests (L16-US02): an AI assistant searches and reads
//! tickets, and learns what those of a project can be, through a real API
//! on PostgreSQL (RLS) and Valkey: what each member may see, pages, invalid
//! queries, scopes, and the size of the answers on a large project.

#![allow(clippy::unwrap_used)]

mod support;

use reqwest::Method;
use serde_json::{Value, json};
use support::{TestApi, admin_json, mcp_token, member_token, multi, start, start_mcp};
use testkit::{SeedTenant, TestDb};

const READ: &str = "tickets:read workload:read";

async fn project(api: &TestApi, tenant: &SeedTenant, key: &str) -> String {
    let body = json!({"type": "project", "name": format!("Project {key}"), "key": key});
    admin_json(api, tenant, Method::POST, "/api/v1/nodes", body).await["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn confidential(api: &TestApi, tenant: &SeedTenant, node: &str) {
    let path = format!("/api/v1/nodes/{node}/confidentiality");
    admin_json(api, tenant, Method::PUT, &path, json!({"confidential": true})).await;
}

/// Creates a story of `project` from `body`.
async fn story(api: &TestApi, tenant: &SeedTenant, project: &str, mut body: Value) {
    let form = format!("/api/v1/projects/{project}/issue-form");
    let form = admin_json(api, tenant, Method::GET, &form, Value::Null).await;
    body["typeId"] = find(&form["types"], "story")["id"].clone();
    let path = format!("/api/v1/projects/{project}/issues");
    admin_json(api, tenant, Method::POST, &path, body).await;
}

fn doc(text: &str) -> Value {
    json!({"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": text}]}]})
}

/// The item of `list` whose key is `key`.
fn find<'a>(list: &'a Value, key: &str) -> &'a Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|item| item["key"] == key)
        .unwrap_or_else(|| panic!("no {key} in {list}"))
}

fn keys(page: &Value) -> Vec<String> {
    page["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["key"].as_str().unwrap().to_owned())
        .collect()
}

fn comment_texts(ticket: &Value) -> Vec<&str> {
    ticket["comments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["text"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn the_read_tools_are_annotated_read_only() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let granted = mcp_token(&api, t, READ).await;
    let listed = mcp.call(t, &granted.access, "tools/list", json!({})).await;
    for name in [
        "search_tickets",
        "get_ticket",
        "list_options",
        "browse_hierarchy",
        "get_resource_load",
        "find_availability",
    ] {
        let tool = listed["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap_or_else(|| panic!("no {name} in {listed}"));
        assert_eq!(tool["annotations"]["readOnlyHint"], true, "{tool}");
        assert_eq!(tool["annotations"]["openWorldHint"], false, "{tool}");
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
    }
}

#[tokio::test]
async fn a_search_gives_compact_pages_of_the_tickets_the_member_sees() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let plat = project(&api, t, "PLAT").await;
    let secret = project(&api, t, "SECRET").await;
    confidential(&api, t, &secret).await;
    for n in 1..=5 {
        let body = json!({"summary": format!("Outage {n}"), "dueDate": "2027-01-15", "priority": "high"});
        story(&api, t, "PLAT", body).await;
    }
    story(&api, t, "SECRET", json!({"summary": "Outage of the merger"})).await;
    let reader = member_token(&db, &api, t, &plat, "Reader", READ).await;
    let search = async |arguments: Value| {
        let (failed, page) = mcp.tool(t, &reader.access, "search_tickets", arguments).await;
        assert!(!failed, "{page}");
        page
    };

    // Page after page, each ticket once; the total on the first only.
    let query = "text ~ \"outage\" ORDER BY key ASC";
    let first = search(json!({"query": query, "limit": 2})).await;
    assert_eq!(first["total"], 5, "{first}");
    assert_eq!(keys(&first), ["PLAT-1", "PLAT-2"]);
    let mut ticket = first["tickets"][0].clone();
    assert!(ticket["updated"].is_string(), "{ticket}");
    ticket["updated"] = json!("now");
    assert_eq!(
        ticket,
        json!({"key": "PLAT-1", "summary": "Outage 1", "type": "story", "status": "todo", "priority": "high",
               "due": "2027-01-15", "updated": "now"})
    );
    let mut seen = keys(&first);
    let mut cursor = first["next_cursor"].clone();
    while !cursor.is_null() {
        let page = search(json!({"query": query, "limit": 2, "cursor": cursor})).await;
        assert_eq!(page.get("total"), None);
        seen.extend(keys(&page));
        cursor = page["next_cursor"].clone();
    }
    assert_eq!(seen, ["PLAT-1", "PLAT-2", "PLAT-3", "PLAT-4", "PLAT-5"]);

    // The confidential project: for those who see it only, and never for
    // another organization.
    let page = search(json!({"query": "text ~ \"merger\""})).await;
    assert_eq!(page, json!({"total": 0, "tickets": []}));
    let admin = mcp_token(&api, t, READ).await;
    let (_, page) = mcp
        .tool(
            t,
            &admin.access,
            "search_tickets",
            json!({"query": "text ~ \"merger\""}),
        )
        .await;
    assert_eq!(keys(&page), ["SECRET-1"]);
    let other = mcp_token(&api, &db.tenant_b, READ).await;
    let (_, page) = mcp
        .tool(
            &db.tenant_b,
            &other.access,
            "search_tickets",
            json!({"query": ""}),
        )
        .await;
    assert_eq!(page, json!({"total": 0, "tickets": []}));
}

#[tokio::test]
async fn what_is_wrong_with_a_search_is_told_to_the_assistant() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let granted = mcp_token(&api, t, READ).await;
    let refused = async |arguments: Value| {
        let (failed, error) = mcp.tool(t, &granted.access, "search_tickets", arguments).await;
        assert!(failed, "{error}");
        error
    };

    let error = refused(json!({"query": "priority = high AND stat = done"})).await;
    assert_eq!(error["code"], "query.invalid", "{error}");
    assert_eq!(error["detail"], "There is no field `stat`.");
    assert_eq!(
        (&error["query"]["position"], &error["query"]["length"]),
        (&json!(20), &json!(11))
    );
    let error = refused(json!({"query": "priority ="})).await;
    assert_eq!(error["query"]["reason"], "syntax", "{error}");

    let error = refused(json!({"query": "", "cursor": "made-up"})).await;
    assert_eq!(error["code"], "validation_failed", "{error}");
    assert_eq!(error["errors"][0]["field"], "cursor");
    for arguments in [
        json!({}),
        json!({"query": "", "limit": 51}),
        json!({"query": "", "limit": "many"}),
        json!({"query": "", "jql": "x"}),
    ] {
        assert_eq!(refused(arguments).await["code"], "invalid_arguments");
    }

    // The member did not grant the tickets to this client.
    let time_only = mcp_token(&api, t, "time:read").await;
    let (failed, error) = mcp
        .tool(t, &time_only.access, "search_tickets", json!({"query": ""}))
        .await;
    assert!(failed);
    assert_eq!(error["code"], "insufficient_scope", "{error}");
}

#[tokio::test]
async fn a_ticket_is_read_with_its_comments_links_and_assignments() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let plat = project(&api, t, "PLAT").await;
    let secret = project(&api, t, "SECRET").await;
    confidential(&api, t, &secret).await;
    let body = json!({"summary": "Migrate to OIDC", "description": doc("Replace LDAP"),
                      "startDate": "2027-01-11", "dueDate": "2027-01-15"});
    story(&api, t, "PLAT", body).await;
    story(&api, t, "PLAT", json!({"summary": "Open the port"})).await;
    story(&api, t, "SECRET", json!({"summary": "Merger"})).await;
    for other in ["PLAT-2", "SECRET-1"] {
        let body = json!({"relation": "blocked_by", "issue": other});
        admin_json(&api, t, Method::POST, "/api/v1/issues/PLAT-1/links", body).await;
    }
    for text in ["First", "Second", "Third"] {
        let body = json!({"content": doc(text)});
        admin_json(&api, t, Method::POST, "/api/v1/issues/PLAT-1/comments", body).await;
    }
    let body = json!({"kind": "generic", "displayName": "Rust developer"});
    let resource = admin_json(&api, t, Method::POST, "/api/v1/resources", body).await;
    let body = json!({"resourceId": resource["id"], "segments": [
        {"start": "2027-01-11", "end": "2027-01-12", "mode": "hours_per_day", "value": 240}]});
    admin_json(&api, t, Method::POST, "/api/v1/issues/PLAT-1/assignments", body).await;

    let reader = member_token(&db, &api, t, &plat, "Reader", READ).await;
    let arguments = json!({"key": "PLAT-1", "comments": 2});
    let (failed, ticket) = mcp.tool(t, &reader.access, "get_ticket", arguments).await;
    assert!(!failed, "{ticket}");
    assert_eq!(
        (
            &ticket["key"],
            &ticket["status"],
            &ticket["description"],
            &ticket["start"]
        ),
        (
            &json!("PLAT-1"),
            &json!("todo"),
            &json!("Replace LDAP"),
            &json!("2027-01-11")
        )
    );
    // The link to the confidential project does not show.
    assert_eq!(
        ticket["links"],
        json!([{"relation": "blocked_by", "key": "PLAT-2", "summary": "Open the port", "type": "story",
                "status": "todo"}])
    );
    assert_eq!(ticket["assignments"][0]["resource"], "Rust developer", "{ticket}");
    assert_eq!(ticket["assignments"][0]["hours"], 8.0);
    assert_eq!(comment_texts(&ticket), ["Second", "Third"]);
    assert_eq!(
        (&ticket["comments_total"], &ticket["older_comments"]),
        (&json!(3), &json!(true))
    );
    let arguments = json!({"key": "PLAT-1", "comments_before": ticket["comments"][0]["id"]});
    let (_, older) = mcp.tool(t, &reader.access, "get_ticket", arguments).await;
    assert_eq!(comment_texts(&older), ["First"]);

    // Without the scope of assignments: the ticket all the same.
    let tickets_only = mcp_token(&api, t, "tickets:read").await;
    let (failed, ticket) = mcp
        .tool(t, &tickets_only.access, "get_ticket", json!({"key": "PLAT-1"}))
        .await;
    assert!(!failed, "{ticket}");
    assert_eq!(ticket["assignments"]["code"], "insufficient_scope");
    assert_eq!(
        ticket["links"].as_array().unwrap().len(),
        2,
        "the admin sees both: {ticket}"
    );

    // Out of sight, unknown, not a key, or of another organization.
    for (key, code) in [
        ("SECRET-1", "not_found"),
        ("PLAT-99", "not_found"),
        ("../me", "invalid_arguments"),
    ] {
        let (failed, error) = mcp
            .tool(t, &reader.access, "get_ticket", json!({"key": key}))
            .await;
        assert!(failed, "{key}: {error}");
        assert_eq!(error["code"], code, "{key}");
    }
    let other = mcp_token(&api, &db.tenant_b, READ).await;
    let (failed, error) = mcp
        .tool(
            &db.tenant_b,
            &other.access,
            "get_ticket",
            json!({"key": "PLAT-1"}),
        )
        .await;
    assert!(failed, "{error}");
    assert_eq!(error["code"], "not_found");
}

#[tokio::test]
async fn the_options_of_a_project_are_listed_for_whoever_sees_it() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let plat = project(&api, t, "PLAT").await;
    project(&api, t, "CRM").await;
    let reader = member_token(&db, &api, t, &plat, "Reader", READ).await;

    let (failed, options) = mcp
        .tool(t, &reader.access, "list_options", json!({"project": "PLAT"}))
        .await;
    assert!(!failed, "{options}");
    assert_eq!(options["project"]["key"], "PLAT");
    assert!(find(&options["types"], "story")["id"].is_string());
    let workflow = &options["workflows"][0];
    assert_eq!(find(&workflow["statuses"], "todo")["initial"], true);
    assert_eq!(
        find(&workflow["statuses"], "in_progress")["category"],
        "in_progress"
    );
    let transitions = workflow["transitions"].as_array().unwrap();
    assert!(
        transitions
            .iter()
            .any(|t| t["from"] == "todo" && t["to"] == "in_progress"),
        "{workflow}"
    );
    assert!(
        transitions.iter().all(|t| t["allowed"] == false),
        "a reader moves nothing: {workflow}"
    );
    assert_eq!(find(&options["fields"], "story_points")["kind"], "number");

    // The keys are those of the query language.
    let query = "type = story AND status = in_progress AND story_points > 1";
    let (failed, page) = mcp
        .tool(t, &reader.access, "search_tickets", json!({"query": query}))
        .await;
    assert!(!failed, "{page}");

    let admin = mcp_token(&api, t, READ).await;
    let arguments = json!({"project": "PLAT", "type": "story"});
    let (_, options) = mcp.tool(t, &admin.access, "list_options", arguments).await;
    assert_eq!(options["types"].as_array().unwrap().len(), 1);
    assert_eq!(
        options["workflows"][0]["transitions"][0]["allowed"], true,
        "{options}"
    );

    for (arguments, code) in [
        (json!({"project": "CRM"}), "not_found"),
        (json!({"project": "NOPE"}), "not_found"),
        (json!({"project": "PLAT", "type": "Story"}), "invalid_arguments"),
        (json!({"project": "PLAT/../CRM"}), "invalid_arguments"),
    ] {
        let (failed, error) = mcp
            .tool(t, &reader.access, "list_options", arguments.clone())
            .await;
        assert!(failed, "{arguments}: {error}");
        assert_eq!(error["code"], code, "{arguments}");
    }
}

#[tokio::test]
async fn answers_stay_under_the_budget_on_a_large_project() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let data = project(&api, t, "DATA").await;

    // A configuration of its own with 30 lists of 100 values.
    let body = json!({"nameTranslations": {"en": "Large"}});
    let config = admin_json(&api, t, Method::POST, "/api/v1/project-configs", body).await;
    let base = format!("/api/v1/project-configs/{}", config["id"].as_str().unwrap());
    let values: Vec<Value> = (0..100)
        .map(|v| json!({"labelTranslations": {"en": format!("Application {v} of the information system")}}))
        .collect();
    for n in 0..30 {
        let field = json!({"key": format!("list_{n}"), "labelTranslations": {"en": format!("List {n}")},
                           "kind": "single_select", "options": {"values": values}, "allTypes": true});
        admin_json(&api, t, Method::POST, &format!("{base}/fields"), field).await;
    }
    admin_json(&api, t, Method::POST, &format!("{base}/publish"), json!({})).await;
    let path = format!("/api/v1/nodes/{data}/configuration");
    admin_json(&api, t, Method::PUT, &path, json!({"configId": config["id"]})).await;

    // A ticket with a long description and long comments, then 5,000 more
    // with the longest summary; the long texts and these straight in SQL
    // (the test API takes small bodies only).
    let body = json!({"summary": "é".repeat(255), "description": doc("Short")});
    story(&api, t, "DATA", body).await;
    for _ in 0..30 {
        let body = json!({"content": doc("Short")});
        admin_json(&api, t, Method::POST, "/api/v1/issues/DATA-1/comments", body).await;
    }
    let long = doc(&"The directory does not answer. ".repeat(3_000));
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    for update in [
        "UPDATE issue SET description = $1",
        "UPDATE comment SET content = $1",
    ] {
        infra::sqlx::query(update)
            .bind(infra::sqlx::types::Json(&long))
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    infra::sqlx::query(
        "INSERT INTO issue (id, tenant_id, project_id, key_number, key, type_id, status_id, summary, priority,
                            created_at)
         SELECT uuidv7(), app_current_tenant(), i.project_id, n, 'DATA-' || n, i.type_id, i.status_id,
                i.summary, i.priority, now()
         FROM issue i, generate_series(2, 5001) AS n
         WHERE i.key = 'DATA-1'",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let granted = mcp_token(&api, t, READ).await;
    let mut answers = Vec::new();
    for (tool, arguments) in [
        ("search_tickets", json!({"query": "project = DATA", "limit": 50})),
        ("get_ticket", json!({"key": "DATA-1", "comments": 50})),
        ("list_options", json!({"project": "DATA"})),
        ("list_options", json!({"project": "DATA", "field": "list_3"})),
    ] {
        let (failed, text) = mcp.tool_text(t, &granted.access, tool, arguments).await;
        assert!(!failed, "{tool}: {text}");
        let size = text.chars().count();
        assert!(
            size <= mcp::tools::MAX_RESPONSE_CHARS,
            "{tool}: {size} characters"
        );
        answers.push(serde_json::from_str::<Value>(&text).unwrap());
    }
    let [page, ticket, options, field] = answers.as_slice() else {
        unreachable!()
    };
    assert_eq!((keys(page).len(), &page["total"]), (50, &json!(5001)));
    // What was cut is told, and can be asked for.
    assert!(ticket["description"].as_str().unwrap().ends_with('…'));
    assert_eq!(comment_texts(ticket).len(), 30);
    assert_eq!(find(&options["fields"], "list_3")["values_total"], 100);
    assert_eq!(field["fields"][0]["values"].as_array().unwrap().len(), 100);
}
