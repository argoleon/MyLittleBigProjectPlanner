//! One object of each kind in a tenant, made through the API by its
//! administrator (and through testkit for a second member): the fixture of
//! the isolation suite. Every identifier the API answers while seeding, and
//! a marker written in the names and texts, are the tenant's markers: no
//! answer to the other tenant may hold one.

use std::collections::BTreeSet;

use infra::accounts::TenantRole;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

use crate::common::TestApi;
use crate::contract::Fixture;

pub struct Seeded {
    pub fixture: Fixture,
    pub markers: BTreeSet<String>,
}

/// After the worker ran the jobs of the seeding: the administrator's first
/// notification.
pub async fn notifications(api: &TestApi, tenant: &SeedTenant, seeded: &mut Seeded) {
    let mut s = Seeder {
        api,
        tenant,
        fixture: std::mem::take(&mut seeded.fixture),
        markers: std::mem::take(&mut seeded.markers),
        if_match: false,
    };
    let mine = s.get("/api/v1/me/notifications").await;
    s.keep("notification", &mine["items"][0]["id"]);
    s.markers.retain(|m| m.len() >= 8);
    seeded.fixture = s.fixture;
    seeded.markers = s.markers;
}

struct Seeder<'a> {
    api: &'a TestApi,
    tenant: &'a SeedTenant,
    fixture: Fixture,
    markers: BTreeSet<String>,
    if_match: bool,
}

/// Whether `text` is a UUID (36 characters, dashes at their places).
fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.char_indices().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

fn collect_uuids(value: &Value, into: &mut BTreeSet<String>) {
    match value {
        Value::String(s) if is_uuid(s) => {
            into.insert(s.clone());
        }
        Value::Array(items) => items.iter().for_each(|v| collect_uuids(v, into)),
        Value::Object(map) => map.values().for_each(|v| collect_uuids(v, into)),
        _ => {}
    }
}

impl Seeder<'_> {
    async fn send(&mut self, method: Method, path: &str, body: Option<Value>, expected: u16) -> Value {
        let mut request = self
            .api
            .request(method.clone(), self.tenant, path)
            .header("accept-language", "en");
        if self.if_match {
            request = request.header("if-match", "*");
        }
        if let Some(body) = &body {
            request = request.json(body);
        }
        let response = request.send().await.unwrap();
        let status = response.status().as_u16();
        let text = response.text().await.unwrap();
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        assert_eq!(
            status, expected,
            "seeding {}: {method} {path} {body:?}: {text}",
            self.tenant.slug
        );
        collect_uuids(&value, &mut self.markers);
        value
    }

    /// [`Self::send`] with `If-Match: *`, for the writes that need it.
    async fn send_with(&mut self, method: Method, path: &str, body: Option<Value>, expected: u16) -> Value {
        self.if_match = true;
        let value = self.send(method, path, body, expected).await;
        self.if_match = false;
        value
    }

    async fn post(&mut self, path: &str, body: Value) -> Value {
        self.send(Method::POST, path, Some(body), 201).await
    }

    async fn get(&mut self, path: &str) -> Value {
        self.send(Method::GET, path, None, 200).await
    }

    fn keep(&mut self, kind: &'static str, value: &Value) -> String {
        let text = match value {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        assert!(
            !text.is_empty() && text != "null",
            "seeding {}: no {kind}",
            self.tenant.slug
        );
        self.fixture.insert(kind, text.clone());
        text
    }
}

/// Seeds `tenant`; `name` marks its texts (`alpha`, `beta`).
pub async fn seed(api: &TestApi, db: &TestDb, tenant: &SeedTenant, name: &str) -> Seeded {
    let mut s = Seeder {
        api,
        tenant,
        fixture: Fixture::new(),
        markers: BTreeSet::new(),
        if_match: false,
    };
    let marker = format!("CANARY-{name}");
    s.markers.insert(marker.clone());
    s.markers.insert(tenant.id.to_string());
    let letter = name[..1].to_uppercase();
    let key = format!("ISO{letter}");
    s.keep("tenant", &json!(tenant.id.to_string()));
    let admin = api.session(tenant).member.account_id.to_string();
    s.markers.insert(admin.clone());
    s.keep("account", &json!(admin));

    let member = db.add_member(tenant, TenantRole::Member).await;
    // A member no resource is linked to: the suite links one.
    let free = db.add_member(tenant, TenantRole::Member).await;
    s.keep("freeMember", &json!(free.account_id.to_string()));
    s.markers.insert(free.account_id.to_string());
    s.keep("member", &json!(member.account_id.to_string()));
    s.markers.insert(member.account_id.to_string());

    // Hierarchy.
    let portfolio = s
        .post(
            "/api/v1/nodes",
            json!({"type": "portfolio", "name": format!("{marker} portfolio"), "key": format!("{key}PF")}),
        )
        .await;
    s.keep("portfolio", &portfolio["id"]);
    let program = s
        .post(
            "/api/v1/nodes",
            json!({"type": "program", "name": format!("{marker} program"), "key": format!("{key}PG"), "parentId": portfolio["id"]}),
        )
        .await;
    s.keep("program", &program["id"]);
    let project = s
        .post(
            "/api/v1/nodes",
            json!({"type": "project", "name": format!("{marker} project"), "key": key, "parentId": program["id"]}),
        )
        .await;
    let project_id = s.keep("project", &project["id"]);
    s.keep("projectKey", &json!(key));
    s.markers.insert(format!("{key}-1"));

    // Tickets.
    let form = s.get(&format!("/api/v1/projects/{key}/issue-form")).await;
    let type_of = |wanted: &str| -> Value {
        form["types"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["key"] == wanted)
            .unwrap_or_else(|| panic!("no {wanted} type: {form}"))["id"]
            .clone()
    };
    let (epic, story, task) = (type_of("epic"), type_of("story"), type_of("task"));
    s.keep("issueType", &story);
    let today = time::OffsetDateTime::now_utc().date();
    let start = today.saturating_sub(time::Duration::days(10)).to_string();
    let due = today.saturating_add(time::Duration::days(20)).to_string();
    let parent = s
        .post(
            &format!("/api/v1/projects/{key}/issues"),
            json!({"typeId": epic, "summary": format!("{marker} epic")}),
        )
        .await;
    s.keep("parentIssue", &parent["id"]);
    let issue = s
        .post(
            &format!("/api/v1/projects/{key}/issues"),
            json!({"typeId": story, "summary": format!("{marker} story"), "startDate": start, "dueDate": due,
                   "parentId": parent["id"]}),
        )
        .await;
    s.keep("issue", &issue["id"]);
    let issue_key = s.keep("issueKey", &issue["key"]);
    let other = s
        .post(
            &format!("/api/v1/projects/{key}/issues"),
            json!({"typeId": task, "summary": format!("{marker} task")}),
        )
        .await;
    s.keep("otherIssueKey", &other["key"]);

    let comment = s
        .post(
            &format!("/api/v1/issues/{issue_key}/comments"),
            json!({"content": {"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": format!("{marker} comment")}]}]},
                   "visibility": "public"}),
        )
        .await;
    s.keep("comment", &comment["id"]);
    let link = s
        .post(
            &format!("/api/v1/issues/{issue_key}/links"),
            json!({"relation": "blocks", "issue": other["key"]}),
        )
        .await;
    s.keep("link", &link["id"]);
    let entry = s
        .post(
            &format!("/api/v1/issues/{issue_key}/time-entries"),
            json!({"workDate": today.to_string(), "duration": "1h", "comment": format!("{marker} time")}),
        )
        .await;
    s.keep("timeEntry", &entry["id"]);
    s.send(
        Method::PUT,
        &format!("/api/v1/issues/{issue_key}/watch"),
        None,
        200,
    )
    .await;

    // An attachment, its file in the storage.
    let content = format!("{marker} file");
    let attachment = s
        .post(
            &format!("/api/v1/issues/{issue_key}/attachments"),
            json!({"name": format!("{name}.txt"), "size": content.len(), "mediaType": "text/plain"}),
        )
        .await;
    let attachment_id = s.keep("attachment", &attachment["attachment"]["id"]);
    upload(
        api,
        tenant,
        attachment["uploadUrl"].as_str().unwrap(),
        content.into_bytes(),
    )
    .await;
    s.send(
        Method::POST,
        &format!("/api/v1/issues/{issue_key}/attachments/{attachment_id}/uploaded"),
        None,
        200,
    )
    .await;

    // Resources and calendars.
    let calendar = s
        .post(
            "/api/v1/calendars",
            json!({"nameTranslations": {"en": format!("{marker} site"), "fr": format!("{marker} site")}}),
        )
        .await;
    let calendar_id = s.keep("calendar", &calendar["id"]);
    let exception = s
        .post(
            &format!("/api/v1/calendars/{calendar_id}/exceptions"),
            json!({"day": today.saturating_add(time::Duration::days(40)).to_string(), "kind": "non_working", "label": marker}),
        )
        .await;
    s.keep("calendarException", &exception["id"]);
    let resource = s
        .post(
            "/api/v1/resources",
            json!({"kind": "person", "accountId": member.account_id, "jobTitle": marker}),
        )
        .await;
    let resource_id = s.keep("resource", &resource["id"]);
    let absence = s
        .post(
            &format!("/api/v1/resources/{resource_id}/absences"),
            json!({"kind": "leave", "start": today.saturating_add(time::Duration::days(60)).to_string(),
                   "end": today.saturating_add(time::Duration::days(62)).to_string(), "comment": marker}),
        )
        .await;
    s.keep("absence", &absence["id"]);
    let pattern = s
        .post(
            &format!("/api/v1/resources/{resource_id}/capacity-patterns"),
            json!({"effectiveFrom": "2026-01-01", "minutes": [420, 420, 420, 420, 420, 0, 0], "label": marker}),
        )
        .await;
    s.keep("capacityPattern", &pattern["id"]);
    let resource_exception = s
        .post(
            &format!("/api/v1/resources/{resource_id}/exceptions"),
            json!({"day": today.saturating_add(time::Duration::days(41)).to_string(), "kind": "non_working", "label": marker}),
        )
        .await;
    s.keep("resourceException", &resource_exception["id"]);
    let team = s
        .post(
            "/api/v1/teams",
            json!({"nameTranslations": {"en": format!("{marker} team"), "fr": format!("{marker} team")}}),
        )
        .await;
    let team_id = s.keep("team", &team["id"]);
    s.send(
        Method::PUT,
        &format!("/api/v1/teams/{team_id}/members/{resource_id}"),
        None,
        204,
    )
    .await;
    for (kind, path) in [("theme", "/api/v1/themes"), ("myTheme", "/api/v1/me/themes")] {
        let theme = s
            .post(
                path,
                json!({"name": format!("{marker} theme"), "mode": "simple", "corners": "round", "primaryColor": "#336699"}),
            )
            .await;
        s.keep(kind, &theme["id"]);
    }
    let assignment = s
        .post(
            &format!("/api/v1/issues/{issue_key}/assignments"),
            json!({"resourceId": resource_id, "segments": [{"start": start, "end": due, "mode": "hours_per_day", "value": 60}]}),
        )
        .await;
    s.keep("assignment", &assignment["id"]);

    // Scrum.
    let board = s
        .post(
            "/api/v1/boards",
            json!({"nodeId": project_id, "name": format!("{marker} board"), "kind": "scrum",
                   "filter": format!("project = {key} ORDER BY key"),
                   "columns": [{"name": "To do", "statuses": ["todo"]}, {"name": "In progress", "statuses": ["in_progress", "in_review"]},
                               {"name": "Done", "statuses": ["done"]}], "quickFilters": []}),
        )
        .await;
    let board_id = s.keep("board", &board["id"]);
    s.keep("boardColumn", &board["columns"][1]["id"]);
    let sprint = s
        .post(
            &format!("/api/v1/boards/{board_id}/sprints"),
            json!({"name": format!("{marker} sprint")}),
        )
        .await;
    s.keep("sprint", &sprint["id"]);
    let version = s
        .post(
            &format!("/api/v1/nodes/{project_id}/versions"),
            json!({"name": format!("{marker} 1.0")}),
        )
        .await;
    s.keep("version", &version["id"]);
    let other_version = s
        .post(
            &format!("/api/v1/nodes/{project_id}/versions"),
            json!({"name": format!("{marker} 2.0")}),
        )
        .await;
    s.keep("otherVersion", &other_version["id"]);
    // Forced: the absence and the non-working days above fall on a Monday
    // when the suite runs on some days of the week, and an occurrence on
    // one of them would be refused as an overload.
    let series = s
        .post(
            &format!("/api/v1/nodes/{project_id}/recurring-series"),
            json!({"summary": format!("{marker} on call"), "typeId": task, "duration": "1h", "frequency": "weekly",
                   "weekdays": ["mo"], "startsOn": today.to_string(), "resourceIds": [resource_id], "force": true}),
        )
        .await;
    s.keep("series", &series["id"]);

    // Roles, groups, grants.
    let role = s
        .post(
            "/api/v1/tenant/roles",
            json!({"labelTranslations": {"en": format!("{marker} role"), "fr": format!("{marker} role")}, "permissions": ["view", "comment"]}),
        )
        .await;
    let role_id = s.keep("role", &role["id"]);
    let group = s
        .post(
            "/api/v1/tenant/groups",
            json!({"name": format!("{marker} group")}),
        )
        .await;
    let group_id = s.keep("group", &group["id"]);
    s.send(
        Method::PUT,
        &format!("/api/v1/tenant/groups/{group_id}/members/{}", member.account_id),
        None,
        204,
    )
    .await;
    let grant = s
        .post(
            &format!("/api/v1/nodes/{project_id}/grants"),
            json!({"roleId": role_id, "accountId": member.account_id}),
        )
        .await;
    s.keep("grant", &grant["grantId"]);

    // The second member comments on the administrator's ticket: once the
    // worker dispatched it, the administrator has a notification.
    let store = infra::sessions::SessionStore::new(
        api.valkey.clone(),
        api.key_prefix.clone(),
        infra::sessions::SessionLifetime {
            idle: crate::common::session_settings().idle,
            max_age: crate::common::session_settings().max_age,
        },
    );
    let opened = store.create(member.account_id, tenant.id).await.unwrap();
    let response = api
        .anonymous(Method::POST, tenant, &format!("/api/v1/issues/{issue_key}/comments"))
        .header("cookie", format!("mlbpp_session={}", opened.token))
        .header("x-csrf-token", &opened.session.csrf_token)
        .json(&json!({"content": {"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": format!("{marker} reply")}]}]}}))
        .send()
        .await
        .unwrap();
    assert_eq!(
        response.status().as_u16(),
        201,
        "{}",
        response.text().await.unwrap()
    );

    seed_more(&mut s, db, &marker, &key, name).await;
    s.markers.retain(|m| m.len() >= 8);
    Seeded {
        fixture: s.fixture,
        markers: s.markers,
    }
}

/// Puts `bytes` at the storage's upload URL `url` (relative), as a browser.
async fn upload(api: &TestApi, tenant: &SeedTenant, url: &str, bytes: Vec<u8>) {
    let endpoint = std::env::var("TEST_S3_ENDPOINT").unwrap_or_else(|_| "http://127.0.0.1:58333".to_owned());
    let response = api
        .client
        .put(format!("{endpoint}{url}"))
        .header("host", format!("{}.example.test", tenant.slug))
        .body(bytes)
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success(), "upload: {}", response.status());
}

/// Configurations, portals, dashboards, exports and the tenant's settings.
async fn seed_more(s: &mut Seeder<'_>, db: &TestDb, marker: &str, key: &str, name: &str) {
    let _ = db;
    let today = time::OffsetDateTime::now_utc().date();
    let in_30_days = today.saturating_add(time::Duration::days(30)).to_string();
    let project_id = s.fixture["project"].clone();
    let story = s.fixture["issueType"].clone();

    // A project configuration and what it holds.
    let config = s
        .post(
            "/api/v1/project-configs",
            json!({"nameTranslations": {"en": format!("{marker} config"), "fr": format!("{marker} config")}}),
        )
        .await;
    let config_id = s.keep("config", &config["id"]);
    let fields = s
        .get(&format!("/api/v1/project-configs/{config_id}/fields"))
        .await;
    s.keep("field", &fields["items"][0]["id"]);
    let workflows = s
        .get(&format!("/api/v1/project-configs/{config_id}/workflows"))
        .await;
    s.keep("workflow", &workflows["items"][0]["id"]);
    s.keep("status", &workflows["items"][0]["statuses"][0]["id"]);
    s.keep("statusKey", &workflows["items"][0]["statuses"][0]["key"]);
    s.keep("transition", &workflows["items"][0]["transitions"][0]["id"]);
    let automation = s
        .post(
            &format!("/api/v1/project-configs/{config_id}/automations"),
            json!({
                "nameTranslations": {"en": format!("{marker} automation")},
                "trigger": {"kind": "created"},
                "actions": [{"kind": "comment", "text": "Hello"}],
            }),
        )
        .await;
    s.keep("automation", &automation["id"]);
    let screens = s
        .get(&format!("/api/v1/project-configs/{config_id}/screens"))
        .await;
    s.keep("screen", &screens["items"][0]["id"]);
    s.get(&format!("/api/v1/project-configs/{config_id}/issue-types"))
        .await;
    s.send(
        Method::POST,
        &format!("/api/v1/project-configs/{config_id}/draft"),
        None,
        200,
    )
    .await;
    let migration = s
        .send_with(
            Method::POST,
            &format!("/api/v1/project-configs/{config_id}/migrations"),
            Some(json!({})),
            202,
        )
        .await;
    s.keep("migration", &migration["id"]);

    // A source of list values, and a field of the project that it feeds.
    let source = s
        .post(
            "/api/v1/external-sources",
            json!({"name": format!("{marker} sites"), "kind": "csv", "keyField": "code", "labelField": "name"}),
        )
        .await;
    let source_id = s.keep("externalSource", &source["id"]);
    s.send_with(
        Method::PUT,
        &format!("/api/v1/external-sources/{source_id}/file"),
        Some(json!({"content": format!("code,name\nS1,{marker} site\n")})),
        200,
    )
    .await;
    let followed = s.get(&format!("/api/v1/nodes/{project_id}/configuration")).await;
    let followed = followed["id"].as_str().unwrap().to_owned();
    let fed = s
        .post(
            &format!("/api/v1/project-configs/{followed}/fields"),
            json!({"key": "site", "labelTranslations": {"en": format!("{marker} sites")}, "kind": "single_select",
                   "options": {"sourceId": source_id}, "allTypes": true}),
        )
        .await;
    s.keep("sourceField", &fed["id"]);
    s.send_with(
        Method::POST,
        &format!("/api/v1/project-configs/{followed}/publish"),
        Some(json!({})),
        200,
    )
    .await;

    // A portal, published, with a request type, an invitation, a logo and a
    // request (made by the administrator, who reaches every portal).
    let slug = format!("iso-{name}");
    let portal = s
        .post(
            "/api/v1/portals",
            json!({"name": format!("{marker} portal"), "slug": slug, "projectId": project_id, "visibility": "public", "anonymousEnabled": true}),
        )
        .await;
    let portal_id = s.keep("portal", &portal["id"]);
    s.keep("portalSlug", &json!(slug));
    s.markers.insert(slug.clone());
    let request_type = s
        .post(
            &format!("/api/v1/portals/{portal_id}/request-types"),
            json!({"nameTranslations": {"en": format!("{marker} question"), "fr": format!("{marker} question")}, "icon": "help",
                   "issueTypeId": story, "fields": [{"builtin": "summary", "required": true}, {"builtin": "description"}, {"fieldId": fed["id"]}]}),
        )
        .await;
    let request_type_id = s.keep("requestType", &request_type["id"]);
    s.send_with(
        Method::PUT,
        &format!("/api/v1/portals/{portal_id}/publication"),
        Some(json!({"published": true})),
        200,
    )
    .await;
    let invitation = s
        .post(
            &format!("/api/v1/portals/{portal_id}/invitations"),
            json!({"email": format!("portal-{name}@client.example")}),
        )
        .await;
    s.keep("portalInvitation", &invitation["id"]);
    let logo = s
        .post(
            &format!("/api/v1/portals/{portal_id}/logos"),
            json!({"size": 68, "mediaType": "image/png"}),
        )
        .await;
    s.keep("logo", &logo["logo"]["id"]);
    let request = s
        .post(
            &format!("/api/v1/portal/{slug}/requests"),
            json!({"requestTypeId": request_type_id, "summary": format!("{marker} request")}),
        )
        .await;
    let request_key = s.keep("requestKey", &request["key"]);
    let request_attachment = s
        .post(
            &format!("/api/v1/portal/{slug}/requests/{request_key}/attachments"),
            json!({"name": "error.txt", "size": 16, "mediaType": "text/plain"}),
        )
        .await;
    s.keep("requestAttachment", &request_attachment["attachment"]["id"]);

    // Dashboards, filters, reference items, exports, bulk actions.
    let dashboard = s
        .post(
            "/api/v1/dashboards",
            json!({"name": format!("{marker} dashboard")}),
        )
        .await;
    let dashboard_id = s.keep("dashboard", &dashboard["id"]);
    let with_gadget = s
        .send_with(
            Method::POST,
            &format!("/api/v1/dashboards/{dashboard_id}/gadgets"),
            Some(json!({"kind": "my_tickets"})),
            201,
        )
        .await;
    s.keep("gadget", &with_gadget["gadgets"][0]["id"]);
    let shared = s
        .send_with(
            Method::POST,
            &format!("/api/v1/dashboards/{dashboard_id}/shares"),
            Some(json!({"target": "organization", "role": "viewer"})),
            201,
        )
        .await;
    s.keep("dashboardShare", &shared["shares"][0]["id"]);
    let filter = s
        .post(
            "/api/v1/saved-filters",
            json!({"name": format!("{marker} filter"), "query": format!("project = {key}")}),
        )
        .await;
    s.keep("savedFilter", &filter["id"]);
    let item = s
        .post(
            "/api/v1/reference-items",
            json!({"code": format!("REF-{}", name.to_uppercase()), "labelTranslations": {"en": marker, "fr": marker}, "quantity": 3}),
        )
        .await;
    s.keep("referenceItem", &item["id"]);
    let export = s
        .post(
            "/api/v1/exports",
            json!({"query": format!("project = {key}"), "columns": ["key", "summary"]}),
        )
        .await;
    s.keep("listExport", &export["id"]);
    let personal = s.send(Method::POST, "/api/v1/me/exports", None, 202).await;
    s.keep("personalExport", &personal["id"]);
    let whole = s.send(Method::POST, "/api/v1/tenant/exports", None, 202).await;
    s.keep("tenantExport", &whole["id"]);
    let connection = s
        .post(
            "/api/v1/import-connections",
            json!({"system": "jira", "name": format!("{marker} source"), "site": "https://jira.invalid",
                   "login": "source@example.test", "token": "isolation"}),
        )
        .await;
    let connection_id = s.keep("importConnection", &connection["id"]);
    let import = s
        .post(
            "/api/v1/imports",
            json!({"connectionId": connection_id,
                   "projects": [{"id": "1", "key": "SRC", "name": format!("{marker} source project")}]}),
        )
        .await;
    s.keep("import", &import["import"]["id"]);
    let issue = s.fixture["issue"].clone();
    let bulk = s
        .send(
            Method::POST,
            "/api/v1/bulk-actions",
            Some(
                json!({"selection": {"issueIds": [issue]}, "action": {"kind": "modify", "priority": "high"}}),
            ),
            200,
        )
        .await;
    s.keep("bulkAction", &bulk["id"]);

    // The tenant's settings and the administrator's own.
    let invitation = s
        .post(
            "/api/v1/tenant/invitations",
            json!({"email": format!("invited-{name}@example.test"), "accountType": "internal", "tenantRole": "member"}),
        )
        .await;
    s.keep("invitation", &invitation["id"]);
    let client = s
        .post(
            "/api/v1/tenant/oauth-clients",
            json!({"name": format!("{marker} client"), "redirectUris": ["https://app.example/callback"], "kind": "public"}),
        )
        .await;
    s.keep("oauthClient", &client["client"]["id"]);
    let provider = s
        .post(
            "/api/v1/tenant/oidc-providers",
            json!({"displayName": format!("{marker} sso"), "issuer": testkit::oidc_issuer(), "clientId": format!("mlbpp-{name}"),
                   "clientSecret": "test-only-client-secret", "enabled": false}),
        )
        .await;
    s.keep("oidcProvider", &provider["id"]);
    let service = s
        .post(
            "/api/v1/tenant/service-accounts",
            json!({"name": format!("{marker} robot"), "description": marker}),
        )
        .await;
    let service_id = s.keep("serviceAccount", &service["id"]);
    let service_token = s
        .post(
            &format!("/api/v1/tenant/service-accounts/{service_id}/tokens"),
            json!({"name": format!("{marker} token"), "scopes": ["tickets:read"], "expiresOn": in_30_days}),
        )
        .await;
    s.keep("serviceToken", &service_token["token"]["id"]);
    let token = s
        .post(
            "/api/v1/me/api-tokens",
            json!({"name": format!("{marker} script"), "scopes": ["tickets:read"], "expiresOn": in_30_days}),
        )
        .await;
    s.keep("apiToken", &token["token"]["id"]);
    let sessions = s.get("/api/v1/me/sessions").await;
    s.keep("session", &sessions[0]["id"]);
    s.send(
        Method::POST,
        "/api/v1/oauth/authorization",
        Some(json!({"request": {"client_id": client["client"]["clientId"], "redirect_uri": "https://app.example/callback",
                     "response_type": "code", "scope": "tickets:read", "state": "isolation",
                     // RFC 7636's example challenge: the verifier is never used.
                     "code_challenge": "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM", "code_challenge_method": "S256"},
                    "approve": true})),
        200,
    )
    .await;
    let grants = s.get("/api/v1/me/oauth-grants").await;
    s.keep("oauthGrant", &grants[0]["id"]);
}

/// An API token of a tenant-admin service account of `tenant`, holding
/// every scope of the contract.
pub async fn admin_token(api: &TestApi, tenant: &SeedTenant) -> String {
    let mut s = Seeder {
        api,
        tenant,
        fixture: Fixture::new(),
        markers: BTreeSet::new(),
        if_match: false,
    };
    let account = s
        .post(
            "/api/v1/tenant/service-accounts",
            json!({"name": "isolation admin", "tenantRole": "tenant_admin"}),
        )
        .await;
    let expires = time::OffsetDateTime::now_utc()
        .date()
        .saturating_add(time::Duration::days(30))
        .to_string();
    let token = s
        .post(
            &format!("/api/v1/tenant/service-accounts/{}/tokens", account["id"].as_str().unwrap()),
            json!({"name": "isolation", "expiresOn": expires, "scopes": [
                "tickets:read", "tickets:write", "projects:read", "projects:write", "workload:read", "workload:write",
                "time:read", "time:write", "dashboards:read", "dashboards:write", "notifications:read",
                "notifications:write", "admin"]}),
        )
        .await;
    token["value"].as_str().unwrap().to_owned()
}
