//! Worker jobs and tenant isolation (L17-US02-T02): every kind of job the
//! worker runs, queued by tenant B with the objects of tenant A in its
//! payload, is run as the worker runs it (in a transaction of the job's
//! tenant) and must leave A's rows and files alone. The kinds are read from
//! the worker's source, so that a new kind without a case here fails.

use std::collections::BTreeSet;

use infra::jobs::ClaimedJob;
use infra::sqlx;
use infra::uuid::Uuid;
use serde_json::{Value, json};
use testkit::TestDb;
use worker::jobs::{JobHandler, Jobs};

use crate::seed::Seeded;

/// Kinds not run here, and why.
const NOT_RUN: &[(&str, &str)] = &[
    (
        "PURGE_TENANT_JOB",
        "removes the rows and files of the job's own tenant, named by no payload: worker tests/jobs.rs `the_purge_job_removes_a_deleted_tenant_and_its_rows` checks the other tenant keeps its rows",
    ),
    (
        "EXPORT_JOB",
        "the personal data of an account across its tenants, by design (GDPR right of access); the API queues it for the signed-in account only (tests/gdpr.rs)",
    ),
];

/// The match arms of the worker's job handler: the kinds it runs, as its
/// source names their constants.
fn handled_kinds() -> BTreeSet<String> {
    let source = include_str!("../../../worker/src/jobs.rs");
    source
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let name = line.strip_suffix(" => {")?;
            (name.ends_with("_JOB")
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':'))
            .then(|| name.to_owned())
        })
        .collect()
}

/// The worker's job handler, on the test services.
pub async fn jobs() -> Jobs {
    let smtp = infra::config::Secret::new(testkit::smtp_url());
    let (valkey, prefix) = testkit::valkey().await;
    Jobs {
        mailer: infra::email::Mailer::new(&smtp, "Planner <noreply@example.org>").unwrap(),
        exports: infra::exports::ExportStore::new(valkey, prefix),
        storage: Some(testkit::storage().await),
        clamav: Some(testkit::clamav_addr()),
        public_url: None,
        events: None,
        automation_runs_per_hour: domain::automation::DEFAULT_RUNS_PER_HOUR,
    }
}

async fn one_id(db: &TestDb, tenant: Uuid, sql: &'static str) -> Uuid {
    let mut tx = infra::db::begin_tenant_tx(&db.app_pool, tenant).await.unwrap();
    let id: Uuid = sqlx::query_scalar(sql).fetch_one(&mut *tx).await.unwrap();
    tx.rollback().await.unwrap();
    id
}

fn id(seeded: &Seeded, kind: &str) -> String {
    seeded
        .fixture
        .get(kind)
        .cloned()
        .unwrap_or_else(|| panic!("no {kind} in the fixture"))
}

pub async fn jobs_of_one_tenant_leave_the_other_alone(
    db: &TestDb,
    a: &Seeded,
    b: &Seeded,
    failures: &mut Vec<String>,
) {
    let _ = b;
    let storage = testkit::storage().await;
    let files_before = storage.keys(&format!("{}/", db.tenant_a.id)).await.unwrap();
    assert!(!files_before.is_empty(), "tenant A has no file");

    let attachment_key: String = {
        let mut tx = infra::db::begin_tenant_tx(&db.app_pool, db.tenant_a.id)
            .await
            .unwrap();
        let key = sqlx::query_scalar("SELECT object_key FROM attachment LIMIT 1")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        tx.rollback().await.unwrap();
        key
    };
    let event = one_id(
        db,
        db.tenant_a.id,
        "SELECT id FROM outbox_event ORDER BY id LIMIT 1",
    )
    .await;
    let bulk_item = one_id(
        db,
        db.tenant_a.id,
        "SELECT id FROM bulk_action_item ORDER BY id LIMIT 1",
    )
    .await;
    let list_export = id(a, "listExport");
    let member = id(a, "member");
    let cases: Vec<(&str, &str, Value)> = vec![
        ("EMAIL_JOB", infra::email::EMAIL_JOB, Value::Null),
        (
            "SCAN_JOB",
            infra::attachments::SCAN_JOB,
            json!({"attachmentId": id(a, "attachment")}),
        ),
        (
            "EXPIRE_JOB",
            infra::attachments::EXPIRE_JOB,
            json!({"attachmentId": id(a, "attachment")}),
        ),
        (
            "portal_logos::SCAN_JOB",
            infra::portal_logos::SCAN_JOB,
            json!({"logoId": id(a, "logo")}),
        ),
        (
            "portal_logos::EXPIRE_JOB",
            infra::portal_logos::EXPIRE_JOB,
            json!({"logoId": id(a, "logo")}),
        ),
        (
            "RECOMPUTE_JOB",
            infra::day_load::RECOMPUTE_JOB,
            json!({"scope": {"kind": "resources", "ids": [id(a, "resource")]}}),
        ),
        (
            "RECOMPUTE_JOB",
            infra::day_load::RECOMPUTE_JOB,
            json!({"scope": {"kind": "calendar", "id": id(a, "calendar")}}),
        ),
        (
            "MATERIALIZE_JOB",
            infra::occurrences::MATERIALIZE_JOB,
            json!({"seriesId": id(a, "series")}),
        ),
        (
            "LOAD_AGGREGATES_JOB",
            infra::load_aggregates::AGGREGATES_JOB,
            json!({}),
        ),
        (
            "DISPATCH_JOB",
            infra::notifications::DISPATCH_JOB,
            json!({"eventId": event}),
        ),
        (
            "RECALCULATE_JOB",
            infra::calculated::RECALCULATE_JOB,
            json!({"configId": id(a, "config")}),
        ),
        (
            "automation_runs::EVENT_JOB",
            infra::automation_runs::EVENT_JOB,
            json!({"eventId": event}),
        ),
        (
            "automation_runs::SCHEDULE_JOB",
            infra::automation_runs::SCHEDULE_JOB,
            json!({"configId": id(a, "config"), "ruleId": id(a, "automation"), "day": "2027-01-01"}),
        ),
        (
            "PUBLISH_JOB",
            infra::notifications::PUBLISH_JOB,
            json!({"signals": []}),
        ),
        (
            "DELETE_OBJECTS_JOB",
            infra::attachments::DELETE_OBJECTS_JOB,
            json!({"keys": files_before}),
        ),
        (
            "list_exports::EXPORT_JOB",
            infra::list_exports::EXPORT_JOB,
            json!({"exportId": list_export}),
        ),
        (
            "bulk_actions::ITEM_JOB",
            infra::bulk_actions::ITEM_JOB,
            json!({"bulkId": id(a, "bulkAction"), "itemId": bulk_item}),
        ),
        (
            "bulk_actions::PURGE_JOB",
            infra::bulk_actions::PURGE_JOB,
            json!({"bulkId": id(a, "bulkAction")}),
        ),
        (
            "list_exports::PURGE_JOB",
            infra::list_exports::PURGE_JOB,
            json!({"exportId": list_export, "objectKey": attachment_key}),
        ),
        (
            "ERASURE_JOB",
            infra::erasure::ERASURE_JOB,
            json!({"accountId": member, "pseudonymNumber": 1, "purgeComments": true}),
        ),
        ("AGGREGATE_JOB", infra::aggregates::AGGREGATE_JOB, json!({})),
        (
            "MIGRATION_JOB",
            infra::config_migrations::MIGRATION_JOB,
            json!({"migrationId": id(a, "migration")}),
        ),
    ];

    let handled = handled_kinds();
    let covered: BTreeSet<String> = cases
        .iter()
        .map(|(name, _, _)| (*name).to_owned())
        .chain(NOT_RUN.iter().map(|(name, _)| (*name).to_owned()))
        .collect();
    if handled != covered {
        failures.push(format!(
            "job kinds without a case in isolation/worker_jobs.rs: {:?}; cases of kinds the worker no longer runs: {:?}",
            handled.difference(&covered).collect::<Vec<_>>(),
            covered.difference(&handled).collect::<Vec<_>>()
        ));
    }

    let jobs = jobs().await;
    for (name, kind, payload) in cases {
        if payload.is_null() {
            // Sends an email to the address of its payload: no tenant data.
            continue;
        }
        let job = ClaimedJob {
            id: infra::id::new_id(),
            tenant_id: db.tenant_b.id,
            kind: kind.to_owned(),
            payload,
            attempt: 1,
            max_attempts: 1,
        };
        // As the worker runs it: in a transaction of the job's tenant.
        let mut tx = infra::db::begin_tenant_tx(&db.app_pool, job.tenant_id)
            .await
            .unwrap();
        let outcome = jobs.handle(&job, &mut tx).await;
        match outcome {
            Ok(()) => tx.commit().await.unwrap(),
            Err(_) => tx.rollback().await.unwrap(),
        }
        let files = storage.keys(&format!("{}/", db.tenant_a.id)).await.unwrap();
        if files != files_before {
            failures.push(format!("{name} queued by tenant B changed the files of tenant A"));
        }
    }
}
