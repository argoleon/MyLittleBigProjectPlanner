//! Background job service: runs the jobs of the PostgreSQL queue
//! ([`jobs`]) and the exports of whole organizations ([`tenant_exports`]). Cancellation is checked between batches only, so a batch that
//! has started always finishes.

pub mod external_sources;
pub mod imports;
pub mod jobs;
pub mod tenant_exports;

use std::future::Future;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

/// Result of one poll of the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Batch {
    /// Jobs were processed: poll again immediately.
    Processed,
    /// The queue was empty: wait `poll_interval` before polling again.
    Idle,
}

/// Runs `next_batch` until `token` is cancelled.
pub async fn run_loop<F, Fut>(token: CancellationToken, poll_interval: Duration, mut next_batch: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Batch>,
{
    while !token.is_cancelled() {
        // Not raced against the token: an in-flight batch is never interrupted.
        let batch = next_batch().await;
        if batch == Batch::Idle {
            tokio::select! {
                () = token.cancelled() => {}
                () = tokio::time::sleep(poll_interval) => {}
            }
        }
    }
    tracing::info!("worker loop stopped");
}

/// How often the partitions of the coming months are checked.
pub const PARTITIONS_EVERY: Duration = Duration::from_secs(12 * 60 * 60);

/// Keeps the monthly partitions of the event outbox (`infra::outbox`), of
/// the history (`infra::audit`), of the daily load (`infra::day_load`) and
/// of notifications ready, and queues the occurrences of recurring series
/// entering their window (`infra::occurrences`): at start, then every `every`,
/// until `token` is cancelled. A failure is logged and tried again next
/// time; the default partitions take the rows meanwhile.
pub async fn keep_partitions(pool: infra::sqlx::PgPool, token: CancellationToken, every: Duration) {
    while !token.is_cancelled() {
        match pool.acquire().await {
            Ok(mut conn) => {
                match infra::outbox::ensure_partitions(&mut conn).await {
                    Ok(0) => {}
                    Ok(created) => tracing::info!(created, "outbox partitions created"),
                    Err(err) => tracing::warn!(error = %err, "outbox partitions not checked"),
                }
                match infra::audit::ensure_partitions(&mut conn).await {
                    Ok(0) => {}
                    Ok(created) => tracing::info!(created, "history partitions created"),
                    Err(err) => tracing::warn!(error = %err, "history partitions not checked"),
                }
                match infra::day_load::ensure_partitions_ahead(&mut conn).await {
                    Ok(0) => {}
                    Ok(created) => tracing::info!(created, "daily load partitions created"),
                    Err(err) => tracing::warn!(error = %err, "daily load partitions not checked"),
                }
                // Not a partition, but daily too: the occurrences of recurring
                // series entering their window (L11-US02).
                match infra::occurrences::queue_daily(&mut conn).await {
                    Ok(0) => {}
                    Ok(queued) => tracing::info!(queued, "recurring occurrences queued"),
                    Err(err) => tracing::warn!(error = %err, "recurring occurrences not queued"),
                }
                // Daily too: the log of the automations keeps 30 days.
                match infra::automations::purge_log(&mut conn).await {
                    Ok(0) => {}
                    Ok(removed) => tracing::info!(removed, "automation runs purged"),
                    Err(err) => tracing::warn!(error = %err, "automation runs not purged"),
                }
                match infra::notifications::ensure_partitions(&mut conn).await {
                    Ok(0) => {}
                    Ok(created) => tracing::info!(created, "notification partitions created"),
                    Err(err) => tracing::warn!(error = %err, "notification partitions not checked"),
                }
            }
            Err(err) => tracing::warn!(error = %err, "partitions not checked"),
        }
        tokio::select! {
            () = token.cancelled() => {}
            () = tokio::time::sleep(every) => {}
        }
    }
}

/// How often the daily digests are checked.
pub const DIGESTS_EVERY: Duration = Duration::from_secs(5 * 60);

/// Sends the daily digests that are due now (`domain::notify::digest_due`):
/// one email per member gathering the notifications of all their
/// organizations waiting for it, then marks them sent. How many went; a
/// digest that fails to go is tried again next time.
pub async fn send_due_digests(
    pool: &infra::sqlx::PgPool,
    mailer: &infra::email::Mailer,
    public_url: Option<&str>,
) -> Result<usize, infra::sqlx::Error> {
    send_due_digests_where(pool, mailer, public_url, &|candidate| {
        domain::notify::digest_due(
            candidate.local_weekday,
            candidate.local_hour,
            candidate.sent_today,
        )
    })
    .await
}

/// [`send_due_digests`], `is_due` telling whose digest is due (tests send
/// them whatever the time).
pub async fn send_due_digests_where(
    pool: &infra::sqlx::PgPool,
    mailer: &infra::email::Mailer,
    public_url: Option<&str>,
    is_due: &(dyn Fn(&infra::notifications::DigestCandidate) -> bool + Sync),
) -> Result<usize, infra::sqlx::Error> {
    use infra::email::{DigestLine, EmailMessage, render};
    use infra::notifications;

    let mut conn = pool.acquire().await?;
    let mut sent = 0;
    for candidate in notifications::digest_candidates(&mut conn).await? {
        if !is_due(&candidate) {
            continue;
        }
        let waiting = notifications::waiting_for_digest(&mut conn, candidate.account_id).await?;
        if waiting.is_empty() {
            continue;
        }
        let lines = waiting
            .iter()
            .map(|w| {
                let line = notifications::line_of(w);
                DigestLine {
                    tenant_name: w.tenant_name.clone(),
                    link: public_url.map(|url| {
                        format!("{}/issues/{}", url.replace("{tenant}", &w.tenant_slug), line.key)
                    }),
                    line,
                }
            })
            .collect();
        let email = render(
            &EmailMessage::Digest {
                display_name: candidate.display_name.clone(),
                lines,
            },
            &candidate.locale,
        );
        if let Err(err) = mailer.send(&candidate.email, &email).await {
            tracing::warn!(error = %err, account = %candidate.account_id, "digest not sent");
            continue;
        }
        let ids: Vec<_> = waiting.iter().map(|w| w.id).collect();
        notifications::digest_sent(&mut conn, candidate.account_id, candidate.local_date, &ids).await?;
        tracing::info!(account = %candidate.account_id, notifications = ids.len(), "daily digest sent");
        sent += 1;
    }
    Ok(sent)
}

/// Sends the due digests every `every`, until `token` is cancelled.
pub async fn send_digests(
    pool: infra::sqlx::PgPool,
    mailer: infra::email::Mailer,
    public_url: Option<String>,
    token: CancellationToken,
    every: Duration,
) {
    while !token.is_cancelled() {
        if let Err(err) = send_due_digests(&pool, &mailer, public_url.as_deref()).await {
            tracing::warn!(error = %err, "digests not checked");
        }
        tokio::select! {
            () = token.cancelled() => {}
            () = tokio::time::sleep(every) => {}
        }
    }
}

/// How often the tickets that became late are looked for.
pub const LATE_TICKETS_EVERY: Duration = Duration::from_secs(5 * 60);

/// Has the late tickets of the hierarchy counted again in the tenants whose
/// day has changed (`infra::aggregates::queue_late`): at start, then every
/// `every`, until `token` is cancelled.
pub async fn count_late_tickets(pool: infra::sqlx::PgPool, token: CancellationToken, every: Duration) {
    while !token.is_cancelled() {
        let round = match pool.acquire().await {
            Ok(mut conn) => infra::aggregates::queue_late(&mut conn).await,
            Err(err) => Err(err),
        };
        match round {
            Ok(0) => {}
            Ok(tenants) => tracing::info!(tenants, "late tickets to count"),
            Err(err) => tracing::warn!(error = %err, "late tickets not looked for"),
        }
        tokio::select! {
            () = token.cancelled() => {}
            () = tokio::time::sleep(every) => {}
        }
    }
}

/// How often the scheduled automations are looked for.
pub const AUTOMATIONS_EVERY: Duration = Duration::from_secs(60);

/// Queues the automation rules whose time came (`infra::automation_runs`):
/// at start, then every `every`, until `token` is cancelled.
pub async fn schedule_automations(pool: infra::sqlx::PgPool, token: CancellationToken, every: Duration) {
    while !token.is_cancelled() {
        let round = match pool.acquire().await {
            Ok(mut conn) => infra::automation_runs::queue_due(&mut conn).await,
            Err(err) => Err(err),
        };
        match round {
            Ok(0) => {}
            Ok(rules) => tracing::info!(rules, "scheduled automations queued"),
            Err(err) => tracing::warn!(error = %err, "scheduled automations not looked for"),
        }
        tokio::select! {
            () = token.cancelled() => {}
            () = tokio::time::sleep(every) => {}
        }
    }
}

/// Serves the health endpoints on `listener` until `token` is cancelled:
/// `/health/live`, and `/health/ready`, which checks `dependencies`. The
/// worker exposes nothing else over HTTP.
pub async fn serve_health(
    listener: tokio::net::TcpListener,
    token: CancellationToken,
    dependencies: std::sync::Arc<[infra::health::Dependency]>,
) {
    use axum::http::{StatusCode, header};
    let app = axum::Router::new()
        .route(
            infra::health::LIVE_PATH,
            axum::routing::get(|| async {
                (
                    [(header::CONTENT_TYPE, "application/json")],
                    infra::health::LIVE_BODY,
                )
            }),
        )
        .route(
            infra::health::READY_PATH,
            axum::routing::get(move || {
                let dependencies = dependencies.clone();
                async move {
                    let report = infra::health::readiness(&dependencies).await;
                    let status =
                        StatusCode::from_u16(report.status_code()).unwrap_or(StatusCode::SERVICE_UNAVAILABLE);
                    (
                        status,
                        [(header::CONTENT_TYPE, "application/json")],
                        report.to_json(),
                    )
                }
            }),
        );
    let server = axum::serve(listener, app).with_graceful_shutdown(async move { token.cancelled().await });
    if let Err(err) = server.await {
        tracing::error!(error = %err, "health endpoint stopped with an error");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn readiness_reports_unreachable_dependencies() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_addr = closed.local_addr().unwrap().to_string();
        drop(closed);
        let token = CancellationToken::new();
        let server = tokio::spawn(serve_health(
            listener,
            token.clone(),
            std::sync::Arc::from([infra::health::Dependency::Tcp {
                name: "valkey",
                address: closed_addr,
            }]),
        ));

        infra::health::probe(addr, infra::health::LIVE_PATH, infra::health::PROBE_TIMEOUT)
            .await
            .unwrap();
        let ready = infra::health::probe(addr, infra::health::READY_PATH, infra::health::PROBE_TIMEOUT).await;
        assert!(
            matches!(&ready, Err(infra::health::ProbeError::Status(line)) if line.contains("503")),
            "{ready:?}"
        );
        token.cancel();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn health_endpoint_answers_until_cancelled() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let token = CancellationToken::new();
        let server = tokio::spawn(serve_health(listener, token.clone(), std::sync::Arc::from([])));

        infra::health::probe(addr, infra::health::LIVE_PATH, infra::health::PROBE_TIMEOUT)
            .await
            .unwrap();
        assert!(
            infra::health::probe(addr, "/other", infra::health::PROBE_TIMEOUT)
                .await
                .is_err(),
            "only the health endpoint exists"
        );

        token.cancel();
        tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .expect("stops when cancelled")
            .unwrap();
    }
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[tokio::test]
    async fn in_flight_batch_finishes_after_cancellation() {
        let token = CancellationToken::new();
        let started = Arc::new(AtomicU32::new(0));
        let finished = Arc::new(AtomicU32::new(0));

        let worker = {
            let (token, started, finished) = (token.clone(), started.clone(), finished.clone());
            tokio::spawn(run_loop(token, Duration::from_millis(10), move || {
                let (started, finished) = (started.clone(), finished.clone());
                async move {
                    started.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    finished.fetch_add(1, Ordering::SeqCst);
                    Batch::Processed
                }
            }))
        };

        tokio::time::sleep(Duration::from_millis(50)).await;
        token.cancel();
        worker.await.unwrap();

        assert_eq!(started.load(Ordering::SeqCst), 1);
        assert_eq!(finished.load(Ordering::SeqCst), 1, "the started batch completed");
    }

    #[tokio::test]
    async fn idle_loop_stops_without_waiting_for_the_poll_interval() {
        let token = CancellationToken::new();
        let worker = tokio::spawn(run_loop(token.clone(), Duration::from_secs(60), || async {
            Batch::Idle
        }));
        tokio::time::sleep(Duration::from_millis(20)).await;
        token.cancel();
        tokio::time::timeout(Duration::from_secs(1), worker)
            .await
            .expect("loop stopped promptly")
            .unwrap();
    }

    #[tokio::test]
    async fn processed_batches_are_polled_back_to_back() {
        let token = CancellationToken::new();
        let calls = Arc::new(AtomicU32::new(0));
        let worker = {
            let (token, calls) = (token.clone(), calls.clone());
            tokio::spawn(run_loop(token.clone(), Duration::from_secs(60), move || {
                let (token, calls) = (token.clone(), calls.clone());
                async move {
                    if calls.fetch_add(1, Ordering::SeqCst) == 4 {
                        token.cancel();
                    }
                    Batch::Processed
                }
            }))
        };
        tokio::time::timeout(Duration::from_secs(1), worker)
            .await
            .expect("no poll interval between processed batches")
            .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 5);
    }
}
