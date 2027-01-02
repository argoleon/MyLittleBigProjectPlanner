//! Integration tests of real time (L05-US08) on real PostgreSQL and Valkey,
//! two API instances sharing them and the worker's queue running: a change
//! made through one instance reaches, within seconds, the browsers that
//! follow the ticket on the other; never those who do not see its project,
//! nor another tenant; new notifications reach their recipient only; a
//! browser that comes back resumes where it was, or is told to read
//! everything again; no stream without a session. A Gantt (L12-US06)
//! hears of its project's tickets rescheduled, and of a dependency added
//! or its lag changed from either end, with the ticket's project. A
//! dashboard changed (L14-US04) reaches the browsers of its tenant, by id
//! only. A background bulk action moving on (L15-US05) reaches its
//! requester's browsers only. Whatever changes the workload (L18-US02) is
//! told to the browsers of its tenant by its days only, once for a burst.

#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use common::{TestApi, json, multi};
use fred::prelude::StreamsInterface;
use infra::accounts::TenantRole;
use infra::uuid::Uuid;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};

type Session = (String, String);

async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
    json(request.send().await.unwrap()).await
}

fn admin(api: &TestApi, tenant: &SeedTenant, method: Method, path: &str) -> reqwest::RequestBuilder {
    api.request(method, tenant, path).header("accept-language", "en")
}

async fn member(db: &TestDb, api: &TestApi, tenant: &SeedTenant) -> (Uuid, Session) {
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
    (account, (opened.token, opened.session.csrf_token))
}

async fn grant(db: &TestDb, api: &TestApi, tenant: &SeedTenant, node: &str, label: &str, account: Uuid) {
    let role: Uuid =
        infra::sqlx::query_scalar("SELECT id FROM role WHERE tenant_id = $1 AND label ->> 'en' = $2")
            .bind(tenant.id)
            .bind(label)
            .fetch_one(&db.owner_pool)
            .await
            .unwrap();
    let path = format!("/api/v1/nodes/{node}/grants");
    let (status, granted) =
        send(admin(api, tenant, Method::POST, &path).json(&json!({"roleId": role, "accountId": account})))
            .await;
    assert_eq!(status, 201, "{granted}");
}

/// The project PLAT with the story PLAT-1; the project's id.
async fn plat(api: &TestApi, tenant: &SeedTenant) -> String {
    project(api, tenant, "PLAT").await
}

/// The project `code` with the story `<code>-1`; the project's id.
async fn project(api: &TestApi, tenant: &SeedTenant, code: &str) -> String {
    let body = json!({"type": "project", "name": format!("Project {code}"), "key": code});
    let (status, node) = send(admin(api, tenant, Method::POST, "/api/v1/nodes").json(&body)).await;
    assert_eq!(status, 201, "{node}");
    let (_, form) = send(admin(
        api,
        tenant,
        Method::GET,
        &format!("/api/v1/projects/{code}/issue-form"),
    ))
    .await;
    let story = form["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["key"] == "story")
        .unwrap()["id"]
        .clone();
    let (status, created) = send(
        admin(
            api,
            tenant,
            Method::POST,
            &format!("/api/v1/projects/{code}/issues"),
        )
        .json(
            &json!({"typeId": story, "summary": "OIDC", "startDate": "2027-03-01", "dueDate": "2027-03-12"}),
        ),
    )
    .await;
    assert_eq!(status, 201, "{created}");
    node["id"].as_str().unwrap().to_owned()
}

/// Runs the queued jobs (dispatches, signals, emails) as the worker does.
async fn run_jobs(api: &TestApi, db: &TestDb) {
    let jobs = worker::jobs::Jobs {
        mailer: infra::email::Mailer::new(
            &infra::config::Secret::new(testkit::smtp_url()),
            "Planner <noreply@example.org>",
        )
        .unwrap(),
        exports: infra::exports::ExportStore::new(api.valkey.clone(), api.key_prefix.clone()),
        storage: None,
        clamav: None,
        public_url: None,
        events: Some(infra::events::EventLog::new(
            api.valkey.clone(),
            api.key_prefix.clone(),
        )),
        automation_runs_per_hour: domain::automation::DEFAULT_RUNS_PER_HOUR,
    };
    let runner = worker::jobs::JobRunner::new(db.app_pool.clone());
    while runner.next_batch(&jobs).await == worker::Batch::Processed {}
}

/// An event of the stream.
#[derive(Debug, Clone, PartialEq)]
struct Sse {
    id: Option<String>,
    event: String,
    data: Value,
}

/// A browser following `/api/v1/events`.
struct Follower {
    response: reqwest::Response,
    buffer: String,
}

impl Follower {
    async fn open(
        api: &TestApi,
        tenant: &SeedTenant,
        session: &Session,
        last_event_id: Option<&str>,
    ) -> (u16, Option<Self>) {
        let mut request = api
            .anonymous(Method::GET, tenant, "/api/v1/events")
            .header("cookie", format!("mlbpp_session={}", session.0))
            .header("accept", "text/event-stream");
        if let Some(id) = last_event_id {
            request = request.header("last-event-id", id);
        }
        let response = request.send().await.unwrap();
        let status = response.status().as_u16();
        if status != 200 {
            return (status, None);
        }
        assert!(
            response.headers()["content-type"]
                .to_str()
                .unwrap()
                .starts_with("text/event-stream")
        );
        (
            status,
            Some(Self {
                response,
                buffer: String::new(),
            }),
        )
    }

    /// The next event (comments skipped), if one comes within `wait`.
    async fn next(&mut self, wait: Duration) -> Option<Sse> {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            if let Some(end) = self.buffer.find("\n\n") {
                let block: String = self.buffer.drain(..end + 2).collect();
                let (mut id, mut event, mut data) = (None, String::from("message"), String::new());
                for line in block.lines() {
                    if let Some(value) = line.strip_prefix("id:") {
                        id = Some(value.trim().to_owned());
                    } else if let Some(value) = line.strip_prefix("event:") {
                        event = value.trim().to_owned();
                    } else if let Some(value) = line.strip_prefix("data:") {
                        data.push_str(value.trim());
                    }
                }
                if data.is_empty() {
                    continue;
                }
                return Some(Sse {
                    id,
                    event,
                    data: serde_json::from_str(&data).unwrap(),
                });
            }
            let chunk = tokio::time::timeout_at(deadline, self.response.chunk())
                .await
                .ok()?
                .unwrap()?;
            self.buffer.push_str(&String::from_utf8_lossy(&chunk));
        }
    }

    /// The next event, which must come.
    async fn expect(&mut self) -> Sse {
        self.next(Duration::from_secs(10))
            .await
            .expect("an event within 10 s")
    }
}

#[tokio::test]
async fn a_change_on_one_instance_reaches_those_who_see_it_on_the_other() {
    let db = TestDb::new().await;
    let first = common::start(&db, multi()).await;
    let second = common::another_instance(&db, &first).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let project = plat(&first, a).await;
    let (hugo, hugo_session) = member(&db, &first, a).await;
    grant(&db, &first, a, &project, "Contributor", hugo).await;
    let (_, outsider_session) = member(&db, &first, a).await;
    let (_, beta_session) = member(&db, &first, b).await;
    run_jobs(&first, &db).await;

    // Three browsers follow on the second instance.
    let (_, hugo_follows) = Follower::open(&second, a, &hugo_session, None).await;
    let mut hugo_follows = hugo_follows.unwrap();
    let ready = hugo_follows.expect().await;
    assert_eq!(ready.event, "ready");
    let ready_id = ready.id.unwrap();
    let mut outsider = Follower::open(&second, a, &outsider_session, None)
        .await
        .1
        .unwrap();
    assert_eq!(outsider.expect().await.event, "ready");
    let mut beta = Follower::open(&second, b, &beta_session, None).await.1.unwrap();
    assert_eq!(beta.expect().await.event, "ready");

    // The admin starts PLAT-1 through the first instance; the worker dispatches it.
    let (_, transitions) = send(admin(&first, a, Method::GET, "/api/v1/issues/PLAT-1/transitions")).await;
    let start = transitions
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Start")
        .unwrap()["id"]
        .clone();
    let (status, _) = send(
        admin(&first, a, Method::POST, "/api/v1/issues/PLAT-1/transitions")
            .header("if-match", "*")
            .json(&json!({"transitionId": start})),
    )
    .await;
    assert_eq!(status, 200);
    let changed = tokio::time::Instant::now();
    run_jobs(&first, &db).await;
    let signal = hugo_follows.expect().await;
    assert!(changed.elapsed() < Duration::from_secs(5), "within seconds");
    assert_eq!(signal.event, "issue");
    assert_eq!(
        (
            &signal.data["issueKey"],
            &signal.data["kind"],
            &signal.data["actorId"]
        ),
        (
            &json!("PLAT-1"),
            &json!("issue.transitioned"),
            &json!(first.session(a).member.account_id)
        )
    );
    // A signal, no data: the ticket and its project (L12-US06), nothing of its fields.
    assert!(signal.data.get("recipients").is_none() && signal.data.get("summary").is_none());
    assert_eq!(signal.data["projectId"], json!(project));
    let change_id = signal.id.unwrap();

    // The admin mentions Hugo: the ticket changes, and Hugo has a notification.
    let mention = json!({"content": {"type": "doc", "content": [{"type": "paragraph", "content": [
        {"type": "mention", "attrs": {"id": hugo, "label": "Hugo"}}, {"type": "text", "text": " look"}
    ]}]}});
    let (status, _) =
        send(admin(&first, a, Method::POST, "/api/v1/issues/PLAT-1/comments").json(&mention)).await;
    assert_eq!(status, 201);
    run_jobs(&first, &db).await;
    let mut seen = [hugo_follows.expect().await, hugo_follows.expect().await];
    seen.sort_by(|x, y| x.event.cmp(&y.event));
    assert_eq!(
        seen.iter()
            .map(|e| (e.event.as_str(), e.data["kind"].clone()))
            .collect::<Vec<_>>(),
        [
            ("issue", json!("comment.created")),
            ("notifications", Value::Null)
        ]
    );

    // The others got nothing.
    assert_eq!(
        outsider.next(Duration::from_secs(2)).await,
        None,
        "does not see the project"
    );
    assert_eq!(beta.next(Duration::from_secs(1)).await, None, "another tenant");

    // Hugo comes back after a cut: resumes from the last event he saw.
    drop(hugo_follows);
    let mut back = Follower::open(&first, a, &hugo_session, Some(&ready_id))
        .await
        .1
        .unwrap();
    assert_eq!(back.expect().await.event, "ready");
    let replayed = back.expect().await;
    assert_eq!(
        (replayed.id.as_deref(), replayed.event.as_str()),
        (Some(change_id.as_str()), "issue")
    );
}

#[tokio::test]
async fn a_browser_too_far_behind_reads_everything_again_and_none_follows_without_a_session() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    plat(&api, a).await;
    let log = infra::events::EventLog::new(api.valkey.clone(), api.key_prefix.clone());
    let admin_session = (api.session(a).token.clone(), api.session(a).csrf_token.clone());
    // Something in the log already, so the browser starts after it.
    run_jobs(&api, &db).await;
    let mut first = Follower::open(&api, a, &admin_session, None).await.1.unwrap();
    let old = first.expect().await.id.unwrap();
    drop(first);
    for _ in 0..3 {
        let (status, _) = send(
            admin(&api, a, Method::PATCH, "/api/v1/issues/PLAT-1")
                .header("if-match", "*")
                .json(&json!({"summary": format!("OIDC {}", Uuid::now_v7())})),
        )
        .await;
        assert_eq!(status, 200);
    }
    run_jobs(&api, &db).await;
    // The log was trimmed meanwhile (a busy tenant).
    let _: i64 = api.valkey.xtrim(log.key(a.id), ("MAXLEN", 1)).await.unwrap();
    let mut back = Follower::open(&api, a, &admin_session, Some(&old))
        .await
        .1
        .unwrap();
    assert_eq!(back.expect().await.event, "resync");
    assert_eq!(back.expect().await.event, "issue", "then what is still there");

    // An id that is not one is ignored: the stream starts now.
    let mut odd = Follower::open(&api, a, &admin_session, Some("not-an-id"))
        .await
        .1
        .unwrap();
    assert_eq!(odd.expect().await.event, "ready");

    let (status, _) = Follower::open(&api, a, &("nope".to_owned(), String::new()), None).await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn a_gantt_hears_of_its_projects_tickets_rescheduled_and_of_their_dependencies_from_both_ends() {
    let db = TestDb::new().await;
    let first = common::start(&db, multi()).await;
    let second = common::another_instance(&db, &first).await;
    let a = &db.tenant_a;
    let plat = project(&first, a, "PLAT").await;
    project(&first, a, "CRM").await;
    // Hugo sees PLAT only.
    let (hugo, hugo_session) = member(&db, &first, a).await;
    grant(&db, &first, a, &plat, "Contributor", hugo).await;
    run_jobs(&first, &db).await;
    let mut hugo_follows = Follower::open(&second, a, &hugo_session, None).await.1.unwrap();
    assert_eq!(hugo_follows.expect().await.event, "ready");
    let expect_on_plat = |signal: &Sse, kind: &str| {
        assert_eq!(signal.event, "issue");
        assert_eq!(
            (
                &signal.data["kind"],
                &signal.data["issueKey"],
                &signal.data["projectId"]
            ),
            (&json!(kind), &json!("PLAT-1"), &json!(plat)),
            "{signal:?}"
        );
    };

    // PLAT-1 rescheduled: its project's Gantt hears of it.
    let (_, ticket) = send(admin(&first, a, Method::GET, "/api/v1/issues/PLAT-1")).await;
    let body = json!({"startDate": "2027-03-08", "dueDate": "2027-03-19", "shift": "none", "force": false});
    let (status, saved) = send(
        admin(&first, a, Method::POST, "/api/v1/issues/PLAT-1/reschedule")
            .header("if-match", format!("\"{}\"", ticket["version"]))
            .json(&body),
    )
    .await;
    assert_eq!(status, 200, "{saved}");
    run_jobs(&first, &db).await;
    expect_on_plat(&hugo_follows.expect().await, "issue.updated");

    // CRM-1 blocks PLAT-1: Hugo hears of PLAT-1's end only, added then its lag changed.
    let (_, plat_1) = send(admin(&first, a, Method::GET, "/api/v1/issues/PLAT-1")).await;
    let (status, link) = send(
        admin(&first, a, Method::POST, "/api/v1/issues/CRM-1/links")
            .json(&json!({"relation": "blocks", "issue": plat_1["id"], "lagDays": 0})),
    )
    .await;
    assert_eq!(status, 201, "{link}");
    run_jobs(&first, &db).await;
    expect_on_plat(&hugo_follows.expect().await, "issue.linked");
    let path = format!("/api/v1/issues/CRM-1/links/{}", link["id"].as_str().unwrap());
    let (status, changed) = send(admin(&first, a, Method::PATCH, &path).json(&json!({"lagDays": 2}))).await;
    assert_eq!(status, 200, "{changed}");
    run_jobs(&first, &db).await;
    expect_on_plat(&hugo_follows.expect().await, "issue.link_changed");
    assert_eq!(
        hugo_follows.next(Duration::from_secs(2)).await,
        None,
        "nothing of CRM-1, a project he does not see"
    );
}

#[tokio::test]
async fn a_dashboard_changed_reaches_the_browsers_of_its_tenant_by_its_id_only() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let (_, lucas) = member(&db, &api, a).await;
    let (_, camille) = member(&db, &api, a).await;
    let (_, beta) = member(&db, &api, b).await;
    let by = |session: &Session, method: Method, path: &str| {
        api.anonymous(method, a, path)
            .header("cookie", format!("mlbpp_session={}", session.0))
            .header("x-csrf-token", &session.1)
    };
    let (status, board) =
        send(by(&lucas, Method::POST, "/api/v1/dashboards").json(&json!({"name": "Cockpit"}))).await;
    assert_eq!(status, 201, "{board}");
    let id = board["id"].as_str().unwrap().to_owned();
    run_jobs(&api, &db).await;

    let mut follows = Follower::open(&api, a, &camille, None).await.1.unwrap();
    assert_eq!(follows.expect().await.event, "ready");
    let mut other = Follower::open(&api, b, &beta, None).await.1.unwrap();
    assert_eq!(other.expect().await.event, "ready");

    let (status, shared) = send(
        by(&lucas, Method::POST, &format!("/api/v1/dashboards/{id}/shares"))
            .header("if-match", "*")
            .json(&json!({"target": "organization", "role": "viewer"})),
    )
    .await;
    assert_eq!(status, 201, "{shared}");
    let (status, _) = send(
        by(&lucas, Method::POST, &format!("/api/v1/dashboards/{id}/gadgets"))
            .header("if-match", "*")
            .json(&json!({"kind": "my_tickets"})),
    )
    .await;
    assert_eq!(status, 201);
    run_jobs(&api, &db).await;
    // Published by the queue's jobs, in any order.
    let mut kinds = Vec::new();
    for _ in 0..2 {
        let signal = follows.expect().await;
        assert_eq!(signal.event, "dashboard");
        assert_eq!(
            (
                &signal.data["dashboardId"],
                &signal.data["actorId"],
                &signal.data["issueId"]
            ),
            (&json!(id), &Value::Null, &Value::Null)
        );
        kinds.push(signal.data["kind"].as_str().unwrap().to_owned());
    }
    kinds.sort();
    assert_eq!(kinds, ["dashboard.shared", "dashboard.updated"]);
    assert_eq!(other.next(Duration::from_secs(1)).await, None, "another tenant");
}

/// [`run_jobs`], the ones that wait a moment after the change included.
async fn run_all_jobs(api: &TestApi, db: &TestDb, tenant: &SeedTenant) {
    for _ in 0..4 {
        let mut tx = infra::db::begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
        infra::sqlx::query("UPDATE job SET run_at = now() WHERE run_at > now()")
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        run_jobs(api, db).await;
    }
}

/// The next `workload` signal, whatever comes before it.
async fn workload(follower: &mut Follower) -> Value {
    loop {
        let signal = follower.expect().await;
        if signal.event == "workload" {
            return signal.data;
        }
    }
}

#[tokio::test]
async fn a_workload_change_is_told_by_its_days_only_whatever_changes_it() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let node = project(&api, a, "PLAT").await;
    let write = async |method: Method, path: String, body: Value| {
        let request = admin(&api, a, method, &path).header("if-match", "*");
        let request = if body.is_null() {
            request
        } else {
            request.json(&body)
        };
        let (status, answer) = send(request).await;
        assert!((200..300).contains(&status), "{path}: {status} {answer}");
        answer
    };
    let camille = write(
        Method::POST,
        "/api/v1/resources".to_owned(),
        json!({"kind": "generic", "displayName": "Camille Martin"}),
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let form = write(
        Method::GET,
        "/api/v1/projects/PLAT/issue-form".to_owned(),
        Value::Null,
    )
    .await;
    let task = form["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["key"] == "task")
        .unwrap()["id"]
        .clone();
    // PLAT-2, without dates: its assignments go anywhere.
    write(
        Method::POST,
        "/api/v1/projects/PLAT/issues".to_owned(),
        json!({"typeId": task, "summary": "Migration"}),
    )
    .await;
    // A Monday three weeks from now, always within the horizon kept.
    let today = time::OffsetDateTime::now_utc().date();
    let monday = today + time::Duration::days(21 - i64::from(today.weekday().number_days_from_monday()));
    let day = |n: i64| (monday + time::Duration::days(n)).to_string();
    run_all_jobs(&api, &db, a).await;

    // Neither project nor role: the member does not see PLAT.
    let (_, outsider) = member(&db, &api, a).await;
    let (_, beta) = member(&db, &api, b).await;
    let mut follows = Follower::open(&api, a, &outsider, None).await.1.unwrap();
    assert_eq!(follows.expect().await.event, "ready");
    let mut other = Follower::open(&api, b, &beta, None).await.1.unwrap();
    assert_eq!(other.expect().await.event, "ready");

    // An assignment made then moved to the next week: a burst, told once.
    let assignment = write(
        Method::POST,
        "/api/v1/issues/PLAT-2/assignments".to_owned(),
        json!({"resourceId": camille, "segments": [
            {"start": day(0), "end": day(1), "mode": "hours_per_day", "value": 60}
        ]}),
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    write(
        Method::PUT,
        format!("/api/v1/assignments/{assignment}"),
        json!({"provisional": false, "segments": [
            {"start": day(7), "end": day(8), "mode": "hours_per_day", "value": 60}
        ]}),
    )
    .await;
    run_all_jobs(&api, &db, a).await;
    let told = follows.expect().await;
    assert_eq!(
        (told.event.as_str(), &told.data["from"], &told.data["until"]),
        ("workload", &json!(day(0)), &json!(day(13)))
    );
    // Nothing of the project, the ticket, the resource or who did it.
    let told = told.data.to_string();
    for hidden in [
        node.as_str(),
        "PLAT",
        &assignment,
        &camille,
        &api.session(a).member.account_id.to_string(),
    ] {
        assert!(!told.contains(hidden), "{hidden} in {told}");
    }
    assert_eq!(follows.next(Duration::from_secs(1)).await, None, "told once");

    // A day off, then a capacity period.
    write(
        Method::POST,
        format!("/api/v1/resources/{camille}/absences"),
        json!({"kind": "leave", "start": day(1), "end": day(1)}),
    )
    .await;
    run_all_jobs(&api, &db, a).await;
    let told = workload(&mut follows).await;
    assert_eq!((&told["from"], &told["until"]), (&json!(day(0)), &json!(day(6))));
    write(
        Method::POST,
        format!("/api/v1/resources/{camille}/capacity-patterns"),
        json!({"effectiveFrom": day(7), "minutes": [420, 420, 0, 420, 420, 0, 0]}),
    )
    .await;
    run_all_jobs(&api, &db, a).await;
    let told = workload(&mut follows).await;
    assert_eq!(told["from"], day(7));

    // A day closed for the whole organization.
    let calendars = write(Method::GET, "/api/v1/calendars".to_owned(), Value::Null).await;
    let organization = calendars["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "tenant")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    write(
        Method::POST,
        format!("/api/v1/calendars/{organization}/exceptions"),
        json!({"day": day(9), "kind": "non_working"}),
    )
    .await;
    run_all_jobs(&api, &db, a).await;
    let told = workload(&mut follows).await;
    assert_eq!((&told["from"], &told["until"]), (&json!(day(7)), &json!(day(13))));

    // The assignment deleted.
    write(
        Method::DELETE,
        format!("/api/v1/assignments/{assignment}"),
        Value::Null,
    )
    .await;
    run_all_jobs(&api, &db, a).await;
    let told = workload(&mut follows).await;
    assert_eq!((&told["from"], &told["until"]), (&json!(day(7)), &json!(day(13))));

    // A recurring series that loads her.
    write(
        Method::POST,
        format!("/api/v1/nodes/{node}/recurring-series"),
        json!({"summary": "On call", "typeId": task, "duration": "1h", "frequency": "weekly",
               "startsOn": day(0), "resourceIds": [camille]}),
    )
    .await;
    run_all_jobs(&api, &db, a).await;
    let told = workload(&mut follows).await;
    assert!(told["from"].as_str().unwrap() <= day(0).as_str(), "{told}");
    assert!(told["until"].as_str().unwrap() > day(13).as_str(), "{told}");

    assert_eq!(other.next(Duration::from_secs(1)).await, None, "another tenant");
}

#[tokio::test]
async fn a_bulk_action_moving_on_reaches_its_requester_only() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let (lucas_id, lucas) = member(&db, &api, a).await;
    let (_, camille) = member(&db, &api, a).await;
    let mut requester = Follower::open(&api, a, &lucas, None).await.1.unwrap();
    assert_eq!(requester.expect().await.event, "ready");
    let mut other = Follower::open(&api, a, &camille, None).await.1.unwrap();
    assert_eq!(other.expect().await.event, "ready");

    // As the worker publishes it (`infra::bulk_actions`).
    let bulk = infra::id::new_id();
    let log = infra::events::EventLog::new(api.valkey.clone(), api.key_prefix.clone());
    for kind in ["bulk.progressed", "bulk.completed"] {
        let signal = infra::events::Signal {
            topic: infra::events::Topic::Bulk,
            kind: Some(kind.to_owned()),
            issue_id: None,
            issue_key: None,
            project_id: None,
            actor_id: Some(lucas_id),
            recipients: vec![lucas_id],
            dashboard_id: None,
            bulk_id: Some(bulk),
            from: None,
            until: None,
        };
        log.append(a.id, &signal).await.unwrap();
    }
    for kind in ["bulk.progressed", "bulk.completed"] {
        let signal = requester.expect().await;
        assert_eq!(signal.event, "bulk");
        assert_eq!(
            (&signal.data["bulkId"], &signal.data["kind"]),
            (&json!(bulk), &json!(kind))
        );
    }
    assert_eq!(
        other.next(Duration::from_secs(1)).await,
        None,
        "another member's bulk action"
    );
}

#[tokio::test]
async fn an_account_follows_so_many_streams_at_once() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let (_, hugo) = member(&db, &api, a).await;
    let (_, camille) = member(&db, &api, a).await;
    let mut open = Vec::new();
    for _ in 0..20 {
        let (status, follower) = Follower::open(&api, a, &hugo, None).await;
        assert_eq!(status, 200);
        open.extend(follower);
    }
    assert_eq!(Follower::open(&api, a, &hugo, None).await.0, 429);
    assert_eq!(
        Follower::open(&api, a, &camille, None).await.0,
        200,
        "the others follow theirs"
    );

    // A stream closed leaves its place.
    open.pop();
    let mut status = 429;
    for _ in 0..50 {
        status = Follower::open(&api, a, &hugo, None).await.0;
        if status == 200 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(status, 200);
}

#[tokio::test]
async fn a_browser_that_missed_too_much_reads_everything_again_without_a_replay() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let log = infra::events::EventLog::new(api.valkey.clone(), api.key_prefix.clone());
    let session = (api.session(a).token.clone(), api.session(a).csrf_token.clone());
    let signal = infra::events::Signal {
        topic: infra::events::Topic::Dashboard,
        kind: Some("dashboard.updated".to_owned()),
        issue_id: None,
        issue_key: None,
        project_id: None,
        actor_id: None,
        recipients: Vec::new(),
        dashboard_id: Some(Uuid::now_v7()),
        bulk_id: None,
        from: None,
        until: None,
    };
    let old = log.append(a.id, &signal).await.unwrap();
    let mut last = String::new();
    for _ in 0..1_001 {
        last = log.append(a.id, &signal).await.unwrap();
    }
    let mut back = Follower::open(&api, a, &session, Some(&old)).await.1.unwrap();
    let first = back.expect().await;
    assert_eq!((first.event.as_str(), first.id), ("resync", Some(last)));
    assert_eq!(back.next(Duration::from_millis(500)).await, None, "no replay");
}
