//! Tenant isolation on every operation of the API (L17-US02, specification
//! §3 and §22), on real PostgreSQL with row-level security, Valkey and the
//! S3-compatible storage.
//!
//! Both tenants get one object of each kind ([`seed`]). Then, for every
//! operation of the generated contract, the administrator of tenant B:
//!
//! - calls it on B's host with the objects of tenant A (path, query and
//!   body filled from A's fixture by [`contract::Generator`]): an operation
//!   aimed at an object of A must answer 404 or 403, never 400 or 422 (the
//!   request reached the tenant check); one whose body or query names
//!   objects of A must refuse them (404, 403 or 422) while the same call
//!   with B's own objects succeeds; none may answer 5xx;
//! - sends its session to A's host: 401;
//!
//! and no answer may hold an identifier or a marker of tenant A. The rows of
//! A are the same before and after. An operation the suite cannot fill
//! fails it: adding an endpoint without the data to call it fails the
//! build. The operations it does not call are listed in [`EXEMPT`], each
//! with the test that covers it.

#![allow(clippy::unwrap_used, clippy::too_many_lines)]

#[path = "../common/mod.rs"]
mod common;
mod contract;
mod seed;
mod worker_jobs;

use std::collections::{BTreeMap, BTreeSet};

use common::{TestApi, multi, start};
use contract::{Fixture, Generator, Operation, Security};
use infra::sqlx;
use reqwest::Method;
use serde_json::Value;
use testkit::{SeedTenant, TestDb};

/// Operations the sweep does not call, and why: each is covered elsewhere.
const EXEMPT: &[(&str, &str)] = &[(
    "GET /api/v1/events",
    "a server-sent event stream that never ends: tests/events.rs checks that a member receives the signals of its tenant only",
)];

/// Answers other than 404 or 403 to an operation aimed at an object of
/// tenant A, and why they are right.
const ANSWERS: &[(&str, u16, &str)] = &[
    (
        "GET /api/v1/auth/oidc/{id}/start",
        303,
        "a browser route: an unknown provider sends back to the tenant's own sign-in page with ?error=auth_oidc_failed",
    ),
    (
        "POST /api/v1/me/switch",
        200,
        "B's administrator is a member of A too: switching to A is the tenant switcher (§3), whose new session holds A alone",
    ),
    (
        "POST /api/v1/me/notifications/read",
        200,
        "marks read those of the ids that are the caller's own notifications, and ignores the others; the snapshot shows A's are untouched",
    ),
    (
        "POST /api/v1/portal/{slug}/sign-out",
        204,
        "ends the caller's own session, whatever the portal; reads and changes nothing of the portal",
    ),
];

/// Operations that may name tenant A itself to B's administrator, who is a
/// member of both: its own memberships. Nothing else of A may show.
const OWN_TENANTS: &[&str] = &["GET /api/v1/me/memberships"];

/// Writes that only read (searches, previews, options): naming objects of
/// tenant A, they may answer 2xx, as long as nothing of A is in it.
const READS: &[&str] = &[
    "POST /api/v1/assignments/preview",
    "POST /api/v1/bulk-actions/options",
    "POST /api/v1/bulk-actions/move-plan",
    "POST /api/v1/gantt",
    "POST /api/v1/recurring-series/preview",
    "POST /api/v1/search",
    "POST /api/v1/search/aggregate",
    "POST /api/v1/search/parse",
    "POST /api/v1/search/suggestions",
];

/// Operations that end or change the caller's own session or account: run
/// after every other one.
const RUN_LAST: &[&str] = &[
    "POST /api/v1/me/switch",
    "POST /api/v1/me/password",
    "POST /api/v1/me/erasure",
    "POST /api/v1/portal/{slug}/sign-out",
    "POST /api/v1/auth/sign-out",
];

/// A value of each name fixed by the API (`notice`, `event`): the first of
/// its path parameter's values in the contract.
fn fixed_names(contract: &Value, operations: &[Operation]) -> Vec<(&'static str, String)> {
    let mut names = Vec::new();
    for op in operations {
        for parameter in op
            .spec
            .get("parameters")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let name = parameter["name"].as_str().unwrap_or_default();
            let Some(kind) = contract::path_kind(&op.template, name) else {
                continue;
            };
            if contract::FIXED_KINDS.contains(&kind) && !names.iter().any(|(k, _)| *k == kind) {
                let schema = match parameter.pointer("/schema/$ref").and_then(Value::as_str) {
                    Some(reference) => contract.pointer(reference.trim_start_matches('#')).unwrap(),
                    None => &parameter["schema"],
                };
                let first = schema
                    .pointer("/enum/0")
                    .and_then(Value::as_str)
                    .unwrap_or_else(|| panic!("{}: {name} lists no value", op.name()));
                names.push((kind, first.to_owned()));
            }
        }
    }
    names
}

/// Generated bodies the contract alone does not make valid: the first value
/// of an enumeration is not always one that goes with the rest.
fn adjust(operation: &str, body: &mut Value) {
    match operation {
        // A portfolio has no parent; the parent generated is a program.
        "POST /api/v1/nodes" => body["type"] = Value::from("project"),
        // A week of minutes, Monday first.
        "POST /api/v1/resources/{id}/capacity-patterns"
        | "PUT /api/v1/resources/{id}/capacity-patterns/{patternId}" => {
            body["minutes"] = serde_json::json!([420, 420, 420, 420, 420, 0, 0]);
        }
        // Colors, and none chosen one by one in the simple mode.
        "POST /api/v1/themes"
        | "PUT /api/v1/themes/{id}"
        | "POST /api/v1/me/themes"
        | "PUT /api/v1/me/themes/{id}" => {
            body["primaryColor"] = Value::from("#336699");
            body["accentColor"] = Value::Null;
            body["colors"] = Value::Null;
        }
        // A CSV source is tried with its file.
        "POST /api/v1/external-sources/test" => {
            body["keyField"] = Value::from("code");
            body["labelField"] = Value::from("name");
            body["content"] = Value::from("code,name\nS1,Paris\n");
        }
        // The kind that goes with the theme named.
        "PUT /api/v1/theme-default" | "PUT /api/v1/me/theme-choice" => {
            body["kind"] = Value::from("organization");
        }
        _ => {}
    }
}

/// What one call answered.
struct Answer {
    status: u16,
    text: String,
}

/// Who calls: the session of a tenant's administrator, or an API token.
#[derive(Clone, Copy)]
enum By<'a> {
    Session(&'a SeedTenant),
    Token(&'a str),
}

async fn call(
    api: &TestApi,
    method: Method,
    tenant: &SeedTenant,
    by: By<'_>,
    path: &str,
    body: Option<&Value>,
) -> Answer {
    // Redirections (303 to the storage) are answers, not to be followed.
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    let client = CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap()
    });
    let writes = method != Method::GET;
    let mut request = client
        .request(method, format!("{}{path}", api.base))
        .header("host", format!("{}.example.test", tenant.slug))
        .header("accept-language", "en");
    request = match by {
        By::Session(of) => {
            let session = api.session(of);
            request
                .header("cookie", format!("mlbpp_session={}", session.token))
                .header("x-csrf-token", &session.csrf_token)
        }
        By::Token(value) => request.header("authorization", format!("Bearer {value}")),
    };
    if writes {
        // Conditional writes: the version must not be what stops the call.
        request = request.header("if-match", "*");
    }
    if let Some(body) = body {
        request = request.json(body);
    }
    let response = request.send().await.unwrap();
    let status = response.status().as_u16();
    let location = response
        .headers()
        .get("location")
        .and_then(|l| l.to_str().ok())
        .map(|l| format!("Location: {l} "))
        .unwrap_or_default();
    let bytes = response.bytes().await.unwrap_or_default();
    Answer {
        status,
        text: format!("{location}{}", String::from_utf8_lossy(&bytes)),
    }
}

/// The markers of tenant A found in `text`.
fn leaks<'m>(text: &str, markers: &'m BTreeSet<String>) -> Vec<&'m str> {
    markers
        .iter()
        .filter(|m| text.contains(m.as_str()))
        .map(String::as_str)
        .collect()
}

/// Whether the request names an object of `fixture`.
fn names_any(request: &str, fixture: &Fixture) -> bool {
    fixture
        .iter()
        .filter(|(kind, _)| !contract::FIXED_KINDS.contains(kind))
        .any(|(_, value)| value.len() >= 6 && request.contains(value.as_str()))
}

fn short(text: &str) -> String {
    let text: String = text.chars().take(300).collect();
    text.replace('\n', " ")
}

/// The rows of `tenant`, table by table: a digest of each, read under its
/// row-level security.
async fn snapshot(db: &TestDb, tenant: &SeedTenant) -> BTreeMap<String, String> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT quote_ident(c.relname) FROM pg_class c
         JOIN pg_namespace n ON n.oid = c.relnamespace
         JOIN pg_attribute a ON a.attrelid = c.oid AND a.attname = 'tenant_id' AND NOT a.attisdropped
         WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p') AND NOT c.relispartition
           -- What the services cannot read, no answer can hold.
           AND has_table_privilege('mlbpp_app', c.oid, 'SELECT')
         ORDER BY 1",
    )
    .fetch_all(&db.owner_pool)
    .await
    .unwrap();
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let mut digests = BTreeMap::new();
    for table in tables {
        // The table names come from the catalog.
        let sql = format!(
            "SELECT md5(coalesce(string_agg(t::text, '|' ORDER BY t::text), '')) || ':' || count(*) FROM {table} t"
        );
        let digest: String = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        digests.insert(table, digest);
    }
    tx.rollback().await.unwrap();
    digests
}

#[tokio::test]
async fn no_operation_reaches_the_data_of_another_tenant() {
    let db = TestDb::new().await;
    let api = start(&db, multi()).await;
    let contract: Value = serde_json::from_str(&api::openapi::contract_json().unwrap()).unwrap();
    let operations = contract::operations(&contract);

    let names: BTreeSet<String> = operations.iter().map(Operation::name).collect();
    for (name, _) in EXEMPT {
        assert!(
            names.contains(*name),
            "EXEMPT lists {name}, which the contract no longer has"
        );
    }
    for name in RUN_LAST
        .iter()
        .chain(READS)
        .chain(OWN_TENANTS)
        .chain(ANSWERS.iter().map(|(name, _, _)| name))
    {
        assert!(
            names.contains(*name),
            "{name} is listed, but the contract no longer has it"
        );
    }

    let mut a = seed::seed(&api, &db, &db.tenant_a, "alpha").await;
    let mut b = seed::seed(&api, &db, &db.tenant_b, "beta").await;
    // B's administrator is a member of A too, as a global account may be
    // (§3): its session of B must still open nothing on A's host.
    {
        let b_admin = &api.session(&db.tenant_b).member;
        let mut tx = infra::db::begin_tenant_tx(&db.app_pool, db.tenant_a.id)
            .await
            .unwrap();
        infra::accounts::add_member(
            &mut tx,
            &infra::accounts::NewMember {
                email: &b_admin.email,
                display_name: "Member of both",
                password_hash: None,
                account_type: infra::accounts::AccountType::Internal,
                tenant_role: infra::accounts::TenantRole::TenantAdmin,
                local_account: false,
            },
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }

    // The worker runs what the seeding queued (scans, notifications,
    // aggregates), as it would.
    let jobs = worker_jobs::jobs().await;
    let runner = worker::jobs::JobRunner::new(db.app_pool.clone());
    while runner.next_batch(&jobs).await == worker::Batch::Processed {}
    seed::notifications(&api, &db.tenant_a, &mut a).await;
    seed::notifications(&api, &db.tenant_b, &mut b).await;
    for (kind, value) in fixed_names(&contract, &operations) {
        a.fixture.insert(kind, value.clone());
        b.fixture.insert(kind, value);
    }
    // What both tenants hold (names fixed by the API) tells nothing.
    let markers: BTreeSet<String> = a.markers.difference(&b.markers).cloned().collect();
    assert!(
        markers.len() > 50,
        "too few markers of tenant A: {}",
        markers.len()
    );

    // A token of B holding every scope, of a tenant-admin service account.
    let token = seed::admin_token(&api, &db.tenant_b).await;

    let today = time::OffsetDateTime::now_utc().date().to_string();
    let of_a = Generator::new(&contract, &a.fixture, today.clone());
    let of_b = Generator::new(&contract, &b.fixture, today);
    let before = snapshot(&db, &db.tenant_a).await;

    let mut ordered: Vec<&Operation> = operations
        .iter()
        .filter(|op| !EXEMPT.iter().any(|(name, _)| *name == op.name()))
        .collect();
    ordered.sort_by_key(|op| RUN_LAST.iter().position(|name| *name == op.name()));

    let mut failures = Vec::new();
    let mut report = Vec::new();
    for op in ordered {
        let name = op.name();
        let filled = (|| -> Result<_, String> {
            Ok((
                format!("{}{}", of_a.path(op)?, of_a.query(op)?),
                of_a.body(op)?,
                format!("{}{}", of_b.path(op)?, of_b.query(op)?),
                of_b.body(op)?,
            ))
        })();
        let (path_a, mut body_a, path_b, mut body_b) = match filled {
            Ok(filled) => filled,
            Err(error) => {
                failures.push(format!("{name}: cannot be called: {error}"));
                continue;
            }
        };
        for body in [&mut body_a, &mut body_b].into_iter().flatten() {
            adjust(&name, body);
        }
        let aimed = op.targeted();
        let body_names = body_a
            .as_ref()
            .is_some_and(|body| names_any(&body.to_string(), &a.fixture));
        let query_names = names_any(&path_a, &a.fixture);
        // A write whose body names objects of A must refuse them; a read
        // may filter on them, holding nothing of A.
        let refers = !aimed
            && op.method != Method::GET
            && !READS.contains(&name.as_str())
            && (body_names || query_names);

        // Tenant B's administrator, on B's host, with A's objects. Aimed at
        // one, the body is B's own: the target is the only foreign object.
        let attack_body = if aimed { body_b.as_ref() } else { body_a.as_ref() };
        let attack = call(
            &api,
            op.method.clone(),
            &db.tenant_b,
            By::Session(&db.tenant_b),
            &path_a,
            attack_body,
        )
        .await;
        let mut leaked = leaks(&attack.text, &markers);
        if OWN_TENANTS.contains(&name.as_str()) {
            leaked.retain(|m| *m != db.tenant_a.id.to_string());
        }
        if !leaked.is_empty() {
            failures.push(format!(
                "{name}: answers data of tenant A {leaked:?}: {}",
                short(&attack.text)
            ));
        }
        let accepted: Vec<u16> = ANSWERS
            .iter()
            .filter(|(listed, _, _)| *listed == name)
            .map(|(_, status, _)| *status)
            .collect();
        let expected: Vec<u16> = if aimed {
            [403, 404].into_iter().chain(accepted).collect()
        } else if refers {
            // Validation errors name the field whose object is not found.
            [400, 403, 404, 422].into_iter().chain(accepted).collect()
        } else {
            Vec::new()
        };
        if attack.status >= 500 || (!expected.is_empty() && !expected.contains(&attack.status)) {
            failures.push(format!(
                "{name} with A's objects: {} (expected {expected:?}): {}",
                attack.status,
                short(&attack.text)
            ));
        }

        // The same with an API token of B, and that token on A's host.
        let mut by_token = None;
        if aimed && op.accepts_token() {
            let answer = call(
                &api,
                op.method.clone(),
                &db.tenant_b,
                By::Token(&token),
                &path_a,
                attack_body,
            )
            .await;
            by_token = Some(answer.status);
            let leaked = leaks(&answer.text, &markers);
            if !leaked.is_empty() || !expected.contains(&answer.status) {
                failures.push(format!(
                    "{name} with A's objects, by a token of B: {} {leaked:?}: {}",
                    answer.status,
                    short(&answer.text)
                ));
            }
            let answer = call(
                &api,
                op.method.clone(),
                &db.tenant_a,
                By::Token(&token),
                &path_a,
                body_a.as_ref(),
            )
            .await;
            let leaked = leaks(&answer.text, &markers);
            if answer.status != 401 || !leaked.is_empty() {
                failures.push(format!(
                    "{name}: a token of B on A's host answers {} {leaked:?}: {}",
                    answer.status,
                    short(&answer.text)
                ));
            }
        }

        // B's own target, A's objects in the body: refused or ignored, never
        // let through (no answer of A's, A's rows unchanged).
        if aimed && body_names {
            let answer = call(
                &api,
                op.method.clone(),
                &db.tenant_b,
                By::Session(&db.tenant_b),
                &path_b,
                body_a.as_ref(),
            )
            .await;
            let leaked = leaks(&answer.text, &markers);
            if answer.status >= 500 || !leaked.is_empty() {
                failures.push(format!(
                    "{name} on B's object with A's in the body: {} {leaked:?}: {}",
                    answer.status,
                    short(&answer.text)
                ));
            }
        }

        // The refusal is the tenant's: the same call with B's objects passes.
        let mut control = None;
        if refers && !(200..300).contains(&attack.status) {
            let answer = call(
                &api,
                op.method.clone(),
                &db.tenant_b,
                By::Session(&db.tenant_b),
                &path_b,
                body_b.as_ref(),
            )
            .await;
            if !(200..300).contains(&answer.status) {
                failures.push(format!(
                    "{name} with B's own objects (control): {}: {}",
                    answer.status,
                    short(&answer.text)
                ));
            }
            control = Some(answer.status);
        }

        // B's session on A's host.
        let mut crossed = None;
        if op.security() == Security::Session {
            // Aimed at A's own objects: were the session taken there, the
            // answer would hold them.
            let answer = call(
                &api,
                op.method.clone(),
                &db.tenant_a,
                By::Session(&db.tenant_b),
                &path_a,
                body_a.as_ref(),
            )
            .await;
            let leaked = leaks(&answer.text, &markers);
            if answer.status != 401 || !leaked.is_empty() {
                failures.push(format!(
                    "{name}: B's session on A's host answers {} {leaked:?}: {}",
                    answer.status,
                    short(&answer.text)
                ));
            }
            crossed = Some(answer.status);
        }
        report.push(format!(
            "{name}: {}{} {}{}{}",
            if aimed {
                "aimed "
            } else if refers {
                "refers "
            } else {
                ""
            },
            attack.status,
            control.map(|s| format!("control {s} ")).unwrap_or_default(),
            crossed.map(|s| format!("crossed {s}")).unwrap_or_default(),
            by_token.map(|s| format!(" token {s}")).unwrap_or_default(),
        ));
    }
    // Shown by cargo when the test fails (or with --nocapture).
    println!("{}", report.join("\n"));

    let after = snapshot(&db, &db.tenant_a).await;
    let changed: Vec<&String> = before
        .iter()
        .filter(|(table, digest)| after.get(*table) != Some(digest))
        .map(|(table, _)| table)
        .collect();
    if !changed.is_empty() {
        failures.push(format!("rows of tenant A changed in {changed:?}"));
    }

    worker_jobs::jobs_of_one_tenant_leave_the_other_alone(&db, &a, &b, &mut failures).await;
    let after_jobs = snapshot(&db, &db.tenant_a).await;
    let changed: Vec<&String> = after
        .iter()
        .filter(|(table, digest)| after_jobs.get(*table) != Some(digest))
        .map(|(table, _)| table)
        .collect();
    if !changed.is_empty() {
        failures.push(format!(
            "rows of tenant A changed by jobs of tenant B in {changed:?}"
        ));
    }

    without_tenant_context_no_row_is_seen(&db, &before, &mut failures).await;

    assert!(
        failures.is_empty(),
        "{} isolation failure(s):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Without a tenant context, the application role sees no row of any table
/// that holds rows of tenant A (most of them, after the seeding).
async fn without_tenant_context_no_row_is_seen(
    db: &TestDb,
    of_a: &BTreeMap<String, String>,
    failures: &mut Vec<String>,
) {
    let filled: Vec<&String> = of_a
        .iter()
        .filter(|(_, digest)| !digest.ends_with(":0"))
        .map(|(table, _)| table)
        .collect();
    if filled.len() < 40 {
        failures.push(format!(
            "only {} tables hold rows of tenant A: {filled:?}",
            filled.len()
        ));
    }
    let mut conn = db.app_pool.acquire().await.unwrap();
    for table in of_a.keys() {
        let sql = format!("SELECT count(*) FROM {table}");
        let seen: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .fetch_one(&mut *conn)
            .await
            .unwrap();
        if seen != 0 {
            failures.push(format!("{table}: {seen} row(s) seen without a tenant context"));
        }
    }
}
