//! The OAuth 2.1 endpoints of each tenant's authorization server
//! (specification §15 and §16, L15-US03), on the tenant's host. Rules in
//! `domain::oauth`, storage in `infra::oauth`.
//!
//! - `GET /.well-known/oauth-authorization-server`: metadata (RFC 8414).
//! - `GET /.well-known/oauth-protected-resource[/mcp|/api/v1]`: the
//!   protected resources (RFC 9728), as MCP clients look them up.
//! - `POST /api/oauth/token`: the authorization code grant with PKCE `S256`
//!   and the refresh token grant, with rotation (RFC 6749, OAuth 2.1).
//! - `POST /api/oauth/revoke`: token revocation (RFC 7009).
//! - `POST /api/oauth/register`: dynamic client registration (RFC 7591),
//!   public clients only, unless the tenant admin turned it off.
//!
//! The authorization endpoint is the consent page of the web application
//! (`/oauth/authorize`), which calls [`crate::oauth_consent`]. These
//! endpoints follow the OAuth standards, not the REST conventions of
//! `/api/v1`: form bodies, `{"error", "error_description"}` errors. They are
//! not part of the REST contract; the metadata documents them. They accept
//! cross-origin requests without credentials, for browser-based clients.

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use domain::api_tokens::Scope;
use domain::oauth::{
    ACCESS_TOKEN_LIFETIME_SECS, Audience, ClientKind, NewClient, RefreshOutcome, format_scope_param, narrows,
    offered_scopes, parse_scope_param, refresh_outcome, valid_code_verifier, validate_new_client,
};
use infra::oauth::{Client, IssuedTokens};
use serde_json::{Value, json};
use time::OffsetDateTime;
use tower_http::cors::{Any, CorsLayer};

use crate::problem::Problem;
use crate::tenant::{AppState, PublicTenantTx};

/// Path of the consent page of the web application.
pub const AUTHORIZE_PATH: &str = "/oauth/authorize";
pub const TOKEN_PATH: &str = "/api/oauth/token";
pub const REVOKE_PATH: &str = "/api/oauth/revoke";
pub const REGISTER_PATH: &str = "/api/oauth/register";

/// The routes of the authorization server.
pub fn routes() -> Router<AppState> {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([Method::GET, Method::POST])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE]);
    Router::new()
        .route("/.well-known/oauth-authorization-server", get(metadata))
        .route(
            "/.well-known/oauth-protected-resource",
            get(root_resource_metadata),
        )
        .route(
            "/.well-known/oauth-protected-resource/{*path}",
            get(resource_metadata),
        )
        .route(TOKEN_PATH, post(token))
        .route(REVOKE_PATH, post(revoke))
        .route(REGISTER_PATH, post(register))
        .layer(cors)
}

/// The issuer of the tenant `slug`: its address.
pub(crate) fn issuer(state: &AppState, slug: &str) -> String {
    state.auth.public_url().for_tenant(slug)
}

fn scope_codes() -> Vec<&'static str> {
    Scope::ALL.iter().map(|s| s.as_str()).collect()
}

/// JSON that no cache keeps (tokens, secrets, registrations).
fn no_store(status: StatusCode, body: &Value) -> Response {
    let mut response = (status, axum::Json(body)).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    response
}

/// An error of the OAuth endpoints: `{"error", "error_description"}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OAuthError {
    status: StatusCode,
    error: &'static str,
    description: &'static str,
}

impl OAuthError {
    const fn bad(error: &'static str, description: &'static str) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            error,
            description,
        }
    }

    const fn invalid_grant(description: &'static str) -> Self {
        Self::bad("invalid_grant", description)
    }

    const fn invalid_client() -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            error: "invalid_client",
            description: "unknown client, or wrong client credentials",
        }
    }
}

impl IntoResponse for OAuthError {
    fn into_response(self) -> Response {
        let mut response = no_store(
            self.status,
            &json!({"error": self.error, "error_description": self.description}),
        );
        if self.status == StatusCode::UNAUTHORIZED {
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Basic"));
        }
        response
    }
}

/// The answer of an endpoint: an OAuth error, or a failure of ours.
enum Failure {
    OAuth(OAuthError),
    Internal(Problem),
}

impl From<OAuthError> for Failure {
    fn from(error: OAuthError) -> Self {
        Self::OAuth(error)
    }
}

impl From<Problem> for Failure {
    fn from(problem: Problem) -> Self {
        Self::Internal(problem)
    }
}

impl From<sqlx::Error> for Failure {
    fn from(error: sqlx::Error) -> Self {
        Self::Internal(error.into())
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        match self {
            Self::OAuth(error) => error.into_response(),
            Self::Internal(problem) => problem.into_response(),
        }
    }
}

// --- Metadata ---------------------------------------------------------------------------

/// `GET /.well-known/oauth-authorization-server` (RFC 8414).
async fn metadata(State(state): State<AppState>, mut tx: PublicTenantTx) -> Result<Response, Problem> {
    let dynamic = infra::auth_policy::get(&mut tx)
        .await?
        .settings
        .oauth_dynamic_registration;
    let issuer = issuer(&state, tx.slug());
    tx.commit().await?;
    Ok(axum::Json(authorization_server_metadata(&issuer, dynamic)).into_response())
}

fn authorization_server_metadata(issuer: &str, dynamic_registration: bool) -> Value {
    let auth_methods = ["none", "client_secret_basic", "client_secret_post"];
    let mut metadata = json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{issuer}{AUTHORIZE_PATH}"),
        "token_endpoint": format!("{issuer}{TOKEN_PATH}"),
        "revocation_endpoint": format!("{issuer}{REVOKE_PATH}"),
        "scopes_supported": scope_codes(),
        "response_types_supported": ["code"],
        "response_modes_supported": ["query"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "token_endpoint_auth_methods_supported": auth_methods,
        "revocation_endpoint_auth_methods_supported": auth_methods,
        "code_challenge_methods_supported": ["S256"],
        "authorization_response_iss_parameter_supported": true,
        "service_documentation": format!("{issuer}{}", crate::openapi::DOCS_PATH),
    });
    if dynamic_registration {
        metadata["registration_endpoint"] = json!(format!("{issuer}{REGISTER_PATH}"));
    }
    metadata
}

/// `GET /.well-known/oauth-protected-resource` (RFC 9728): the tenant's
/// address as a whole.
async fn root_resource_metadata(
    State(state): State<AppState>,
    tx: PublicTenantTx,
) -> Result<Response, Problem> {
    let issuer = issuer(&state, tx.slug());
    tx.commit().await?;
    Ok(axum::Json(protected_resource_metadata(&issuer, Audience::Tenant)).into_response())
}

/// `GET /.well-known/oauth-protected-resource/{path}`: the MCP server
/// (`mcp`) or the REST API (`api/v1`).
async fn resource_metadata(
    State(state): State<AppState>,
    Path(path): Path<String>,
    tx: PublicTenantTx,
) -> Result<Response, Problem> {
    let path = format!("/{}", path.trim_end_matches('/'));
    let audience = [Audience::Mcp, Audience::Api]
        .into_iter()
        .find(|audience| audience.path() == path)
        .ok_or(Problem::new(crate::problem::ErrorCode::NotFound))?;
    let issuer = issuer(&state, tx.slug());
    tx.commit().await?;
    Ok(axum::Json(protected_resource_metadata(&issuer, audience)).into_response())
}

fn protected_resource_metadata(issuer: &str, audience: Audience) -> Value {
    json!({
        "resource": audience.resource(issuer),
        "authorization_servers": [issuer],
        "scopes_supported": scope_codes(),
        "bearer_methods_supported": ["header"],
        "resource_name": "My Little Big Project Planner",
        "resource_documentation": format!("{issuer}{}", crate::openapi::DOCS_PATH),
    })
}

// --- Form bodies and client authentication --------------------------------------------------

/// The parameters of a form body; `invalid_request` when one is repeated
/// (RFC 6749 §3.2).
fn form(body: &[u8]) -> Result<Vec<(String, String)>, OAuthError> {
    let params: Vec<(String, String)> = url::form_urlencoded::parse(body).into_owned().collect();
    for (i, (name, _)) in params.iter().enumerate() {
        if params[..i].iter().any(|(other, _)| other == name) {
            return Err(OAuthError::bad("invalid_request", "a parameter is repeated"));
        }
    }
    Ok(params)
}

fn param<'a>(params: &'a [(String, String)], name: &str) -> Option<&'a str> {
    params
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
        .filter(|v| !v.is_empty())
}

/// The client id and secret of `Authorization: Basic` (RFC 6749 §2.3.1).
fn basic_credentials(headers: &HeaderMap) -> Result<Option<(String, String)>, OAuthError> {
    let Some(value) = headers.get(header::AUTHORIZATION) else {
        return Ok(None);
    };
    let value = value.to_str().map_err(|_| OAuthError::invalid_client())?;
    let Some((scheme, encoded)) = value.split_once(' ') else {
        return Err(OAuthError::invalid_client());
    };
    if !scheme.eq_ignore_ascii_case("basic") {
        return Err(OAuthError::invalid_client());
    }
    let decoded = STANDARD
        .decode(encoded.trim())
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .ok_or(OAuthError::invalid_client())?;
    let (id, secret) = decoded.split_once(':').ok_or(OAuthError::invalid_client())?;
    // Our ids and secrets are URL-safe: percent-decoding changes nothing.
    Ok(Some((id.to_owned(), secret.to_owned())))
}

/// The client of the request, authenticated: a confidential client with
/// its secret (Basic or in the body), a public client with none.
async fn authenticate_client(
    tx: &mut PublicTenantTx,
    headers: &HeaderMap,
    params: &[(String, String)],
) -> Result<Client, Failure> {
    let basic = basic_credentials(headers)?;
    let body_id = param(params, "client_id");
    let body_secret = param(params, "client_secret");
    let (client_id, secret) = match &basic {
        Some((id, secret)) => {
            if body_id.is_some_and(|body| body != id) || body_secret.is_some() {
                return Err(OAuthError::bad("invalid_request", "client credentials sent twice").into());
            }
            (id.as_str(), Some(secret.as_str()))
        }
        None => (
            body_id.ok_or(OAuthError::bad("invalid_request", "client_id is required"))?,
            body_secret,
        ),
    };
    let client = infra::oauth::find_client(tx, client_id)
        .await?
        .ok_or(OAuthError::invalid_client())?;
    let authenticated = match (client.kind, secret) {
        (ClientKind::Confidential, Some(secret)) => client.secret_matches(secret),
        (ClientKind::Public, None) => true,
        _ => false,
    };
    if authenticated {
        Ok(client)
    } else {
        Err(OAuthError::invalid_client().into())
    }
}

/// Whether `account` is still an active internal member of the tenant, and
/// the scopes of `scopes` they may still hold.
async fn still_entitled(
    tx: &mut PublicTenantTx,
    account: uuid::Uuid,
    scopes: &[Scope],
) -> Result<Vec<Scope>, Failure> {
    let member = infra::accounts::find(tx, account)
        .await?
        .filter(|member| member.active && member.account_type.reaches_internal_app())
        .ok_or(OAuthError::invalid_grant(
            "the member who authorized it left, or was suspended",
        ))?;
    let scopes = offered_scopes(Some(scopes), member.account_type, member.tenant_role);
    if scopes.is_empty() {
        return Err(OAuthError::invalid_grant("the member may no longer hold these scopes").into());
    }
    Ok(scopes)
}

// --- Token ----------------------------------------------------------------------------------------

/// `POST /api/oauth/token`.
async fn token(
    State(state): State<AppState>,
    mut tx: PublicTenantTx,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // Codes and refresh tokens consumed by a refused request stay consumed:
    // the transaction is committed whatever the OAuth answer.
    let issuer = issuer(&state, tx.slug());
    let outcome = exchange(&mut tx, &issuer, &headers, &body).await;
    let outcome = match outcome {
        Err(Failure::Internal(problem)) => return problem.into_response(),
        outcome => outcome,
    };
    if let Err(problem) = tx.commit().await {
        return problem.into_response();
    }
    match outcome {
        Ok(tokens) => no_store(
            StatusCode::OK,
            &json!({
                "access_token": tokens.access_token,
                "token_type": "Bearer",
                "expires_in": ACCESS_TOKEN_LIFETIME_SECS,
                "refresh_token": tokens.refresh_token,
                "scope": format_scope_param(&tokens.scopes),
            }),
        ),
        Err(failure) => failure.into_response(),
    }
}

async fn exchange(
    tx: &mut PublicTenantTx,
    issuer: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<IssuedTokens, Failure> {
    let params = form(body)?;
    let client = authenticate_client(tx, headers, &params).await?;
    match param(&params, "grant_type") {
        Some("authorization_code") => exchange_code(tx, issuer, &client, &params).await,
        Some("refresh_token") => refresh(tx, issuer, &client, &params).await,
        Some(_) => Err(OAuthError::bad(
            "unsupported_grant_type",
            "authorization_code or refresh_token only",
        )
        .into()),
        None => Err(OAuthError::bad("invalid_request", "grant_type is required").into()),
    }
}

async fn exchange_code(
    tx: &mut PublicTenantTx,
    issuer: &str,
    client: &Client,
    params: &[(String, String)],
) -> Result<IssuedTokens, Failure> {
    let value = param(params, "code").ok_or(OAuthError::bad("invalid_request", "code is required"))?;
    let verifier = param(params, "code_verifier")
        .ok_or(OAuthError::bad("invalid_request", "code_verifier is required"))?;
    // Row-level security: a code of another tenant is not found.
    let code = infra::oauth::take_code(tx, value)
        .await?
        .filter(|code| code.client == client.id)
        .ok_or(OAuthError::invalid_grant("unknown code"))?;
    if code.used {
        // A replay: whoever holds the tokens of the first exchange loses them.
        infra::oauth::revoke_family(tx, code.id).await?;
        tracing::warn!(oauth_client = %client.client_id, "OAuth code used twice: its tokens are revoked");
        return Err(OAuthError::invalid_grant("code already used").into());
    }
    if code.expires_at <= OffsetDateTime::now_utc() || code.grant_revoked {
        return Err(OAuthError::invalid_grant("code expired").into());
    }
    if param(params, "redirect_uri").is_some_and(|uri| uri != code.redirect_uri) {
        return Err(OAuthError::invalid_grant("redirect_uri differs from the authorization request").into());
    }
    if !valid_code_verifier(verifier) || !infra::oauth::pkce_matches(verifier, &code.code_challenge) {
        return Err(OAuthError::invalid_grant("code_verifier does not match").into());
    }
    same_resource(issuer, params, code.audience)?;
    let scopes = still_entitled(tx, code.account_id, &code.scopes).await?;
    let tokens =
        infra::oauth::issue_tokens(tx, code.grant_id, code.id, &scopes, &scopes, code.audience).await?;
    tracing::info!(oauth_client = %client.client_id, oauth_grant = %code.grant_id, "OAuth code exchanged");
    Ok(tokens)
}

/// RFC 8707 at the token endpoint: a `resource` named there must be the one
/// the authorization was for. Tokens never change resource.
fn same_resource(issuer: &str, params: &[(String, String)], audience: Audience) -> Result<(), Failure> {
    let Some(resource) = param(params, "resource") else {
        return Ok(());
    };
    if Audience::of_resource(resource, issuer) == Some(audience) {
        Ok(())
    } else {
        Err(OAuthError::bad("invalid_target", "not the resource the authorization was for").into())
    }
}

async fn refresh(
    tx: &mut PublicTenantTx,
    issuer: &str,
    client: &Client,
    params: &[(String, String)],
) -> Result<IssuedTokens, Failure> {
    let value = param(params, "refresh_token")
        .ok_or(OAuthError::bad("invalid_request", "refresh_token is required"))?;
    let token = infra::oauth::find_refresh_token(tx, value)
        .await?
        .filter(|token| token.client == client.id)
        .ok_or(OAuthError::invalid_grant("unknown refresh token"))?;
    let now = OffsetDateTime::now_utc().unix_timestamp();
    match refresh_outcome(
        token.used_at.map(OffsetDateTime::unix_timestamp),
        token.revoked_at.map(OffsetDateTime::unix_timestamp),
        token.expires_at.unix_timestamp(),
        now,
    ) {
        RefreshOutcome::Rotate => {}
        RefreshOutcome::Reused => {
            infra::oauth::revoke_family(tx, token.family_id).await?;
            tracing::warn!(oauth_client = %client.client_id, oauth_grant = %token.grant_id,
                "OAuth refresh token used twice: its family is revoked");
            return Err(OAuthError::invalid_grant("refresh token already used").into());
        }
        RefreshOutcome::Refused => {
            return Err(OAuthError::invalid_grant("refresh token expired or revoked").into());
        }
    }
    let held = still_entitled(tx, token.account_id, &token.scopes).await?;
    let scopes = match param(params, "scope") {
        None => held.clone(),
        Some(asked) => {
            let asked = parse_scope_param(asked).ok_or(OAuthError::bad("invalid_scope", "unknown scope"))?;
            if asked.is_empty() || !narrows(&asked, &held) {
                return Err(OAuthError::bad("invalid_scope", "more than was granted").into());
            }
            asked
        }
    };
    same_resource(issuer, params, token.audience)?;
    infra::oauth::mark_refresh_token_used(tx, token.id).await?;
    let tokens = infra::oauth::issue_tokens(
        tx,
        token.grant_id,
        token.family_id,
        &scopes,
        &held,
        token.audience,
    )
    .await?;
    Ok(tokens)
}

// --- Revocation -------------------------------------------------------------------------------------

/// `POST /api/oauth/revoke` (RFC 7009): 200 whether the token existed.
async fn revoke(mut tx: PublicTenantTx, headers: HeaderMap, body: Bytes) -> Response {
    let outcome = async {
        let params = form(&body)?;
        let client = authenticate_client(&mut tx, &headers, &params).await?;
        let value = param(&params, "token").ok_or(OAuthError::bad("invalid_request", "token is required"))?;
        infra::oauth::revoke_token(&mut tx, value, client.id).await?;
        Ok::<(), Failure>(())
    }
    .await;
    if let Err(failure) = outcome {
        return failure.into_response();
    }
    match tx.commit().await {
        Ok(()) => StatusCode::OK.into_response(),
        Err(problem) => problem.into_response(),
    }
}

// --- Dynamic registration --------------------------------------------------------------------------

/// `POST /api/oauth/register` (RFC 7591).
async fn register(
    State(state): State<AppState>,
    crate::auth::ClientIp(ip): crate::auth::ClientIp,
    mut tx: PublicTenantTx,
    body: Bytes,
) -> Response {
    let key = format!("oauth-register:{}:{ip}", tx.tenant_id());
    match state
        .auth
        .limits
        .take(
            &key,
            domain::oauth::REGISTRATION_WINDOW,
            domain::oauth::MAX_REGISTRATIONS_PER_ADDRESS,
        )
        .await
    {
        Ok(true) => {}
        Ok(false) => return state.auth.too_many(&key).await.into_response(),
        Err(e) => return Problem::from(e).into_response(),
    }
    let outcome = registration(&mut tx, &body).await;
    match outcome {
        Ok(response) => match tx.commit().await {
            Ok(()) => response,
            Err(problem) => problem.into_response(),
        },
        Err(failure) => failure.into_response(),
    }
}

/// The client a registration request describes, unchecked.
fn requested_client(metadata: &Value) -> Result<NewClient, OAuthError> {
    let invalid = |description| OAuthError::bad("invalid_client_metadata", description);
    let strings = |name: &str| -> Result<Option<Vec<String>>, OAuthError> {
        match metadata.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| item.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
                .map(Some)
                .ok_or(invalid("a list of strings is expected")),
            Some(_) => Err(invalid("a list of strings is expected")),
        }
    };
    match metadata.get("token_endpoint_auth_method").and_then(Value::as_str) {
        None | Some("none") => {}
        Some(_) => {
            return Err(invalid(
                "only public clients (token_endpoint_auth_method none) may register",
            ));
        }
    }
    if strings("grant_types")?.is_some_and(|types| {
        types
            .iter()
            .any(|t| t != "authorization_code" && t != "refresh_token")
    }) {
        return Err(invalid("grant_types: authorization_code and refresh_token only"));
    }
    if strings("response_types")?.is_some_and(|types| types.iter().any(|t| t != "code")) {
        return Err(invalid("response_types: code only"));
    }
    let redirect_uris = strings("redirect_uris")?
        .filter(|uris| !uris.is_empty())
        .ok_or(OAuthError::bad(
            "invalid_redirect_uri",
            "redirect_uris is required",
        ))?;
    let name = metadata
        .get("client_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| default_name(&redirect_uris[0]));
    Ok(NewClient {
        name: name.chars().take(domain::oauth::CLIENT_NAME_MAX_CHARS).collect(),
        redirect_uris,
        kind: ClientKind::Public,
    })
}

/// A name for a client that gave none: the host, or the scheme, of its
/// first redirect URI.
fn default_name(uri: &str) -> String {
    url::Url::parse(uri)
        .ok()
        .and_then(|url| {
            url.host_str()
                .map(str::to_owned)
                .or_else(|| Some(url.scheme().to_owned()))
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Application".to_owned())
}

async fn registration(tx: &mut PublicTenantTx, body: &[u8]) -> Result<Response, Failure> {
    if !infra::auth_policy::get(tx)
        .await?
        .settings
        .oauth_dynamic_registration
    {
        return Err(OAuthError {
            status: StatusCode::FORBIDDEN,
            error: "access_denied",
            description: "this organization does not let applications register themselves",
        }
        .into());
    }
    let metadata: Value =
        serde_json::from_slice(body)
            .ok()
            .filter(Value::is_object)
            .ok_or(OAuthError::bad(
                "invalid_client_metadata",
                "a JSON object is expected",
            ))?;
    let client = validate_new_client(requested_client(&metadata)?).map_err(|errors| {
        if errors.iter().any(|e| e.field.starts_with("redirectUris")) {
            OAuthError::bad("invalid_redirect_uri", "a redirect URI is invalid")
        } else {
            OAuthError::bad("invalid_client_metadata", "client_name is invalid")
        }
    })?;
    let (client, _) = infra::oauth::create_client(tx, &client, true, None).await?;
    tracing::info!(oauth_client = %client.client_id, name = %client.name, "OAuth client registered itself");
    Ok(no_store(
        StatusCode::CREATED,
        &json!({
            "client_id": client.client_id,
            "client_id_issued_at": client.created_at.unix_timestamp(),
            "client_name": client.name,
            "redirect_uris": client.redirect_uris,
            "token_endpoint_auth_method": "none",
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_metadata_describes_the_endpoints_pkce_and_scopes() {
        let metadata = authorization_server_metadata("https://acme.example.org", true);
        assert_eq!(metadata["issuer"], "https://acme.example.org");
        assert_eq!(
            metadata["authorization_endpoint"],
            "https://acme.example.org/oauth/authorize"
        );
        assert_eq!(
            metadata["token_endpoint"],
            "https://acme.example.org/api/oauth/token"
        );
        assert_eq!(
            metadata["registration_endpoint"],
            "https://acme.example.org/api/oauth/register"
        );
        assert_eq!(metadata["code_challenge_methods_supported"], json!(["S256"]));
        assert_eq!(
            metadata["scopes_supported"].as_array().unwrap().len(),
            Scope::ALL.len()
        );
        let closed = authorization_server_metadata("https://acme.example.org", false);
        assert!(closed.get("registration_endpoint").is_none());
    }

    #[test]
    fn a_repeated_parameter_is_refused() {
        assert!(form(b"grant_type=refresh_token&refresh_token=a").is_ok());
        assert_eq!(form(b"code=a&code=b").unwrap_err().error, "invalid_request");
        assert_eq!(
            form(b"redirect_uri=https%3A%2F%2Fa.example%2Fcb").unwrap()[0].1,
            "https://a.example/cb"
        );
    }

    #[test]
    fn basic_credentials_are_read_from_the_header() {
        let mut headers = HeaderMap::new();
        assert_eq!(basic_credentials(&headers).unwrap(), None);
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_str(&format!("Basic {}", STANDARD.encode("id:se:cret"))).unwrap(),
        );
        assert_eq!(
            basic_credentials(&headers).unwrap(),
            Some(("id".to_owned(), "se:cret".to_owned()))
        );
        headers.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer x"));
        assert!(basic_credentials(&headers).is_err());
    }

    #[test]
    fn a_registration_asks_for_a_public_code_flow_client() {
        let client = requested_client(&json!({
            "client_name": "Claude",
            "redirect_uris": ["https://claude.ai/api/mcp/auth_callback"],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
            "scope": "tickets:read"
        }))
        .unwrap();
        assert_eq!(client.name, "Claude");
        assert_eq!(client.kind, ClientKind::Public);

        let unnamed = requested_client(&json!({"redirect_uris": ["http://127.0.0.1:6274/cb"]})).unwrap();
        assert_eq!(unnamed.name, "127.0.0.1");
        let native = requested_client(&json!({"redirect_uris": ["cursor://anysphere/cb"]})).unwrap();
        assert_eq!(native.name, "anysphere");

        for (metadata, error) in [
            (json!({}), "invalid_redirect_uri"),
            (json!({"redirect_uris": []}), "invalid_redirect_uri"),
            (
                json!({"redirect_uris": "https://a.example/cb"}),
                "invalid_client_metadata",
            ),
            (
                json!({"redirect_uris": ["https://a.example/cb"], "token_endpoint_auth_method": "client_secret_basic"}),
                "invalid_client_metadata",
            ),
            (
                json!({"redirect_uris": ["https://a.example/cb"], "grant_types": ["client_credentials"]}),
                "invalid_client_metadata",
            ),
            (
                json!({"redirect_uris": ["https://a.example/cb"], "response_types": ["token"]}),
                "invalid_client_metadata",
            ),
        ] {
            assert_eq!(
                requested_client(&metadata).unwrap_err().error,
                error,
                "{metadata}"
            );
        }
    }
}
