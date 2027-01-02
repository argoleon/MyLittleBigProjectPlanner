//! Integration tests of the exports of a whole organization (L18-US01) on
//! real PostgreSQL, Valkey and S3 storage (SeaweedFS): asked by a tenant
//! admin or the platform super admin, written by the worker, downloaded
//! from the storage; the archive holds the organization's data and files,
//! no secret and nothing of another one; refusals; an archive that expires;
//! an organization deleted meanwhile.

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;
use std::io::Read;
use std::time::Duration;

use common::{TestApi, json, multi};
use infra::accounts::TenantRole;
use infra::attachments::{self, NewAttachment};
use infra::db::begin_tenant_tx;
use infra::id::new_id;
use infra::storage::{tenant_export_key, upload_key};
use infra::uuid::Uuid;
use reqwest::Method;
use serde_json::{Value, json};
use testkit::{SeedTenant, TestDb};
use worker::Batch;
use worker::tenant_exports::TenantExporter;

const PATH: &str = "/api/v1/tenant/exports";

async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
    json(request.send().await.unwrap()).await
}

fn assert_problem(status: u16, body: &Value, expected_status: u16, code: &str) {
    assert_eq!(status, expected_status, "{body}");
    assert_eq!(body["code"], code, "{body}");
}

async fn exporter(db: &TestDb) -> TenantExporter {
    TenantExporter::new(
        db.app_pool.clone(),
        testkit::storage().await,
        Some("https://{tenant}.example.test".to_owned()),
    )
}

/// A project of `tenant` with a ticket named `summary`; the ticket's id.
async fn ticket(api: &TestApi, tenant: &SeedTenant, summary: &str) -> Uuid {
    let (status, node) = send(
        api.request(Method::POST, tenant, "/api/v1/nodes")
            .json(&json!({"type": "project", "name": "Operations", "key": "OPS"})),
    )
    .await;
    assert_eq!(status, 201, "{node}");
    let (_, form) = send(api.request(Method::GET, tenant, "/api/v1/projects/OPS/issue-form")).await;
    let task = form["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["key"] == "task")
        .unwrap();
    let (status, issue) = send(
        api.request(Method::POST, tenant, "/api/v1/projects/OPS/issues")
            .json(&json!({"summary": summary, "typeId": task["id"], "priority": "medium"})),
    )
    .await;
    assert_eq!(status, 201, "{issue}");
    issue["id"].as_str().unwrap().parse().unwrap()
}

/// Attaches `content` to `issue`, checked by the antivirus when `clean`;
/// not in the storage when `None`.
async fn attach(
    api: &TestApi,
    db: &TestDb,
    tenant: &SeedTenant,
    issue: Uuid,
    name: &str,
    content: Option<&[u8]>,
    clean: bool,
) -> Uuid {
    let id = new_id();
    let object = upload_key(tenant.id, id);
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    attachments::insert(
        &mut tx,
        &NewAttachment {
            id,
            issue_id: issue,
            name,
            size: 1,
            media_type: "text/plain",
            object_key: &object,
            uploaded_by: api.session(tenant).member.account_id,
            visibility: domain::comments::Visibility::Internal,
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    if let Some(content) = content {
        testkit::storage()
            .await
            .write(&object, content.to_vec().into(), "text/plain")
            .await
            .unwrap();
    }
    if clean {
        let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
        infra::sqlx::query(
            "UPDATE attachment SET status = 'clean', sha256 = repeat('0', 64), served_type = 'text/plain',
             scanned_at = now() WHERE id = $1",
        )
        .bind(id)
        .execute(&mut *tx)
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }
    id
}

/// The file at `path` (an export's `downloadPath`), downloaded as the
/// browser does: the API's redirect, then the storage.
async fn download(api: &TestApi, tenant: &SeedTenant, path: &str) -> (String, Vec<u8>) {
    let session = api.session(tenant);
    let host = format!("{}.example.test", tenant.slug);
    let redirect = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
        .get(format!("{}{path}", api.base))
        .header("host", &host)
        .header("cookie", format!("mlbpp_session={}", session.token))
        .send()
        .await
        .unwrap();
    assert_eq!(redirect.status(), 303);
    let location = redirect.headers()["location"].to_str().unwrap().to_owned();
    let endpoint = std::env::var("TEST_S3_ENDPOINT").unwrap_or_else(|_| "http://127.0.0.1:58333".to_owned());
    let file = reqwest::Client::new()
        .get(format!("{endpoint}{location}"))
        .header("host", &host)
        .send()
        .await
        .unwrap();
    assert_eq!(file.status(), 200);
    let disposition = file.headers()["content-disposition"].to_str().unwrap().to_owned();
    (disposition, file.bytes().await.unwrap().to_vec())
}

/// The files of a ZIP archive.
fn unzip(bytes: Vec<u8>) -> BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|i| {
            let mut file = archive.by_index(i).unwrap();
            let mut content = Vec::new();
            file.read_to_end(&mut content).unwrap();
            (file.name().unwrap().into_owned(), content)
        })
        .collect()
}

fn lines(files: &BTreeMap<String, Vec<u8>>, table: &str) -> Vec<Value> {
    std::str::from_utf8(&files[&format!("data/{table}.jsonl")])
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[tokio::test]
async fn a_tenant_admin_exports_the_whole_organization_and_nothing_else() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let issue = ticket(&api, a, "Ticket of alpha").await;
    ticket(&api, b, "Ticket of beta").await;
    // Two parts at least: the first ones are 8 MiB.
    let large: Vec<u8> = (0..9 * 1024 * 1024_u32).map(|i| (i % 251) as u8).collect();
    let kept = attach(&api, &db, a, issue, "../Plan été.txt", Some(&large), true).await;
    let gone = attach(&api, &db, a, issue, "gone.txt", None, true).await;
    let unchecked = attach(&api, &db, a, issue, "virus.txt", Some(b"unchecked"), false).await;
    let (status, token) = send(
        api.request(Method::POST, a, "/api/v1/me/api-tokens")
            .json(&json!({
                "name": "script", "scopes": ["tickets:read"],
                "expiresOn": (time::OffsetDateTime::now_utc().date() + time::Duration::days(30)).to_string()
            })),
    )
    .await;
    assert_eq!(status, 201, "{token}");

    let (status, empty) = send(api.request(Method::GET, a, PATH)).await;
    assert_eq!((status, &empty), (200, &json!({"items": []})));
    let (status, asked) = send(api.request(Method::POST, a, PATH)).await;
    assert_eq!(status, 202, "{asked}");
    assert_eq!(
        (&asked["status"], &asked["byPlatform"], &asked["downloadPath"]),
        (&json!("queued"), &json!(false), &Value::Null)
    );
    assert!(asked["requestedBy"].is_string(), "{asked}");
    let path = format!("{PATH}/{}", asked["id"].as_str().unwrap());
    let (status, early) = send(api.request(Method::GET, a, &format!("{path}/file"))).await;
    assert_problem(status, &early, 409, "export.not_ready");
    let (status, twice) = send(api.request(Method::POST, a, PATH)).await;
    assert_problem(status, &twice, 409, "tenant_export.in_progress");

    let exporter = exporter(&db).await;
    assert_eq!(exporter.next().await, Batch::Processed);
    assert_eq!(exporter.next().await, Batch::Idle);
    let (status, ready) = send(api.request(Method::GET, a, &path)).await;
    assert_eq!((status, &ready["status"]), (200, &json!("ready")), "{ready}");
    assert_eq!(ready["files"], 1);
    assert_eq!(ready["downloadPath"], format!("{path}/file"));

    let (disposition, bytes) = download(&api, a, ready["downloadPath"].as_str().unwrap()).await;
    assert!(
        disposition.contains(&format!("{}-export-", a.slug)) && disposition.contains(".zip"),
        "{disposition}"
    );
    assert_eq!(ready["sizeBytes"], bytes.len());
    let files = unzip(bytes);
    let manifest: Value = serde_json::from_slice(&files["manifest.json"]).unwrap();
    assert_eq!(manifest["format"], infra::tenant_archive::FORMAT);
    assert_eq!(manifest["organization"]["id"], a.id.to_string());
    let tables = manifest["tables"].as_array().unwrap();
    assert_eq!(tables.len(), infra::tenant_archive::EXPORTED.len());
    let mut rows = 0;
    for table in tables {
        let found = lines(&files, table["table"].as_str().unwrap()).len();
        assert_eq!(table["rows"], found, "{table}");
        rows += found;
    }
    assert_eq!(ready["rows"], rows);
    assert_eq!(manifest["attachments"]["missing"], json!([gone]));

    let issues = lines(&files, "issue");
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0]["summary"], "Ticket of alpha");
    assert_eq!(files[&format!("files/attachments/{kept}/_Plan été.txt")], large);
    assert!(!files.keys().any(|name| name.contains(&unchecked.to_string())));

    // No secret, and nothing of the other organization.
    assert_eq!(lines(&files, "api_token").len(), 1);
    assert!(
        lines(&files, "account")
            .iter()
            .all(|a| a.get("password_hash").is_none())
    );
    for (name, content) in files.iter().filter(|(name, _)| name.starts_with("data/")) {
        let text = std::str::from_utf8(content).unwrap();
        for unwanted in [
            b.id.to_string().as_str(),
            "Ticket of beta",
            "$argon2",
            token["value"].as_str().unwrap(),
        ] {
            assert!(!text.contains(unwanted), "{unwanted} in {name}");
        }
    }

    // Its requester is told by email, with the page that downloads it.
    let mail: Value = infra::sqlx::query_scalar(
        "SELECT payload FROM job WHERE payload::text LIKE '%tenant_export_ready%' OR payload::text LIKE '%TenantExportReady%'",
    )
    .fetch_one(&db.owner_pool)
    .await
    .unwrap();
    assert!(
        mail.to_string()
            .contains(&format!("https://{}.example.test/admin/export", a.slug)),
        "{mail}"
    );
}

#[tokio::test]
async fn an_export_is_for_the_tenant_admins_of_its_organization_only() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let (status, asked) = send(api.request(Method::POST, a, PATH)).await;
    assert_eq!(status, 202, "{asked}");
    assert_eq!(exporter(&db).await.next().await, Batch::Processed);
    let id = asked["id"].as_str().unwrap();
    let path = format!("{PATH}/{id}");

    for path in [path.clone(), format!("{path}/file")] {
        let (status, other) = send(api.request(Method::GET, b, &path)).await;
        assert_problem(status, &other, 404, "not_found");
        let (status, nobody) = send(api.anonymous(Method::GET, a, &path)).await;
        assert_problem(status, &nobody, 401, "unauthenticated");
    }
    let (_, others) = send(api.request(Method::GET, b, PATH)).await;
    assert_eq!(others, json!({"items": []}));

    // A tenant admin is not a platform super admin.
    let platform = format!("/api/v1/platform/tenants/{}/exports", a.id);
    for (method, path) in [
        (Method::GET, platform.clone()),
        (Method::POST, platform.clone()),
        (Method::GET, format!("{platform}/{id}")),
        (Method::GET, format!("{platform}/{id}/file")),
    ] {
        let (status, refused) = send(api.request(method, b, &path)).await;
        assert_problem(status, &refused, 403, "forbidden");
    }

    // Nor is a configuration admin or a member a tenant admin.
    let account = api.session(a).member.account_id;
    for role in [TenantRole::ConfigurationAdmin, TenantRole::Member] {
        let role = match role {
            TenantRole::ConfigurationAdmin => "configuration_admin",
            _ => "member",
        };
        db.exec_as_owner(&format!(
            "UPDATE membership SET tenant_role = '{role}' WHERE account_id = '{account}'"
        ))
        .await;
        for (method, path) in [
            (Method::GET, PATH.to_owned()),
            (Method::POST, PATH.to_owned()),
            (Method::GET, path.clone()),
            (Method::GET, format!("{path}/file")),
        ] {
            let (status, refused) = send(api.request(method, a, &path)).await;
            assert_problem(status, &refused, 403, "forbidden");
        }
    }
}

#[tokio::test]
async fn the_platform_super_admin_exports_any_organization() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    db.make_platform_admin(api.session(a).member.account_id).await;
    ticket(&api, b, "Ticket of beta").await;
    let platform = format!("/api/v1/platform/tenants/{}/exports", b.id);

    let (status, asked) = send(api.request(Method::POST, a, &platform)).await;
    assert_eq!(status, 202, "{asked}");
    assert_eq!(asked["byPlatform"], true);
    let (status, twice) = send(api.request(Method::POST, a, &platform)).await;
    assert_problem(status, &twice, 409, "tenant_export.in_progress");
    let path = format!("{platform}/{}", asked["id"].as_str().unwrap());
    let (status, early) = send(api.request(Method::GET, a, &format!("{path}/file"))).await;
    assert_problem(status, &early, 409, "export.not_ready");

    assert_eq!(exporter(&db).await.next().await, Batch::Processed);
    let (_, list) = send(api.request(Method::GET, a, &platform)).await;
    assert_eq!(list["items"][0]["status"], "ready", "{list}");
    let (status, ready) = send(api.request(Method::GET, a, &path)).await;
    assert_eq!(
        (status, &ready["downloadPath"]),
        (200, &json!(format!("{path}/file")))
    );
    let (disposition, bytes) = download(&api, a, &format!("{path}/file")).await;
    assert!(
        disposition.contains(&format!("{}-export-", b.slug)),
        "{disposition}"
    );
    let files = unzip(bytes);
    assert_eq!(lines(&files, "issue")[0]["summary"], "Ticket of beta");

    // Told by email, with the page of the platform on their own organization.
    let mail: Value =
        infra::sqlx::query_scalar("SELECT payload FROM job WHERE payload::text LIKE '%tenant_export_ready%'")
            .fetch_one(&db.owner_pool)
            .await
            .unwrap();
    let page = format!("https://{}.example.test/platform/organizations/{}", a.slug, b.id);
    assert!(mail.to_string().contains(&page), "{mail}");

    // Its organization sees it was exported, not by whom.
    let (_, seen) = send(api.request(Method::GET, b, PATH)).await;
    assert_eq!(
        (&seen["items"][0]["byPlatform"], &seen["items"][0]["requestedBy"]),
        (&json!(true), &Value::Null)
    );

    // Unknown organization or export, export of another organization.
    let unknown = format!("/api/v1/platform/tenants/{}/exports", new_id());
    for (method, path) in [
        (Method::GET, unknown.clone()),
        (Method::POST, unknown),
        (Method::GET, format!("{platform}/{}", new_id())),
        (Method::GET, path.replace(&b.id.to_string(), &a.id.to_string())),
    ] {
        let (status, missing) = send(api.request(method, a, &path)).await;
        assert_problem(status, &missing, 404, "not_found");
    }
}

#[tokio::test]
async fn an_expired_archive_is_deleted() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let (_, asked) = send(api.request(Method::POST, a, PATH)).await;
    let id: Uuid = asked["id"].as_str().unwrap().parse().unwrap();
    let exporter = exporter(&db).await;
    assert_eq!(exporter.next().await, Batch::Processed);
    let (_, ready) = send(api.request(Method::GET, a, &format!("{PATH}/{id}"))).await;
    assert_eq!(ready["status"], "ready", "{ready}");
    let storage = testkit::storage().await;
    let object = tenant_export_key(a.id, id);
    assert!(storage.size_of(&object).await.unwrap().is_some());
    assert_eq!(exporter.remove_expired().await.unwrap(), 0);

    db.exec_as_owner("UPDATE tenant_export SET expires_at = now()")
        .await;
    let (status, gone) = send(api.request(Method::GET, a, &format!("{PATH}/{id}/file"))).await;
    assert_problem(status, &gone, 404, "not_found");
    assert_eq!(exporter.remove_expired().await.unwrap(), 1);
    assert_eq!(storage.size_of(&object).await.unwrap(), None);
    let left: i64 = infra::sqlx::query_scalar("SELECT count(*) FROM tenant_export")
        .fetch_one(&db.owner_pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn an_export_whose_storage_fails_is_tried_again_then_fails() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let a = &db.tenant_a;
    let (_, asked) = send(api.request(Method::POST, a, PATH)).await;
    let path = format!("{PATH}/{}", asked["id"].as_str().unwrap());
    let unreachable = infra::storage::Storage::new(&infra::config::StorageConfig {
        endpoint: "http://127.0.0.1:9".parse().unwrap(),
        bucket: "none".to_owned(),
        region: "us-east-1".to_owned(),
        access_key: infra::config::Secret::new("none".to_owned()),
        secret_key: infra::config::Secret::new("none".to_owned()),
        max_attachment_bytes: 1,
    })
    .unwrap();
    let exporter =
        TenantExporter::new(db.app_pool.clone(), unreachable, None).with_lease(Duration::from_secs(30));
    for attempt in 1..=infra::tenant_exports::MAX_ATTEMPTS {
        assert_eq!(exporter.next().await, Batch::Processed);
        let (_, export) = send(api.request(Method::GET, a, &path)).await;
        let expected = if attempt < infra::tenant_exports::MAX_ATTEMPTS {
            "queued"
        } else {
            "failed"
        };
        assert_eq!(export["status"], expected, "{export}");
        assert_eq!(exporter.next().await, Batch::Idle, "waits before its next run");
        db.exec_as_owner("UPDATE tenant_export SET run_at = now()").await;
    }
    let (status, failed) = send(api.request(Method::GET, a, &format!("{path}/file"))).await;
    assert_problem(status, &failed, 409, "export.not_ready");
}

#[tokio::test]
async fn an_organization_deleted_takes_its_exports_with_it() {
    let db = TestDb::new().await;
    let api = common::start(&db, multi()).await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    db.make_platform_admin(api.session(a).member.account_id).await;
    let storage = testkit::storage().await;
    let ask = || async {
        let (status, asked) = send(api.request(Method::POST, b, PATH)).await;
        assert_eq!(status, 202, "{asked}");
        asked["id"].as_str().unwrap().parse::<Uuid>().unwrap()
    };
    // One ready, the next one being written.
    let ready = ask().await;
    assert_eq!(exporter(&db).await.next().await, Batch::Processed);
    let archive = tenant_export_key(b.id, ready);
    assert!(storage.size_of(&archive).await.unwrap().is_some());
    let running = ask().await;
    let lease = Duration::from_secs(60);
    infra::tenant_exports::claim(&db.app_pool, "w", lease)
        .await
        .unwrap()
        .unwrap();
    let object = tenant_export_key(b.id, running);
    let upload = storage.start_upload(&object).await.unwrap();
    let etag = storage
        .upload_part(&object, &upload, 1, b"part".to_vec().into())
        .await
        .unwrap();
    let mut tx = begin_tenant_tx(&db.app_pool, b.id).await.unwrap();
    assert!(
        infra::tenant_exports::uploading(&mut tx, running, "w", &upload)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();

    let path = format!("/api/v1/platform/tenants/{}", b.id);
    let deleted = api
        .request(Method::DELETE, a, &format!("{path}?confirm={}", b.slug))
        .header("if-match", "*")
        .send()
        .await
        .unwrap();
    assert!(deleted.status().is_success(), "{}", deleted.text().await.unwrap());
    // Its worker loses the export at once.
    let mut tx = begin_tenant_tx(&db.app_pool, b.id).await.unwrap();
    assert!(
        !infra::tenant_exports::renew(&mut tx, running, "w", lease)
            .await
            .unwrap()
    );
    assert!(infra::tenant_exports::tenant_deleted(&mut tx).await.unwrap());
    drop(tx);
    let (status, refused) = send(api.request(Method::POST, a, &format!("{path}/exports"))).await;
    assert_problem(status, &refused, 404, "not_found");

    let jobs = worker::jobs::Jobs {
        mailer: infra::email::Mailer::new(
            &infra::config::Secret::new(testkit::smtp_url()),
            "Planner <noreply@example.org>",
        )
        .unwrap(),
        exports: infra::exports::ExportStore::new(api.valkey.clone(), api.key_prefix.clone()),
        storage: Some(storage.clone()),
        clamav: None,
        public_url: None,
        events: None,
        automation_runs_per_hour: domain::automation::DEFAULT_RUNS_PER_HOUR,
    };
    let runner = worker::jobs::JobRunner::new(db.app_pool.clone());
    while runner.next_batch(&jobs).await == Batch::Processed {}
    assert_eq!(storage.size_of(&archive).await.unwrap(), None);
    assert!(
        storage.finish_upload(&object, &upload, &[etag]).await.is_err(),
        "the upload was given up"
    );
    let left: i64 = infra::sqlx::query_scalar("SELECT count(*) FROM tenant_export")
        .fetch_one(&db.owner_pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}
