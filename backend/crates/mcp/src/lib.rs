//! MCP server (specification §16, L16). A thin service built on the official
//! Rust SDK (`rmcp`): it holds no business logic and no credential of its
//! own, and every tool calls the public API on behalf of the user, with the
//! OAuth access token the AI client got for it.
//!
//! - Streamable HTTP transport at `/mcp`, stateless: no session is kept, so
//!   any instance serves any request and the service scales horizontally.
//! - Each request is authenticated by the API ([`auth`]): a token of the
//!   tenant whose address is called, issued for its MCP server.
//! - `/health/live` and `/health/ready` (the API answers).

pub mod api;
pub mod auth;
pub mod server;
pub mod tools;

use std::sync::Arc;

use axum::Router;
use axum::http::{StatusCode, header};
use axum::routing::get;
use infra::health::Dependency;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};

pub use api::ApiClient;

/// Path of the MCP endpoint.
pub const MCP_PATH: &str = "/mcp";

/// Largest JSON-RPC request accepted.
const MAX_REQUEST_BYTES: usize = 1024 * 1024;

/// The application: the MCP endpoint, authenticated, and the health checks.
pub fn app(api: ApiClient) -> Router {
    let planner = server::Planner::new(api.clone());
    let config = StreamableHttpServerConfig::default()
        // Stateless: no session, every request stands alone.
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_sse_keep_alive(None)
        .with_max_request_body_bytes(MAX_REQUEST_BYTES)
        // Tenants are on their own hosts; the API checks the host of every
        // request against its tenants, with the token ([`auth`]).
        .disable_allowed_hosts();
    let mcp = StreamableHttpService::new(
        move || Ok(planner.clone()),
        Arc::new(NeverSessionManager::default()),
        config,
    );

    // The MCP server can serve only if the API answers.
    let dependencies: Arc<[Dependency]> = infra::health::address_of(api.base())
        .map(|address| Dependency::Http { name: "api", address })
        .into_iter()
        .collect();

    Router::new()
        .route_service(MCP_PATH, mcp)
        .route_layer(axum::middleware::from_fn_with_state(api, auth::authenticate))
        .route(
            infra::health::LIVE_PATH,
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "application/json")],
                    infra::health::LIVE_BODY,
                )
            }),
        )
        .route(
            infra::health::READY_PATH,
            get(move || {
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
        )
}
