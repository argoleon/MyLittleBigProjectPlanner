//! Integration tests (L16-US03): an AI assistant browses the hierarchy,
//! reads the load of a resource and of a team, and finds who is available,
//! through a real API on PostgreSQL (RLS) and Valkey: confidential projects
//! counted without a name, pages, names that match several resources,
//! missing scopes, other tenants, and the size of the answers.

#![allow(clippy::unwrap_used)]

mod support;

use reqwest::Method;
use serde_json::{Value, json};
use support::{TestApi, TestMcp, admin_json, mcp_token, member_token, multi, start, start_mcp};
use testkit::{SeedTenant, TestDb};

const READ: &str = "projects:read tickets:read workload:read";

async fn created(api: &TestApi, tenant: &SeedTenant, path: &str, body: Value) -> String {
    admin_json(api, tenant, Method::POST, path, body).await["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// What the tool `name` answers; a panic when it fails.
async fn read(mcp: &TestMcp, tenant: &SeedTenant, token: &str, name: &str, arguments: Value) -> Value {
    let (failed, answer) = mcp.tool(tenant, token, name, arguments.clone()).await;
    assert!(!failed, "{name} {arguments}: {answer}");
    answer
}

/// The code of the error of the tool `name`; a panic when it succeeds.
async fn refused(mcp: &TestMcp, tenant: &SeedTenant, token: &str, name: &str, arguments: Value) -> Value {
    let (failed, error) = mcp.tool(tenant, token, name, arguments.clone()).await;
    assert!(failed, "{name} {arguments}: {error}");
    error
}

/// A story of `project`, due on `due`: its key.
async fn story(api: &TestApi, t: &SeedTenant, project: &str, due: &str) -> String {
    let form = format!("/api/v1/projects/{project}/issue-form");
    let form = admin_json(api, t, Method::GET, &form, Value::Null).await;
    let types = form["types"].as_array().unwrap();
    let story = types.iter().find(|kind| kind["key"] == "story").unwrap();
    let body = json!({"typeId": story["id"], "summary": format!("Work on {project}"), "dueDate": due});
    let path = format!("/api/v1/projects/{project}/issues");
    admin_json(api, t, Method::POST, &path, body).await["key"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A story of `project` assigned to `resource`, `minutes` a day from
/// Monday 11 to Friday 15 January 2027, with `flag` set (`force`…).
async fn work(api: &TestApi, t: &SeedTenant, project: &str, resource: &str, minutes: u32, flag: &str) {
    let key = story(api, t, project, "2099-12-31").await;
    let mut body = json!({"resourceId": resource, "segments": [
        {"start": "2027-01-11", "end": "2027-01-15", "mode": "hours_per_day", "value": minutes}]});
    if !flag.is_empty() {
        body[flag] = json!(true);
    }
    let path = format!("/api/v1/issues/{key}/assignments");
    admin_json(api, t, Method::POST, &path, body).await;
}

/// Runs what the worker does after a change: the sums of the hierarchy and
/// of the workload.
async fn recompute(db: &TestDb, tenant: &SeedTenant) {
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    infra::load_aggregates::recompute(&mut tx).await.unwrap();
    infra::aggregates::recompute(&mut tx).await.unwrap();
    tx.commit().await.unwrap();
}

struct Plan {
    portfolio: String,
    camille: String,
    nathan: String,
}

/// The portfolio DIGITAL with the program MOD (the project PLAT) and the
/// confidential project SECRET; the team Platform of Camille, 4 h a day on
/// PLAT and 4 h on SECRET the week of 11 January 2027 (8 h for 7 h of
/// capacity), and of Nathan, 3 h a day on PLAT, provisional.
async fn plan(db: &TestDb, api: &TestApi, t: &SeedTenant) -> Plan {
    let body = json!({"type": "portfolio", "name": "Digital", "key": "DIGITAL", "objectives": "One sign-in"});
    let portfolio = created(api, t, "/api/v1/nodes", body).await;
    let body = json!({"type": "program", "name": "Modernization", "key": "MOD", "parentId": portfolio});
    let program = created(api, t, "/api/v1/nodes", body).await;
    let body = json!({"type": "project", "name": "Identity platform", "key": "PLAT", "parentId": program});
    created(api, t, "/api/v1/nodes", body).await;
    let body = json!({"type": "project", "name": "Merger", "key": "SECRET", "parentId": portfolio});
    let secret = created(api, t, "/api/v1/nodes", body).await;
    let path = format!("/api/v1/nodes/{secret}/confidentiality");
    admin_json(api, t, Method::PUT, &path, json!({"confidential": true})).await;

    let mut resources = Vec::new();
    for name in ["Camille Martin", "Nathan Roux", "Camille Petit"] {
        let body = json!({"kind": "generic", "displayName": name});
        resources.push(created(api, t, "/api/v1/resources", body).await);
    }
    let body = json!({"nameTranslations": {"fr": "Plateforme", "en": "Platform"}});
    let team = created(api, t, "/api/v1/teams", body).await;
    for member in &resources[..2] {
        let path = format!("/api/v1/teams/{team}/members/{member}");
        let (status, answer) =
            support::common::json(api.request(Method::PUT, t, &path).send().await.unwrap()).await;
        assert!(status < 300, "{answer}");
    }
    let [camille, nathan, _] = resources.as_slice() else {
        unreachable!()
    };
    work(api, t, "PLAT", camille, 240, "").await;
    work(api, t, "SECRET", camille, 240, "force").await;
    work(api, t, "PLAT", nathan, 180, "provisional").await;
    recompute(db, t).await;
    Plan {
        portfolio,
        camille: camille.clone(),
        nathan: nathan.clone(),
    }
}

#[tokio::test]
async fn the_hierarchy_is_browsed_with_confidential_projects_counted_without_a_name() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let plan = plan(&db, &api, t).await;
    story(&api, t, "PLAT", "2026-01-15").await;
    recompute(&db, t).await;
    let reader = member_token(&db, &api, t, &plan.portfolio, "Reader", READ).await;
    let browse = async |arguments: Value| read(&mcp, t, &reader.access, "browse_hierarchy", arguments).await;

    // From the top, then by the key of each level.
    let top = browse(json!({})).await;
    assert_eq!(top.get("node"), None);
    assert_eq!(top["children_total"], 1, "{top}");
    let digital = &top["children"][0];
    assert_eq!(
        (&digital["key"], &digital["type"], &digital["has_children"]),
        (&json!("DIGITAL"), &json!("portfolio"), &json!(true))
    );
    // 20 h on PLAT, 20 h on SECRET, 15 h provisional.
    let aggregate = &digital["aggregate"];
    assert_eq!(
        (&aggregate["projects"], &aggregate["confidential_projects"]),
        (&json!(2), &json!(1))
    );
    assert_eq!(aggregate["load_hours"], 55.0, "{aggregate}");
    // Three tickets on PLAT, one of them past its due date, and one on
    // SECRET; none done.
    let tickets = |aggregate: &Value| {
        [
            "open_tickets",
            "late_tickets",
            "confidential_open_tickets",
            "progress_percent",
        ]
        .map(|figure| aggregate[figure].clone())
    };
    assert_eq!(
        tickets(aggregate),
        [json!(4), json!(1), json!(1), json!(0)],
        "{aggregate}"
    );

    let level = browse(json!({"node": "digital"})).await;
    assert_eq!(level["node"]["name"], "Digital");
    assert_eq!(level["node"]["objectives"], "One sign-in");
    assert_eq!(level["node"]["aggregate"], *aggregate);
    let children = level["children"].as_array().unwrap();
    assert_eq!(children.len(), 2, "{level}");
    assert_eq!(children[0]["key"], "MOD");
    assert_eq!(children[0]["aggregate"]["load_hours"], 35.0);
    assert_eq!(
        tickets(&children[0]["aggregate"])[..2],
        [json!(3), json!(1)],
        "{level}"
    );
    assert_eq!(
        children[1],
        json!({"confidential": true, "type": "project", "load_hours": 20.0})
    );
    for name in ["Merger", "SECRET"] {
        assert!(!level.to_string().contains(name), "{level}");
    }
    // By its id too, and a project, which has nothing below.
    assert_eq!(browse(json!({"node": plan.portfolio})).await, level);
    let plat = browse(json!({"node": "PLAT"})).await;
    assert_eq!(
        (&plat["node"]["type"], &plat["children"]),
        (&json!("project"), &json!([]))
    );

    // The confidential project is not found, as one that does not exist.
    for node in ["SECRET", "NOPE"] {
        let error = refused(&mcp, t, &reader.access, "browse_hierarchy", json!({"node": node})).await;
        assert_eq!(error["code"], "not_found", "{error}");
        assert_eq!(
            error["detail"],
            format!("no active portfolio, program or project `{node}` the user may see")
        );
    }
    let error = refused(
        &mcp,
        t,
        &reader.access,
        "browse_hierarchy",
        json!({"node": "../me"}),
    )
    .await;
    assert_eq!(error["code"], "invalid_arguments");
    // The admin sees it.
    let admin = mcp_token(&api, t, READ).await;
    let secret = read(
        &mcp,
        t,
        &admin.access,
        "browse_hierarchy",
        json!({"node": "SECRET"}),
    )
    .await;
    assert_eq!(secret["node"]["name"], "Merger");
    // Another tenant has none of them.
    let b = &db.tenant_b;
    let other = mcp_token(&api, b, READ).await;
    let top = read(&mcp, b, &other.access, "browse_hierarchy", json!({})).await;
    assert_eq!(top, json!({"children_total": 0, "children": []}));
    let error = refused(
        &mcp,
        b,
        &other.access,
        "browse_hierarchy",
        json!({"node": "PLAT"}),
    )
    .await;
    assert_eq!(error["code"], "not_found");
}

#[tokio::test]
async fn the_load_of_a_resource_or_a_team_is_read_against_their_capacity() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let plan = plan(&db, &api, t).await;
    let reader = member_token(&db, &api, t, &plan.portfolio, "Reader", READ).await;
    let load = async |arguments: Value| read(&mcp, t, &reader.access, "get_resource_load", arguments).await;

    // Day by day: the weekend is left out, the confidential work is hidden.
    let camille = load(json!({"resource": "camille martin", "from": "2027-01-15", "to": "2027-01-18"})).await;
    assert_eq!(camille["resource"]["id"], plan.camille);
    assert_eq!(
        camille["periods"],
        json!([
            {"date": "2027-01-15", "overloaded": true, "load_hours": 8.0, "capacity_hours": 7.0, "used_percent": 114,
             "hidden_hours": 4.0},
            {"date": "2027-01-18", "load_hours": 0.0, "capacity_hours": 7.0, "used_percent": 0},
        ])
    );
    // Two months: by week, unless asked otherwise.
    let period = json!({"resource": plan.camille, "from": "2027-01-11", "to": "2027-03-07"});
    let weeks = load(period.clone()).await;
    assert_eq!(weeks["scale"], "week", "{weeks}");
    assert_eq!(
        weeks["periods"][0],
        json!({"from": "2027-01-11", "to": "2027-01-17", "overloaded": true, "load_hours": 40.0,
               "capacity_hours": 35.0, "used_percent": 114, "hidden_hours": 20.0})
    );
    assert_eq!(weeks["periods"].as_array().unwrap().len(), 8);
    assert_eq!(weeks["total"]["load_hours"], 40.0);
    let mut months = period;
    months["scale"] = json!("month");
    assert_eq!(load(months).await["periods"][0]["from"], "2027-01-01");

    // The team, by its name in either language.
    let week = json!({"team": "plateforme", "from": "2027-01-11", "to": "2027-01-17", "scale": "week"});
    let team = load(week.clone()).await;
    assert_eq!(team["members_total"], 2, "{team}");
    assert_eq!(
        team["total"],
        json!({"load_hours": 55.0, "capacity_hours": 70.0, "used_percent": 79, "provisional_hours": 15.0,
               "hidden_hours": 20.0})
    );
    assert_eq!(team["periods"][0]["overloaded_members"], 1);
    assert_eq!(
        (&team["members"][1]["name"], &team["members"][1]["load_hours"]),
        (&json!("Nathan Roux"), &json!(15.0))
    );
    let mut firm = week;
    firm["include_provisional"] = json!(false);
    assert_eq!(load(firm).await["total"]["load_hours"], 40.0);

    // What the assistant can correct.
    let day = |mut whose: Value| {
        whose["from"] = json!("2027-01-11");
        whose["to"] = json!("2027-01-11");
        whose
    };
    for (arguments, code) in [
        (day(json!({"resource": "Camille"})), "ambiguous"),
        (day(json!({"resource": "Nobody"})), "not_found"),
        (day(json!({"team": "Sales"})), "not_found"),
        (day(json!({})), "invalid_arguments"),
        (
            day(json!({"resource": "me", "team": "Platform"})),
            "invalid_arguments",
        ),
        // The user is linked to no resource.
        (day(json!({"resource": "me"})), "not_found"),
        (
            json!({"resource": plan.camille, "from": "2027-01-11", "to": "tomorrow"}),
            "invalid_arguments",
        ),
        (
            json!({"resource": plan.camille, "from": "2027-01-11", "to": "2027-01-10"}),
            "validation_failed",
        ),
        (
            json!({"resource": plan.camille, "from": "2027-01-01", "to": "2027-12-31", "scale": "day"}),
            "validation_failed",
        ),
    ] {
        let error = refused(&mcp, t, &reader.access, "get_resource_load", arguments.clone()).await;
        assert_eq!(error["code"], code, "{arguments}: {error}");
    }
    let error = refused(
        &mcp,
        t,
        &reader.access,
        "get_resource_load",
        day(json!({"resource": "Camille"})),
    )
    .await;
    assert!(
        error["detail"].as_str().unwrap().contains(&plan.camille),
        "{error}"
    );
    // Another tenant has neither.
    let b = &db.tenant_b;
    let other = mcp_token(&api, b, READ).await;
    for resource in [plan.camille.as_str(), "Camille Martin"] {
        let arguments = day(json!({"resource": resource}));
        let error = refused(&mcp, b, &other.access, "get_resource_load", arguments).await;
        assert_eq!(error["code"], "not_found", "{error}");
    }
}

#[tokio::test]
async fn who_is_free_is_found_by_hours_or_days_in_a_team() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let plan = plan(&db, &api, t).await;
    let reader = member_token(&db, &api, t, &plan.portfolio, "Reader", READ).await;
    let week = |mut more: Value| {
        more["from"] = json!("2027-01-11");
        more["to"] = json!("2027-01-15");
        more
    };
    let find = async |more: Value| read(&mcp, t, &reader.access, "find_availability", week(more)).await;

    // Nathan has 4 h a day left; Camille Martin, none.
    let found = find(json!({"team": "Platform", "min_hours": 10})).await;
    assert_eq!(
        found,
        json!({"total": 1, "resources": [
            {"name": "Nathan Roux", "id": plan.nathan, "generic": true, "free_hours": 20.0, "free_days": 0,
             "working_days": 5, "capacity_hours": 35.0, "load_hours": 15.0}]})
    );
    assert_eq!(
        find(json!({"team": "Platform", "min_days": 1})).await,
        json!({"total": 0, "resources": []})
    );
    // His assignment is provisional.
    let arguments = json!({"team": "Platform", "min_days": 5, "include_provisional": false});
    assert_eq!(find(arguments).await["total"], 1);

    // Page after page, most free time first.
    let first = find(json!({"limit": 1})).await;
    assert_eq!((&first["total"], &first["next_offset"]), (&json!(3), &json!(1)));
    assert_eq!(first["resources"][0]["name"], "Camille Petit");
    let rest = find(json!({"limit": 2, "offset": 1})).await;
    assert_eq!(rest["resources"].as_array().unwrap().len(), 2);
    assert_eq!(rest.get("next_offset"), None);

    for (arguments, code) in [
        (week(json!({"min_hours": 5, "min_days": 1})), "validation_failed"),
        (week(json!({"min_days": 93})), "validation_failed"),
        (week(json!({"team": "Sales"})), "not_found"),
        (week(json!({"limit": 51})), "invalid_arguments"),
        (
            json!({"from": "2027-01-01", "to": "2027-12-31"}),
            "validation_failed",
        ),
    ] {
        let error = refused(&mcp, t, &reader.access, "find_availability", arguments.clone()).await;
        assert_eq!(error["code"], code, "{arguments}: {error}");
    }
}

#[tokio::test]
async fn the_tools_need_the_scopes_of_what_they_read() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let period = json!({"from": "2027-01-11", "to": "2027-01-15"});
    let with = |name: &str, value: &str| {
        let mut arguments = period.clone();
        arguments[name] = json!(value);
        arguments
    };
    let no_workload = mcp_token(&api, t, "projects:read tickets:read").await;
    for (tool, arguments) in [
        ("get_resource_load", with("resource", "Camille")),
        ("get_resource_load", with("team", "Platform")),
        ("find_availability", period.clone()),
        ("find_availability", with("team", "Platform")),
    ] {
        let error = refused(&mcp, t, &no_workload.access, tool, arguments).await;
        assert_eq!(error["code"], "insufficient_scope", "{tool}: {error}");
    }
    let no_projects = mcp_token(&api, t, "workload:read").await;
    for arguments in [json!({}), json!({"node": "PLAT"})] {
        let error = refused(&mcp, t, &no_projects.access, "browse_hierarchy", arguments).await;
        assert_eq!(error["code"], "insufficient_scope", "{error}");
    }
}

#[tokio::test]
async fn a_large_hierarchy_and_a_large_team_are_read_in_pages() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let body = json!({"type": "portfolio", "name": "Digital", "key": "DIGITAL"});
    let portfolio = created(&api, t, "/api/v1/nodes", body).await;
    for n in 0..120 {
        let name = format!("{n:03} {}", "é\"".repeat(98));
        let body = json!({"type": "project", "name": name, "key": format!("P{n}"), "parentId": portfolio});
        created(&api, t, "/api/v1/nodes", body).await;
    }
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, t.id).await.unwrap();
    infra::sqlx::query(
        "INSERT INTO resource (id, tenant_id, kind, display_name)
         SELECT uuidv7(), app_current_tenant(), 'generic', 'Resource ' || lpad(n::text, 3, '0') || repeat('\"', 80)
         FROM generate_series(1, 120) AS n",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    infra::sqlx::query(
        "INSERT INTO team (id, tenant_id, name) VALUES (uuidv7(), app_current_tenant(), '{\"en\": \"All\"}')",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    infra::sqlx::query(
        "INSERT INTO team_member (id, tenant_id, team_id, resource_id)
         SELECT uuidv7(), app_current_tenant(), t.id, r.id FROM team t, resource r",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let granted = mcp_token(&api, t, READ).await;

    for (tool, arguments, total, list) in [
        (
            "browse_hierarchy",
            json!({"node": "DIGITAL"}),
            "children_total",
            "children",
        ),
        (
            "get_resource_load",
            json!({"team": "All", "from": "2027-01-01", "to": "2027-03-31", "scale": "day"}),
            "members_total",
            "members",
        ),
        (
            "find_availability",
            json!({"from": "2027-01-01", "to": "2027-03-31", "min_days": 1, "limit": 50}),
            "total",
            "resources",
        ),
    ] {
        let mut seen = Vec::new();
        let mut offset = json!(0);
        while !offset.is_null() {
            let mut page = arguments.clone();
            page["offset"] = offset;
            let (failed, text) = mcp.tool_text(t, &granted.access, tool, page).await;
            assert!(!failed, "{tool}: {text}");
            let size = text.chars().count();
            assert!(
                size <= mcp::tools::MAX_RESPONSE_CHARS,
                "{tool}: {size} characters"
            );
            let answer: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(answer[total], 120, "{tool}");
            let names = answer[list].as_array().unwrap().iter();
            seen.extend(names.map(|item| item["id"].as_str().unwrap().to_owned()));
            offset = answer["next_offset"].clone();
        }
        assert_eq!(seen.len(), 120, "{tool}");
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), 120, "{tool}: each once");
    }
}

/// The queries of the user guide run as they are (`tests/docs.rs` checks the
/// arguments of the other examples).
#[tokio::test]
async fn the_queries_of_the_guide_run() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let mcp = start_mcp(&api).await;
    let t = &db.tenant_a;
    let body = json!({"type": "portfolio", "name": "HR", "key": "PORTF-HR"});
    let portfolio = created(&api, t, "/api/v1/nodes", body).await;
    let body = json!({"type": "project", "name": "Platform", "key": "PLAT", "parentId": portfolio});
    created(&api, t, "/api/v1/nodes", body).await;
    let granted = mcp_token(&api, t, READ).await;
    let guide = include_str!("../../../../docs/en/mcp.md");
    let queries: Vec<Value> = guide
        .lines()
        .filter(|line| line.starts_with("{\"query\""))
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(queries.len() >= 3, "{queries:?}");
    for arguments in queries {
        read(&mcp, t, &granted.access, "search_tickets", arguments).await;
    }
}
