//! The emails the worker sends, for the API integration tests. Apart from
//! `common`, which the tests of the MCP server share without the worker.

#![allow(clippy::unwrap_used)]

use testkit::{SeedTenant, TestDb};

/// Runs the queued jobs with the worker's handlers (emails to Mailpit).
pub async fn run_jobs(db: &TestDb) {
    let mailer = infra::email::Mailer::new(
        &infra::config::Secret::new(testkit::smtp_url()),
        "Planner <noreply@example.org>",
    )
    .unwrap();
    let runner = worker::jobs::JobRunner::new(db.app_pool.clone());
    let jobs = worker::jobs::Jobs {
        mailer,
        exports: {
            let (valkey, prefix) = testkit::valkey().await;
            infra::exports::ExportStore::new(valkey, prefix)
        },
        storage: None,
        clamav: None,
        public_url: None,
        events: None,
        automation_runs_per_hour: domain::automation::DEFAULT_RUNS_PER_HOUR,
    };
    while runner.next_batch(&jobs).await == worker::Batch::Processed {}
}

/// The token of the invitation link emailed to `email`, and the email.
pub async fn emailed_token(tenant: &SeedTenant, email: &str) -> (String, testkit::CaughtEmail) {
    let caught = testkit::caught_email(email).await;
    let prefix = format!("https://{}.example.test/accept-invitation?token=", tenant.slug);
    let start = caught.text.find(&prefix).expect("link");
    let token: String = caught.text[start + prefix.len()..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    (token, caught)
}
