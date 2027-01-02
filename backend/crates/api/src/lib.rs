//! REST API service.
//!
//! [`app`] builds the full router; [`serve`] runs it with graceful shutdown.
//! Every route goes through the shared request layer in [`middleware`], so
//! no feature can forget request IDs, timeouts or body limits.

pub mod absences;
pub mod account;
pub mod anonymous_requests;
pub mod api_quota;
pub mod api_tokens;
pub mod assignments;
pub mod auth;
pub mod automations;
pub mod boards;
pub mod bulk_actions;
pub mod calendars;
pub mod capacity;
pub mod cli;
pub mod config_fields;
pub mod configs;
pub mod correlation;
pub mod dashboards;
pub mod day_capacity;
pub mod epics;
pub mod etag;
pub mod events;
pub mod external_sources;
pub mod extract;
pub mod fields;
pub mod forced_overloads;
pub mod formulas;
pub mod gantt;
pub mod gdpr;
pub mod grants;
pub mod groups;
pub mod hierarchy;
pub mod idempotency;
pub mod imports;
pub mod invitations;
pub mod issue_attachments;
pub mod issue_changes;
pub mod issue_comments;
pub mod issue_history;
pub mod issue_links;
pub mod issue_reschedule;
pub mod issue_transitions;
pub mod issue_types;
pub mod issues;
pub mod list_exports;
pub mod me;
pub mod members;
pub mod mfa;
pub mod middleware;
pub mod migrations;
pub mod nodes;
pub mod notification_rules;
pub mod notifications;
pub mod oauth;
pub mod oauth_consent;
pub mod openapi;
pub mod pagination;
pub mod permissions;
pub mod platform;
pub mod portal_auth;
pub mod portal_emails;
pub mod portal_invitations;
pub mod portal_logos;
pub mod portal_quota;
pub mod portal_requests;
pub mod portals;
pub mod problem;
pub mod project_options;
pub mod query_assist;
pub mod recurring_series;
pub mod reference_items;
pub mod remaining_work;
pub mod request_types;
pub mod resource_replacement;
pub mod resources;
pub mod roles;
mod routes;
pub mod saved_filters;
pub mod scopes;
pub mod screens;
pub mod search;
pub mod service_accounts;
pub mod sprints;
pub mod sso;
pub mod teams;
pub mod tenant;
pub mod tenant_exports;
pub mod themes;
pub mod time_entries;
pub mod transition_rules;
pub mod versions;
pub mod workflows;
pub mod workload_aggregates;
pub mod workload_availability;
pub mod workload_conflicts;
pub mod workload_heatmap;

use std::future::{Future, IntoFuture};
use std::time::Duration;

use axum::Router;
use tokio::net::TcpListener;

pub use auth::Auth;
pub use middleware::{HttpSettings, with_middleware};
pub use tenant::{AppState, PublicTenantTx, TenantTx};

/// The complete API router, with the shared request layer applied.
pub fn app(state: AppState, settings: &HttpSettings) -> Router {
    with_middleware(routes::router(state), settings)
}

/// Serves `app` on `listener` until `shutdown` resolves, then lets in-flight
/// requests finish for at most `grace` before returning.
pub async fn serve(
    listener: TcpListener,
    app: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
    grace: Duration,
) -> std::io::Result<()> {
    let (signalled_tx, signalled_rx) = tokio::sync::oneshot::channel::<()>();
    // The peer address is the client's IP when no proxy forwards it (rate limits).
    let app = app.into_make_service_with_connect_info::<std::net::SocketAddr>();
    let server = axum::serve(listener, app).with_graceful_shutdown(async move {
        shutdown.await;
        // The receiver is only gone if `serve` itself returned; nothing to do then.
        let _ = signalled_tx.send(());
    });
    let mut server = tokio::spawn(server.into_future());

    tokio::select! {
        res = &mut server => return flatten(res),
        _ = signalled_rx => {}
    }

    if let Ok(res) = tokio::time::timeout(grace, &mut server).await {
        flatten(res)
    } else {
        tracing::warn!(
            grace_secs = grace.as_secs(),
            "grace period elapsed, aborting in-flight requests"
        );
        server.abort();
        Ok(())
    }
}

fn flatten(res: Result<std::io::Result<()>, tokio::task::JoinError>) -> std::io::Result<()> {
    res.map_err(std::io::Error::other)?
}
