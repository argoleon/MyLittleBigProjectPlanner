//! Integration tests of the exports of a whole organization (L18-US01) on a
//! real PostgreSQL: every table with a `tenant_id` is exported or left out on
//! purpose, no secret goes; one export at a time for an organization, run by
//! one worker, taken over when its lease expires, failed after its attempts;
//! the last archive only is kept, until it expires.

#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use infra::accounts::TenantRole;
use infra::db::begin_tenant_tx;
use infra::id::new_id;
use infra::tenant_archive::{EXCLUDED, EXPORTED, Written};
use infra::tenant_exports::{self, InProgress, KEPT_DAYS, MAX_ATTEMPTS, TenantExport};
use infra::uuid::Uuid;
use testkit::{SeedTenant, TestDb};

const LEASE: Duration = Duration::from_secs(60);
const WRITTEN: Written = Written {
    bytes: 1_000,
    rows: 20,
    files: 3,
};

async fn ask(db: &TestDb, tenant: &SeedTenant) -> Result<TenantExport, InProgress> {
    let admin = db.add_member(tenant, TenantRole::TenantAdmin).await.account_id;
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let export = tenant_exports::request(&mut tx, new_id(), admin).await.unwrap();
    if export.is_ok() {
        tx.commit().await.unwrap();
    }
    export
}

async fn read(db: &TestDb, tenant: &SeedTenant, id: Uuid) -> Option<TenantExport> {
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    tenant_exports::list(&mut tx, Some(id)).await.unwrap().pop()
}

async fn complete(db: &TestDb, tenant: &SeedTenant, id: Uuid, worker: &str) -> bool {
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    let done = tenant_exports::complete(&mut tx, id, worker, &WRITTEN)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    done
}

#[tokio::test]
async fn every_table_of_a_tenant_is_exported_or_left_out_on_purpose() {
    let db = TestDb::new().await;
    let columns: Vec<(String, String, String)> = infra::sqlx::query_as(
        r#"
        SELECT c.table_name::text, c.column_name::text, c.data_type::text
        FROM information_schema.columns c
        JOIN information_schema.tables t USING (table_schema, table_name)
        WHERE c.table_schema = 'public' AND t.table_type = 'BASE TABLE'
          -- The partitions go with their table.
          AND NOT (SELECT relispartition FROM pg_class
                   WHERE oid = format('public.%I', c.table_name)::regclass)
        "#,
    )
    .fetch_all(&db.owner_pool)
    .await
    .unwrap();
    let mut tables: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    for (table, column, kind) in &columns {
        tables.entry(table).or_default().push((column, kind));
    }
    let of_tenants: BTreeSet<&str> = tables
        .iter()
        .filter(|(table, columns)| **table == "tenant" || columns.iter().any(|(c, _)| *c == "tenant_id"))
        .map(|(table, _)| *table)
        .collect();
    let exported: BTreeSet<&str> = EXPORTED.iter().map(|t| t.name).collect();
    let excluded: BTreeSet<&str> = EXCLUDED.iter().map(|(name, _)| *name).collect();
    let listed: BTreeSet<&str> = exported
        .union(&excluded)
        .copied()
        // Not a table of tenants, but the accounts of the members go too.
        .filter(|t| *t != "account")
        .collect();
    let missing: Vec<&&str> = of_tenants.difference(&listed).collect();
    assert!(
        missing.is_empty(),
        "add to tenant_archive::EXPORTED or EXCLUDED: {missing:?}"
    );
    let unknown: Vec<&&str> = listed.difference(&of_tenants).collect();
    assert!(unknown.is_empty(), "no longer tables of tenants: {unknown:?}");

    for table in EXPORTED {
        let columns = &tables[table.name];
        for left_out in table.without {
            assert!(
                columns.iter().any(|(c, _)| c == left_out),
                "{}.{left_out} does not exist",
                table.name
            );
        }
        for (column, kind) in columns {
            // A setting such as `portal_password_enabled` is no secret.
            if table.without.contains(column) || *kind == "boolean" {
                continue;
            }
            assert!(
                *kind != "bytea" && *kind != "tsvector",
                "{}.{column}: {kind}",
                table.name
            );
            for word in ["hash", "secret", "password", "cipher", "nonce", "object_key"] {
                assert!(
                    !column.contains(word),
                    "{}.{column} looks like a secret",
                    table.name
                );
            }
        }
    }
}

#[tokio::test]
async fn an_organization_has_one_export_at_a_time_and_keeps_the_last_one() {
    let db = TestDb::new().await;
    let (a, b) = (&db.tenant_a, &db.tenant_b);
    let first = ask(&db, a).await.unwrap();
    assert_eq!((first.status.as_str(), first.by_platform), ("queued", false));
    assert_eq!(ask(&db, a).await, Err(InProgress));
    // Another organization is not held back, nor sees it.
    let other = ask(&db, b).await.unwrap();
    assert_eq!(read(&db, b, first.id).await, None);

    let claimed = tenant_exports::claim(&db.app_pool, "w1", LEASE)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (claimed.id, claimed.tenant_id, claimed.attempt),
        (first.id, a.id, 1)
    );
    let second = tenant_exports::claim(&db.app_pool, "w2", LEASE)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(second.id, other.id);
    assert_eq!(
        tenant_exports::claim(&db.app_pool, "w3", LEASE).await.unwrap(),
        None
    );
    assert_eq!(read(&db, a, first.id).await.unwrap().status, "running");
    // Its requester chose no language: the organization's one.
    db.exec_as_owner("UPDATE account SET locale = NULL").await;
    db.exec_as_owner("UPDATE tenant SET default_locale = 'en'").await;
    let mut tx = begin_tenant_tx(&db.app_pool, a.id).await.unwrap();
    let requester = tenant_exports::requester(&mut tx, first.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(requester.locale, "en");
    // The exports of another organization have no requester here.
    assert_eq!(tenant_exports::requester(&mut tx, other.id).await.unwrap(), None);
    drop(tx);
    // Only its worker completes it.
    assert!(!complete(&db, a, first.id, "w2").await);
    assert!(complete(&db, a, first.id, "w1").await);
    let ready = read(&db, a, first.id).await.unwrap();
    assert_eq!(
        (
            ready.status.as_str(),
            ready.size_bytes,
            ready.row_count,
            ready.file_count
        ),
        ("ready", Some(1_000), Some(20), Some(3))
    );
    let kept = ready.expires_at.unwrap() - ready.completed_at.unwrap();
    assert_eq!(kept.whole_days(), i64::from(KEPT_DAYS));

    // The next one, once ready, replaces it.
    let next = ask(&db, a).await.unwrap();
    assert!(read(&db, a, first.id).await.is_some());
    tenant_exports::claim(&db.app_pool, "w1", LEASE)
        .await
        .unwrap()
        .unwrap();
    assert!(complete(&db, a, next.id, "w1").await);
    assert_eq!(read(&db, a, first.id).await, None);
    let expired = tenant_exports::expired(&db.app_pool, 10).await.unwrap();
    assert_eq!(
        expired.iter().map(|e| (e.id, e.tenant_id)).collect::<Vec<_>>(),
        [(first.id, a.id)]
    );
}

#[tokio::test]
async fn an_export_whose_worker_died_is_taken_over_then_fails() {
    let db = TestDb::new().await;
    let tenant = &db.tenant_a;
    let export = ask(&db, tenant).await.unwrap();
    let expire = || async {
        db.exec_as_owner(
            "UPDATE tenant_export SET locked_until = now() - interval '1 second' WHERE status = 'running'",
        )
        .await;
    };
    for attempt in 1..=MAX_ATTEMPTS {
        let worker = format!("w{attempt}");
        let claimed = tenant_exports::claim(&db.app_pool, &worker, LEASE)
            .await
            .unwrap()
            .unwrap();
        assert_eq!((claimed.id, claimed.attempt), (export.id, attempt));
        // The upload of the worker before, to abort.
        let before = (attempt > 1).then(|| format!("upload-{}", attempt - 1));
        assert_eq!(claimed.upload_id, before);
        let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
        assert!(
            tenant_exports::uploading(&mut tx, export.id, &worker, &format!("upload-{attempt}"))
                .await
                .unwrap()
        );
        assert!(
            tenant_exports::renew(&mut tx, export.id, &worker, LEASE)
                .await
                .unwrap()
        );
        if attempt > 1 {
            let lost = format!("w{}", attempt - 1);
            assert!(
                !tenant_exports::renew(&mut tx, export.id, &lost, LEASE)
                    .await
                    .unwrap()
            );
        }
        tx.commit().await.unwrap();
        expire().await;
    }
    assert_eq!(
        tenant_exports::claim(&db.app_pool, "w9", LEASE).await.unwrap(),
        None
    );
    let failed = read(&db, tenant, export.id).await.unwrap();
    assert_eq!((failed.status.as_str(), failed.size_bytes), ("failed", None));
    // Another one can be asked for.
    ask(&db, tenant).await.unwrap();
}

#[tokio::test]
async fn an_export_given_back_waits_before_its_next_run() {
    let db = TestDb::new().await;
    let tenant = &db.tenant_a;
    let export = ask(&db, tenant).await.unwrap();
    tenant_exports::claim(&db.app_pool, "w1", LEASE)
        .await
        .unwrap()
        .unwrap();
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    assert!(
        tenant_exports::give_back(&mut tx, export.id, "w1", Some(LEASE))
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    assert_eq!(read(&db, tenant, export.id).await.unwrap().status, "queued");
    assert_eq!(
        tenant_exports::claim(&db.app_pool, "w1", LEASE).await.unwrap(),
        None
    );
    db.exec_as_owner("UPDATE tenant_export SET run_at = now()").await;
    tenant_exports::claim(&db.app_pool, "w1", LEASE)
        .await
        .unwrap()
        .unwrap();
    let mut tx = begin_tenant_tx(&db.app_pool, tenant.id).await.unwrap();
    assert!(
        tenant_exports::give_back(&mut tx, export.id, "w1", None)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    assert_eq!(read(&db, tenant, export.id).await.unwrap().status, "failed");
}
