//! Integration tests on a real PostgreSQL, S3 storage (SeaweedFS) and
//! ClamAV: the consistency check between the database and the storage run
//! after a restore (L17-US05). Every file the rows name is found, at its
//! size; a file gone or cut short is missing; objects no row references,
//! under a tenant's prefix or not, are orphans, deleted only when asked.

#![allow(clippy::unwrap_used)]

use domain::hierarchy::NodeType;
use infra::accounts::TenantRole;
use infra::attachments::{self, NewAttachment};
use infra::db::begin_tenant_tx;
use infra::id::new_id;
use infra::issues::{self, Issue, NewIssue};
use infra::list_exports::{self, NewExport};
use infra::nodes::{self, NewNode, NodeFields};
use infra::sqlx::PgConnection;
use infra::storage::{Storage, upload_key};
use infra::storage_check::{self, MissingFile};
use infra::uuid::Uuid;
use serde_json::json;
use testkit::{SeedTenant, TestDb};

/// A ticket of a new project of `tenant`, and the admin who made it.
async fn ticket(db: &TestDb, tenant: &SeedTenant) -> (Issue, Uuid) {
    let admin = db.add_member(tenant, TenantRole::TenantAdmin).await.account_id;
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let node = nodes::insert(
        &mut tx,
        &NewNode {
            id: new_id(),
            node_type: NodeType::Project,
            key: "OPS",
            fields: NodeFields {
                key: None,
                name: "OPS",
                description: "",
                objectives: "",
                start_date: None,
                end_date: None,
                health: domain::hierarchy::Health::OnTrack,
                owners: &[],
            },
            parent: None,
            created_by: admin,
        },
    )
    .await
    .unwrap()
    .unwrap();
    let fields = json!({});
    let issue = issues::create(
        &mut tx,
        &NewIssue {
            id: new_id(),
            project_id: node.id,
            project_key: "OPS",
            type_id: Uuid::from_u128(1),
            status_id: Uuid::from_u128(2),
            parent_id: None,
            summary: "Restore drill",
            description: None,
            priority: "medium",
            reporter_id: Some(admin),
            assignee_id: None,
            start_date: None,
            due_date: None,
            fields: &fields,
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    (issue, admin)
}

/// Announces `content` on `issue`; uploads it when `upload`, as the API does.
async fn attach(
    conn: &mut PgConnection,
    storage: &Storage,
    tenant: Uuid,
    (issue, by): (&Issue, Uuid),
    content: &[u8],
    upload: bool,
) -> Uuid {
    let id = new_id();
    let key = upload_key(tenant, id);
    attachments::insert(
        conn,
        &NewAttachment {
            id,
            issue_id: issue.id,
            name: "notes.txt",
            size: content.len() as i64,
            media_type: "text/plain",
            object_key: &key,
            uploaded_by: by,
            visibility: domain::comments::Visibility::Internal,
        },
    )
    .await
    .unwrap();
    if upload {
        storage
            .write(&key, content.to_vec().into(), "text/plain")
            .await
            .unwrap();
        attachments::mark_uploaded(conn, id).await.unwrap();
    }
    id
}

/// A small PNG image, which gets a thumbnail once clean.
fn png() -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(64, 48, image::Rgba([11, 110, 79, 255]));
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    bytes
}

#[tokio::test]
async fn every_file_the_database_names_is_found_and_orphans_go_only_when_asked() {
    let db = TestDb::new().await;
    let storage = testkit::own_storage().await;
    let clamav = testkit::clamav_addr();
    let tenant = db.tenant_a.id;
    let (issue, admin) = ticket(&db, &db.tenant_a).await;

    let mut tx = begin_tenant_tx(&db.app_pool, tenant).await.unwrap();
    // Clean, with a thumbnail; clean, plain text; being scanned; never uploaded.
    let image = attach(&mut tx, &storage, tenant, (&issue, admin), &png(), true).await;
    attachments::scan(&mut tx, &storage, &clamav, image)
        .await
        .unwrap();
    let text = attach(
        &mut tx,
        &storage,
        tenant,
        (&issue, admin),
        b"Restore at 02:00",
        true,
    )
    .await;
    attachments::scan(&mut tx, &storage, &clamav, text).await.unwrap();
    attach(
        &mut tx,
        &storage,
        tenant,
        (&issue, admin),
        b"in the scanner",
        true,
    )
    .await;
    attach(&mut tx, &storage, tenant, (&issue, admin), b"never sent", false).await;
    // A ready export of the list.
    let export = new_id();
    list_exports::insert(
        &mut tx,
        &NewExport {
            id: export,
            account_id: admin,
            file_name: "tickets.csv",
            format: "csv",
            query: "project = OPS",
            columns: &["key".to_owned()],
            language: "en",
            expires_at: time::OffsetDateTime::now_utc() + time::Duration::hours(24),
        },
    )
    .await
    .unwrap();
    let export_key = list_exports::object_key(tenant, export, "csv");
    storage
        .write(&export_key, b"key\nOPS-1\n".to_vec().into(), "text/csv")
        .await
        .unwrap();
    assert!(
        list_exports::complete(&mut tx, export, &export_key, 1, 10)
            .await
            .unwrap()
    );
    let image = attachments::find(&mut tx, image).await.unwrap().unwrap();
    let text = attachments::find(&mut tx, text).await.unwrap().unwrap();
    tx.commit().await.unwrap();

    let report = storage_check::check(&db.owner_url(), &storage, false)
        .await
        .unwrap();
    assert!(report.is_consistent(), "{report:?}");
    assert!(report.tenants >= 2, "every tenant: {report:?}");
    // The image and its thumbnail, the text, the upload being scanned, the export.
    assert_eq!(report.expected, 5, "{report:?}");
    assert_eq!(report.orphans, Vec::<String>::new());

    // Objects nothing names: written after the restore point, or of a
    // tenant that is no more.
    let late = format!("{tenant}/files/{}", new_id());
    let gone_tenant = format!("{}/files/{}", new_id(), new_id());
    for key in [&late, &gone_tenant] {
        storage
            .write(key, b"late".to_vec().into(), "text/plain")
            .await
            .unwrap();
    }
    // A file of a row gone, another cut short.
    storage
        .delete(image.thumbnail_key.as_deref().unwrap())
        .await
        .unwrap();
    storage
        .write(&text.object_key, b"cut".to_vec().into(), "text/plain")
        .await
        .unwrap();

    let report = storage_check::check(&db.owner_url(), &storage, false)
        .await
        .unwrap();
    assert!(!report.is_consistent());
    let mut missing = report.missing.clone();
    missing.sort_by(|a, b| a.key.cmp(&b.key));
    let mut expected_missing = vec![
        MissingFile {
            key: text.object_key.clone(),
            stored_size: Some(3),
            expected_size: Some(16),
        },
        MissingFile {
            key: image.thumbnail_key.clone().unwrap(),
            stored_size: None,
            expected_size: None,
        },
    ];
    expected_missing.sort_by(|a, b| a.key.cmp(&b.key));
    assert_eq!(missing, expected_missing);
    let mut orphans = report.orphans.clone();
    orphans.sort();
    let mut expected_orphans = vec![late.clone(), gone_tenant.clone()];
    expected_orphans.sort();
    assert_eq!(orphans, expected_orphans);
    assert_eq!(report.deleted_orphans, 0);
    assert!(storage.size_of(&late).await.unwrap().is_some(), "only listed");

    let report = storage_check::check(&db.owner_url(), &storage, true)
        .await
        .unwrap();
    assert_eq!(report.deleted_orphans, 2);
    assert_eq!(storage.size_of(&late).await.unwrap(), None);
    assert_eq!(storage.size_of(&gone_tenant).await.unwrap(), None);
    assert_eq!(
        storage.size_of(&image.object_key).await.unwrap(),
        u64::try_from(image.size).ok(),
        "referenced files stay"
    );
    assert_eq!(storage.size_of(&export_key).await.unwrap(), Some(10));
}

#[tokio::test]
async fn files_of_another_tenant_count_in_their_own_tenant_only() {
    let db = TestDb::new().await;
    let storage = testkit::own_storage().await;
    let (issue, admin) = ticket(&db, &db.tenant_a).await;
    let tenant = db.tenant_a.id;
    let mut tx = begin_tenant_tx(&db.app_pool, tenant).await.unwrap();
    let id = attach(&mut tx, &storage, tenant, (&issue, admin), b"in A", true).await;
    let key = attachments::find(&mut tx, id).await.unwrap().unwrap().object_key;
    tx.commit().await.unwrap();

    // The same name under tenant B's prefix: no row of B names it.
    let in_b = key.replacen(&tenant.to_string(), &db.tenant_b.id.to_string(), 1);
    storage
        .write(&in_b, b"in B".to_vec().into(), "text/plain")
        .await
        .unwrap();

    let report = storage_check::check(&db.owner_url(), &storage, false)
        .await
        .unwrap();
    assert!(report.is_consistent(), "{report:?}");
    assert_eq!(report.orphans, vec![in_b]);
}
