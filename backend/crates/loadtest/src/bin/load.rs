//! The load scenarios (L17-US01-T02), with Goose: members of the generated
//! tenant, each with their own API token, search, read tickets and boards,
//! look at the heatmap, change tickets, log time and assign resources (the
//! overload checked), while a probe changes a ticket now and then and
//! waits for the figures of its project. The run fails when a target of
//! §19 is missed.
//!
//! Goose's own options set the load: `--users`, `--increase-rate`,
//! `--run-time`, `--report-file`…. The rest comes from the environment:
//!
//! - `LOADTEST_MANIFEST`: the manifest `seed` wrote;
//! - `LOADTEST_BASE_URL`: the application, such as `https://localhost`;
//! - `LOADTEST_TENANT`: the tenant of the manifest (its first by default);
//! - `LOADTEST_INSECURE=1`: accept a self-signed certificate;
//! - `LOADTEST_CONNECT_TO`: `host:port` to connect to instead of the base
//!   URL's host, which stays in the requests (curl's `--connect-to`), such
//!   as `traefik:443` on the stack's network;
//! - `LOADTEST_SUMMARY`: where to write the report (Markdown), besides the
//!   standard output;
//! - `LOADTEST_THINK_TIME`: how long a member waits between two requests,
//!   `MIN-MAX` in seconds (5-15 by default).

use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use goose::prelude::*;
use loadtest::load::{
    AGGREGATE_P95_MS, Check, HEATMAP_ALL, Plan, THINK_TIME, from_the_api, percentile_us, report,
    segment_days, think_time,
};
use loadtest::manifest::Manifest;
use loadtest::rng::Rng;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use serde_json::{Value, json};

static PLAN: OnceLock<Plan> = OnceLock::new();
static INSECURE: OnceLock<bool> = OnceLock::new();
/// The base URL's host name, and the address to reach it at.
static ROUTE: OnceLock<(String, SocketAddr)> = OnceLock::new();

fn plan() -> &'static Plan {
    PLAN.get().expect("the plan is set before the attack")
}

/// A client sending `token` with every request (a token that is not a
/// header value goes without, and the API refuses it).
fn client(token: &str) -> reqwest::ClientBuilder {
    let mut headers = HeaderMap::new();
    if let Ok(bearer) = HeaderValue::from_str(&format!("Bearer {token}")) {
        headers.insert(AUTHORIZATION, bearer);
    }
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    let builder = reqwest::Client::builder()
        .default_headers(headers)
        .danger_accept_invalid_certs(*INSECURE.get().unwrap_or(&false))
        .timeout(Duration::from_secs(30));
    match ROUTE.get() {
        Some((host, address)) => builder.resolve(host, *address),
        None => builder,
    }
}

/// What a simulated member works on.
#[derive(Debug, Clone)]
struct Session {
    rng: Rng,
    /// Indexes in the plan's projects.
    projects: Vec<usize>,
}

impl Session {
    /// A ticket of one of the member's projects: its key.
    fn ticket(&mut self) -> String {
        let project = &plan().tenant.projects[*self.rng.pick(&self.projects).unwrap_or(&0)];
        format!(
            "{}-{}",
            project.key,
            self.rng.between(1, i64::from(project.tickets.max(1)))
        )
    }

    fn project(&mut self) -> &'static loadtest::manifest::ProjectData {
        &plan().tenant.projects[*self.rng.pick(&self.projects).unwrap_or(&0)]
    }
}

fn session(user: &mut GooseUser) -> &mut Session {
    user.get_session_data_unchecked_mut::<Session>()
}

/// Each simulated member acts as one generated member, in turn.
async fn sign_in(user: &mut GooseUser) -> TransactionResult {
    let users = &plan().tenant.users;
    let index = user.weighted_users_index % users.len();
    let member = &users[index];
    user.set_client_builder(client(&member.token)).await?;
    user.set_session_data(Session {
        rng: Rng::new((index as u64) << 32 | u64::from(std::process::id())),
        projects: plan().projects_of(member.portfolio),
    });
    Ok(())
}

/// One request of a member: its name in the report, and the answers that
/// count as expected.
struct Call<'a> {
    name: &'a str,
    method: GooseMethod,
    path: &'a str,
    body: Option<Value>,
    expected: u16,
    also: &'a [u16],
    if_match: bool,
}

impl<'a> Call<'a> {
    fn get(name: &'a str, path: &'a str) -> Self {
        Self {
            name,
            method: GooseMethod::Get,
            path,
            body: None,
            expected: 200,
            also: &[],
            if_match: false,
        }
    }

    fn with(name: &'a str, method: GooseMethod, path: &'a str, body: Option<Value>, expected: u16) -> Self {
        Self {
            body,
            method,
            expected,
            ..Self::get(name, path)
        }
    }

    /// A change: `If-Match: *`, the version not being the point here.
    fn unconditional(self) -> Self {
        Self {
            if_match: true,
            ..self
        }
    }

    /// Other answers that count as expected.
    fn or(self, also: &'a [u16]) -> Self {
        Self { also, ..self }
    }

    async fn send(self, user: &mut GooseUser) -> Result<Option<Value>, Box<TransactionError>> {
        let mut builder = user.get_request_builder(&self.method, self.path)?;
        if let Some(body) = &self.body {
            builder = builder.json(body);
        }
        if self.if_match {
            builder = builder.header("if-match", "*");
        }
        let request = GooseRequest::builder()
            .method(self.method)
            .path(self.path)
            .name(self.name)
            .expect_status_code(self.expected)
            .set_request_builder(builder)
            .build();
        let mut goose = user.request(request).await?;
        let Ok(response) = goose.response else {
            return Ok(None);
        };
        let status = response.status().as_u16();
        if self.also.contains(&status) {
            user.set_success(&mut goose.request)?;
        }
        let content_type = response.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok());
        if goose.request.success && !from_the_api(status, content_type) {
            // The front end's page, when the proxy no longer routes to the API.
            user.set_failure("not an answer of the API", &mut goose.request, None, None)?;
        }
        Ok(response.json::<Value>().await.ok())
    }
}

async fn read_ticket(user: &mut GooseUser) -> TransactionResult {
    let key = session(user).ticket();
    Call::get("read: ticket", &format!("/api/v1/issues/{key}"))
        .send(user)
        .await?;
    Ok(())
}

async fn search(user: &mut GooseUser) -> TransactionResult {
    let session = session(user);
    let project = session.project().key.clone();
    let query = match session.rng.below(5) {
        0 => format!("project = {project} AND statusCategory != done ORDER BY priority DESC"),
        1 => format!("project = {project} AND text ~ \"migration\""),
        2 => format!("project = {project} AND due < startOfDay() AND statusCategory != done"),
        // Through the history and the links (P03).
        3 => format!("project = {project} AND status WAS in_review AND hasLink()"),
        _ => format!("project = {project} AND status CHANGED TO done DURING (-90d, -30d)"),
    };
    let body = json!({"query": query, "limit": 50});
    Call::with(
        "read: search",
        GooseMethod::Post,
        "/api/v1/search",
        Some(body),
        200,
    )
    .send(user)
    .await?;
    Ok(())
}

async fn board(user: &mut GooseUser) -> TransactionResult {
    let board = session(user).project().board;
    let path = format!("/api/v1/boards/{board}/cards");
    Call::get("read: board", &path).send(user).await?;
    Ok(())
}

async fn heatmap(user: &mut GooseUser) -> TransactionResult {
    let teams = &plan().tenant.teams;
    let session = session(user);
    let Some(team) = session.rng.pick(teams) else {
        return Ok(());
    };
    let from = plan().today;
    let to = from + time::Duration::days(90);
    let path = format!("/api/v1/workload/heatmap?teamId={team}&scale=day&from={from}&to={to}");
    Call::get("read: heatmap (team, 3 months)", &path)
        .send(user)
        .await?;
    Ok(())
}

/// Every active resource of the tenant, week by week over 3 months.
async fn heatmap_all(user: &mut GooseUser) -> TransactionResult {
    let from = plan().today;
    let to = from + time::Duration::days(90);
    let path = format!("/api/v1/workload/heatmap?scale=week&from={from}&to={to}");
    Call::get(HEATMAP_ALL, &path).send(user).await?;
    Ok(())
}

async fn update_ticket(user: &mut GooseUser) -> TransactionResult {
    let session = session(user);
    let key = session.ticket();
    let priority =
        ["highest", "high", "medium", "low", "lowest"][usize::try_from(session.rng.below(5)).unwrap_or(2)];
    let body = json!({"priority": priority});
    let path = format!("/api/v1/issues/{key}");
    Call::with("write: ticket", GooseMethod::Patch, &path, Some(body), 200)
        .unconditional()
        .send(user)
        .await?;
    Ok(())
}

async fn log_time(user: &mut GooseUser) -> TransactionResult {
    let session = session(user);
    let key = session.ticket();
    let day = plan().today - time::Duration::days(session.rng.between(1, 60));
    let body = json!({"workDate": day.to_string(), "minutes": session.rng.between(1, 4) * 15});
    let path = format!("/api/v1/issues/{key}/time-entries");
    // 400: the member's day would pass 24 h after many runs on the same data.
    Call::with("write: time entry", GooseMethod::Post, &path, Some(body), 201)
        .or(&[400])
        .send(user)
        .await?;
    Ok(())
}

/// An assignment, its load checked against the resource's capacity (an
/// overload refused is an expected answer), then removed so that the data
/// stays as generated.
async fn assign(user: &mut GooseUser) -> TransactionResult {
    let resources = &plan().tenant.resources;
    let session = session(user);
    let key = session.ticket();
    let Some(resource) = session.rng.pick(resources).copied() else {
        return Ok(());
    };
    let draw = session.rng.next_u64();
    let path = format!("/api/v1/issues/{key}");
    let Some(ticket) = Call::get("read: ticket", &path).send(user).await? else {
        return Ok(());
    };
    let date = |field: &str| {
        ticket[field].as_str().and_then(|d| {
            time::Date::parse(d, time::macros::format_description!("[year]-[month]-[day]")).ok()
        })
    };
    let Some((start, end)) = segment_days(date("startDate"), date("dueDate"), plan().today, draw) else {
        return Ok(());
    };
    let body = json!({"resourceId": resource, "segments": [
        {"start": start.to_string(), "end": end.to_string(), "mode": "hours_per_day", "value": 120}]});
    let path = format!("/api/v1/issues/{key}/assignments");
    // 409: overloaded, or the resource already on the ticket.
    let created = Call::with(
        "write: assignment (load check)",
        GooseMethod::Post,
        &path,
        Some(body),
        201,
    )
    .or(&[409])
    .send(user)
    .await?;
    if let Some(id) = created.as_ref().and_then(|a| a["id"].as_str()) {
        let path = format!("/api/v1/assignments/{id}");
        Call::with("write: assignment removal", GooseMethod::Delete, &path, None, 204)
            .unconditional()
            .send(user)
            .await?;
    }
    Ok(())
}

/// Every few seconds: a ticket of a random project cancelled, and how long
/// until the open tickets of its project say so. The delays, in ms; a wait
/// past 30 s counts as 30 s. A ticket that cannot be cancelled is passed
/// over for another, a few times at most; why, the report tells.
async fn probe(base: String, stop: Arc<AtomicBool>) -> Probes {
    let admin = &plan().tenant.users[0];
    let mut probes = Probes::default();
    let Ok(http) = client(&admin.token).build() else {
        return probes;
    };
    let mut rng = Rng::new(u64::from(std::process::id()));
    tokio::time::sleep(Duration::from_secs(5)).await;
    while !stop.load(Ordering::Relaxed) {
        for _ in 0..10 {
            match probe_once(&http, &base, &mut rng).await {
                Ok(delay) => {
                    probes.delays.push(delay);
                    break;
                }
                Err(skipped) => *probes.skipped.entry(skipped).or_default() += 1,
            }
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    probes
}

/// What the probe measured, and why it passed over the tickets it did.
#[derive(Debug, Default)]
struct Probes {
    delays: Vec<f64>,
    skipped: std::collections::BTreeMap<&'static str, usize>,
}

async fn probe_once(http: &reqwest::Client, base: &str, rng: &mut Rng) -> Result<f64, &'static str> {
    let projects = &plan().tenant.projects;
    let project = rng.pick(projects).ok_or("no project")?;
    let key = format!(
        "{}-{}",
        project.key,
        rng.between(1, i64::from(project.tickets.max(1)))
    );
    let get = |path: String| async move {
        let response = http.get(format!("{base}{path}")).send().await.ok()?;
        response.json::<Value>().await.ok()
    };
    let ticket = get(format!("/api/v1/issues/{key}"))
        .await
        .ok_or("ticket not read")?;
    if ticket["status"]["category"] == "done" {
        return Err("ticket done");
    }
    let transitions = get(format!("/api/v1/issues/{key}/transitions"))
        .await
        .ok_or("transitions not read")?;
    let listed = transitions
        .as_array()
        .or_else(|| transitions["items"].as_array())
        .ok_or("transitions not understood")?;
    let cancel = listed
        .iter()
        .find(|t| t["toStatus"]["key"] == "cancelled")
        .ok_or("no transition to cancelled")?["id"]
        .clone();
    let aggregate = format!("/api/v1/nodes/{}/aggregate", project.id);
    let before = get(aggregate.clone())
        .await
        .and_then(|a| a["openTickets"].as_i64())
        .ok_or("aggregate not read")?;
    let started = Instant::now();
    let moved = http
        .post(format!("{base}/api/v1/issues/{key}/transitions"))
        .header("if-match", "*")
        .json(&json!({"transitionId": cancel}))
        .send()
        .await
        .map_err(|_| "transition not sent")?;
    if !moved.status().is_success() {
        return Err("transition refused");
    }
    while started.elapsed() < Duration::from_secs(30) {
        if get(aggregate.clone())
            .await
            .and_then(|a| a["openTickets"].as_i64())
            != Some(before)
        {
            return Ok(started.elapsed().as_secs_f64() * 1_000.0);
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    Ok(30_000.0)
}

/// The checks of a run: each request, then the aggregates' delays.
fn checks(metrics: &GooseMetrics, delays: &[f64]) -> Vec<Check> {
    let mut checks: Vec<Check> = metrics
        .requests
        .iter()
        .map(|(key, request)| {
            let name = key
                .split_once(' ')
                .map_or(key.as_str(), |(_, name)| name)
                .to_owned();
            let buckets: Vec<(u64, usize)> =
                request.raw_data.times_us.iter().map(|(k, v)| (*k, *v)).collect();
            #[allow(clippy::cast_precision_loss)] // Microseconds of a request.
            let p95_ms = percentile_us(&buckets, request.raw_data.maximum_time_us, 95) as f64 / 1_000.0;
            Check {
                limit_ms: Check::limit_of(&name),
                name,
                count: request.success_count + request.fail_count,
                failures: request.fail_count,
                p95_ms,
            }
        })
        .collect();
    checks.sort_by(|a, b| a.name.cmp(&b.name));
    let mut sorted = delays.to_vec();
    sorted.sort_by(f64::total_cmp);
    let index = (sorted.len() * 95).div_ceil(100).saturating_sub(1);
    checks.push(Check {
        name: "aggregates after a change".to_owned(),
        count: sorted.len(),
        failures: sorted.iter().filter(|d| **d >= 30_000.0).count(),
        p95_ms: sorted.get(index).copied().unwrap_or(0.0),
        limit_ms: AGGREGATE_P95_MS,
    });
    checks
}

/// Requests a second once every member works: what Goose counted after its
/// reset of the metrics, over the run time.
fn throughput(metrics: &GooseMetrics) -> f64 {
    let requests: usize = metrics
        .requests
        .values()
        .map(|r| r.success_count + r.fail_count)
        .sum();
    requests as f64 / (metrics.duration.max(1) as f64)
}

async fn setup() -> Result<String, String> {
    let var = |name: &str| std::env::var(name).map_err(|_| format!("{name} is not set"));
    let text = std::fs::read_to_string(var("LOADTEST_MANIFEST")?).map_err(|e| format!("manifest: {e}"))?;
    let manifest: Manifest = serde_json::from_str(&text).map_err(|e| format!("manifest: {e}"))?;
    let tenant = std::env::var("LOADTEST_TENANT").ok();
    let plan = Plan::of(&manifest, tenant.as_deref())?;
    let _ = PLAN.set(plan);
    let _ = INSECURE.set(std::env::var("LOADTEST_INSECURE").is_ok_and(|v| v == "1"));
    let base = var("LOADTEST_BASE_URL")?;
    if let Ok(target) = std::env::var("LOADTEST_CONNECT_TO") {
        let url = reqwest::Url::parse(&base).map_err(|e| format!("LOADTEST_BASE_URL: {e}"))?;
        let host = url.host_str().ok_or("LOADTEST_BASE_URL has no host")?.to_owned();
        let address = tokio::net::lookup_host(&target)
            .await
            .ok()
            .and_then(|mut found| found.next())
            .ok_or_else(|| format!("LOADTEST_CONNECT_TO: cannot resolve {target}"))?;
        let _ = ROUTE.set((host, address));
    }
    Ok(base)
}

/// Whether the API takes the manifest's tokens: a dataset from before a
/// reset of the stack, or from another one, would fail every request.
async fn preflight(base: &str) -> Result<(), String> {
    let token = &plan().tenant.users[0].token;
    let http = client(token).build().map_err(|e| e.to_string())?;
    let response = http
        .get(format!("{base}/api/v1/me/token"))
        .send()
        .await
        .map_err(|e| format!("{base} does not answer: {e}"))?;
    match response.status().as_u16() {
        200 => Ok(()),
        401 => Err(
            "the API refuses the manifest's tokens: was the stack reset since the dataset was \
                    written? Delete the manifest to write it again."
                .to_owned(),
        ),
        status => Err(format!("{base}/api/v1/me/token answered {status}")),
    }
}

async fn attack(base: &str, (wait_min, wait_max): (Duration, Duration)) -> Result<GooseMetrics, GooseError> {
    GooseAttack::initialize()?
        .register_scenario(
            scenario!("Member")
                .register_transaction(transaction!(sign_in).set_on_start())
                .register_transaction(transaction!(read_ticket).set_weight(6)?)
                .register_transaction(transaction!(search).set_weight(4)?)
                .register_transaction(transaction!(board).set_weight(2)?)
                .register_transaction(transaction!(heatmap).set_weight(2)?)
                .register_transaction(transaction!(heatmap_all).set_weight(1)?)
                .register_transaction(transaction!(update_ticket).set_weight(1)?)
                .register_transaction(transaction!(log_time).set_weight(1)?)
                .register_transaction(transaction!(assign).set_weight(1)?)
                .set_wait_time(wait_min, wait_max)?,
        )
        .set_default(GooseDefault::Host, base)?
        .execute()
        .await
}

#[tokio::main]
async fn main() -> ExitCode {
    let base = match setup().await {
        Ok(base) => base,
        Err(error) => {
            eprintln!("load: {error}");
            return ExitCode::from(2);
        }
    };
    let wait = match std::env::var("LOADTEST_THINK_TIME") {
        Ok(text) if !text.is_empty() => match think_time(&text) {
            Ok(wait) => wait,
            Err(error) => {
                eprintln!("load: LOADTEST_THINK_TIME: {error}");
                return ExitCode::from(2);
            }
        },
        _ => THINK_TIME,
    };
    if let Err(error) = preflight(&base).await {
        eprintln!("load: {error}");
        return ExitCode::from(2);
    }
    let stop = Arc::new(AtomicBool::new(false));
    let probing = tokio::spawn(probe(base.clone(), Arc::clone(&stop)));
    let metrics = attack(&base, wait).await;
    stop.store(true, Ordering::Relaxed);
    let probes = probing.await.unwrap_or_default();
    let metrics = match metrics {
        Ok(metrics) => metrics,
        Err(error) => {
            eprintln!("load: {error}");
            return ExitCode::FAILURE;
        }
    };
    let checks = checks(&metrics, &probes.delays);
    let mut text = report(
        &format!(
            "Load test: {} users waiting {:.1}-{:.1} s, tenant {} ({:.0} requests a second)",
            metrics.maximum_users,
            wait.0.as_secs_f64(),
            wait.1.as_secs_f64(),
            plan().tenant.slug,
            throughput(&metrics),
        ),
        &checks,
    );
    if !probes.skipped.is_empty() {
        let skipped: Vec<String> = probes
            .skipped
            .iter()
            .map(|(why, n)| format!("{why} ({n})"))
            .collect();
        text.push_str(&format!(
            "\nTickets the probe passed over: {}.\n",
            skipped.join(", ")
        ));
    }
    println!("{text}");
    if let Ok(path) = std::env::var("LOADTEST_SUMMARY")
        && let Err(error) = std::fs::write(&path, &text)
    {
        eprintln!("load: cannot write {path}: {error}");
    }
    if checks.iter().all(Check::passed) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
