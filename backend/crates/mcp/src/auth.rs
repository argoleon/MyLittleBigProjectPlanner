//! Who calls (L16-US01): every request to `/mcp` carries an OAuth access
//! token of the tenant whose address it calls, issued for its MCP server.
//!
//! The MCP server cannot read tokens itself: it asks the API
//! (`GET /api/v1/me/token`) on every request, so a revoked or expired token
//! is refused at once, and instances share nothing. A request without a
//! token, or with one the API refuses or that was issued for another
//! resource, gets 401 with `WWW-Authenticate` pointing to the protected
//! resource metadata (RFC 9728), where the client finds the authorization
//! server and starts over.

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, HOST, RETRY_AFTER, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use reqwest::Method;
use serde::Deserialize;

use crate::api::ApiClient;

/// Path of the MCP server's protected resource metadata, served by the API
/// on each tenant's address.
pub const RESOURCE_METADATA_PATH: &str = "/.well-known/oauth-protected-resource/mcp";

/// The caller of a request to `/mcp`, once its token is checked: what the
/// tools call the API with.
#[derive(Debug, Clone)]
pub struct Caller {
    /// The OAuth access token, sent on to the API.
    pub token: String,
    /// The host the client called: the tenant's address.
    pub host: String,
    pub tenant_slug: String,
    /// The member the token acts for.
    pub principal_id: String,
    pub principal_name: String,
    /// What the member granted the client.
    pub scopes: Vec<String>,
}

/// What `GET /api/v1/me/token` answers.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Credential {
    kind: String,
    audience: Option<String>,
    #[serde(default)]
    scopes: Option<Vec<String>>,
    tenant_slug: String,
    principal_id: String,
    principal_name: String,
}

/// Why a request is refused.
#[derive(Debug)]
enum Refusal {
    /// No token, or one that does not work here: authorize again.
    Unauthorized(Option<&'static str>),
    /// An answer of the API to pass on as it is (403, 404, 429).
    Api(Box<Response>),
    /// The API cannot be reached, or answered something unexpected.
    Unavailable,
}

/// The middleware of `/mcp`: lets through the requests whose token the API
/// accepts and that was issued for the MCP server, with their [`Caller`].
pub async fn authenticate(State(api): State<ApiClient>, mut request: Request, next: Next) -> Response {
    let Some(host) = host_of(request.headers()) else {
        return (StatusCode::BAD_REQUEST, "a Host header is required").into_response();
    };
    let outcome = match bearer(request.headers()) {
        None => Err(Refusal::Unauthorized(None)),
        Some(token) => check(&api, &host, token).await,
    };
    match outcome {
        Ok(caller) => {
            request.extensions_mut().insert(caller);
            next.run(request).await
        }
        Err(Refusal::Unauthorized(description)) => challenge(&api, &host, description).await,
        Err(Refusal::Api(response)) => *response,
        Err(Refusal::Unavailable) => unavailable(),
    }
}

fn host_of(headers: &HeaderMap) -> Option<String> {
    headers
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
}

/// The token of `Authorization: Bearer …`.
fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
}

/// Asks the API who `token` is, on the tenant of `host`.
async fn check(api: &ApiClient, host: &str, token: &str) -> Result<Caller, Refusal> {
    let response = api
        .request(Method::GET, host, token, "/api/v1/me/token")
        .send()
        .await
        .map_err(|err| {
            tracing::warn!(error = %err, "the API cannot be reached");
            Refusal::Unavailable
        })?;
    match response.status().as_u16() {
        200 => {}
        401 => {
            return Err(Refusal::Unauthorized(Some(
                "the access token is invalid, expired or revoked",
            )));
        }
        403 | 404 | 429 => return Err(Refusal::Api(Box::new(passed_on(response).await))),
        status => {
            tracing::warn!(status, "unexpected answer of the API to a token check");
            return Err(Refusal::Unavailable);
        }
    }
    let credential: Credential = response.json().await.map_err(|err| {
        tracing::warn!(error = %err, "unreadable answer of the API to a token check");
        Refusal::Unavailable
    })?;
    if credential.kind != "oauth" || credential.audience.as_deref() != Some("mcp") {
        return Err(Refusal::Unauthorized(Some(
            "the access token was not issued for this MCP server",
        )));
    }
    Ok(Caller {
        token: token.to_owned(),
        host: host.to_owned(),
        tenant_slug: credential.tenant_slug,
        principal_id: credential.principal_id,
        principal_name: credential.principal_name,
        scopes: credential.scopes.unwrap_or_default(),
    })
}

/// An answer of the API, with its status, body and the headers a client acts
/// on (`Retry-After`, `RateLimit-*`).
async fn passed_on(response: reqwest::Response) -> Response {
    let status = StatusCode::from_u16(response.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut headers = HeaderMap::new();
    for (name, value) in response.headers() {
        if name == CONTENT_TYPE || name == RETRY_AFTER || name.as_str().starts_with("ratelimit-") {
            headers.insert(name.clone(), value.clone());
        }
    }
    let body = response.bytes().await.unwrap_or_default();
    (status, headers, Body::from(body)).into_response()
}

/// 401 with the address of the protected resource metadata, read from the
/// API: the tenant's public address is the API's to know.
async fn challenge(api: &ApiClient, host: &str, description: Option<&str>) -> Response {
    let response = match api
        .anonymous(Method::GET, host, RESOURCE_METADATA_PATH)
        .send()
        .await
    {
        Ok(response) => response,
        Err(err) => {
            tracing::warn!(error = %err, "the API cannot be reached");
            return unavailable();
        }
    };
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        // No tenant at this address.
        return passed_on(response).await;
    }
    #[derive(Deserialize)]
    struct Metadata {
        resource: String,
    }
    let Ok(metadata) = response.json::<Metadata>().await else {
        return unavailable();
    };
    let address = metadata
        .resource
        .strip_suffix("/mcp")
        .unwrap_or(&metadata.resource)
        .to_owned();
    let header = www_authenticate(&format!("{address}{RESOURCE_METADATA_PATH}"), description);
    let mut response = (
        StatusCode::UNAUTHORIZED,
        axum::Json(serde_json::json!({
            "error": if description.is_some() { "invalid_token" } else { "unauthorized" },
            "error_description": description.unwrap_or("an OAuth access token is required"),
        })),
    )
        .into_response();
    if let Ok(value) = HeaderValue::from_str(&header) {
        response.headers_mut().insert(WWW_AUTHENTICATE, value);
    }
    response
}

/// The `WWW-Authenticate` challenge of a 401 (RFC 6750, RFC 9728).
fn www_authenticate(metadata_url: &str, description: Option<&str>) -> String {
    match description {
        None => format!("Bearer resource_metadata=\"{metadata_url}\""),
        Some(description) => format!(
            "Bearer error=\"invalid_token\", error_description=\"{description}\", resource_metadata=\"{metadata_url}\""
        ),
    }
}

fn unavailable() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [(RETRY_AFTER, HeaderValue::from_static("5"))],
        "the API is not available",
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bearer_token_is_read_whatever_the_case_of_its_scheme() {
        let mut headers = HeaderMap::new();
        assert_eq!(bearer(&headers), None);
        headers.insert(AUTHORIZATION, HeaderValue::from_static("Bearer mlbpp_oat_abc"));
        assert_eq!(bearer(&headers), Some("mlbpp_oat_abc"));
        headers.insert(AUTHORIZATION, HeaderValue::from_static("bearer  mlbpp_oat_abc "));
        assert_eq!(bearer(&headers), Some("mlbpp_oat_abc"));
        headers.insert(AUTHORIZATION, HeaderValue::from_static("Basic dXNlcjpwYXNz"));
        assert_eq!(bearer(&headers), None);
        headers.insert(AUTHORIZATION, HeaderValue::from_static("Bearer "));
        assert_eq!(bearer(&headers), None);
    }

    #[test]
    fn the_challenge_points_to_the_metadata_and_says_why_a_token_failed() {
        let url = "https://acme.example.org/.well-known/oauth-protected-resource/mcp";
        assert_eq!(
            www_authenticate(url, None),
            "Bearer resource_metadata=\"https://acme.example.org/.well-known/oauth-protected-resource/mcp\""
        );
        assert_eq!(
            www_authenticate(url, Some("expired")),
            "Bearer error=\"invalid_token\", error_description=\"expired\", \
             resource_metadata=\"https://acme.example.org/.well-known/oauth-protected-resource/mcp\""
        );
    }
}
