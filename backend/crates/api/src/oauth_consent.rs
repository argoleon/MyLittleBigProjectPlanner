//! What the web application does for OAuth (L15-US03): the consent page
//! (`/oauth/authorize`, the authorization endpoint of [`crate::oauth`]), the
//! applications a member authorized (My account), and the clients a tenant
//! admin registers.
//!
//! The consent page passes the client's request on as it came:
//! `GET /oauth/authorization` checks it and describes what is asked,
//! `POST /oauth/authorization` records the member's answer and gives the
//! address the browser goes back to, with a code or an error. A request
//! naming an unknown client, or a redirect URI its client did not
//! register, is answered here (400) and never sent back: the address could
//! be an attacker's (RFC 6749 §4.1.2.1).

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use domain::oauth::{
    AuthorizationRequest, ClientKind, NewClient, answer_uri, check_authorization, offered_scopes,
    validate_new_client,
};
use infra::oauth::{Client, MyGrant};
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};

use crate::api_tokens::ScopeView;
use crate::extract::{ApiJson, ApiPath, ApiQuery};
use crate::portals::require_tenant_admin;
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::tenant::{AppState, TenantTx};

/// OpenAPI tag.
pub const TAG: &str = "oauth";

// --- Consent ------------------------------------------------------------------------------

/// The parameters of an authorization request, as the application sent
/// them to `/oauth/authorize`.
#[derive(Debug, Clone, Deserialize, IntoParams, ToSchema)]
#[into_params(parameter_in = Query)]
#[schema(as = OAuthAuthorizationRequest)]
pub struct RequestParams {
    client_id: Option<String>,
    redirect_uri: Option<String>,
    /// `code`.
    response_type: Option<String>,
    /// Space-separated scopes; none: every scope but `admin`.
    scope: Option<String>,
    /// Sent back as it came.
    state: Option<String>,
    code_challenge: Option<String>,
    /// `S256`.
    code_challenge_method: Option<String>,
    /// RFC 8707: the tenant's address, its `/mcp` or its `/api/v1`.
    resource: Option<String>,
}

impl RequestParams {
    fn request(&self) -> AuthorizationRequest {
        AuthorizationRequest {
            response_type: self.response_type.clone(),
            redirect_uri: self.redirect_uri.clone(),
            scope: self.scope.clone(),
            code_challenge: self.code_challenge.clone(),
            code_challenge_method: self.code_challenge_method.clone(),
            resource: self.resource.clone(),
        }
    }
}

/// The application asking for access.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = OAuthClientSummary)]
pub struct ClientSummary {
    #[schema(example = "Claude")]
    name: String,
    /// Registered by itself rather than by an admin: its name is its own
    /// claim.
    dynamic: bool,
    /// Where the browser goes back: the host of the redirect URI, or, for an
    /// application's own scheme, the scheme alone (`cursor:`): what follows
    /// it names no website.
    #[schema(example = "claude.ai")]
    returns_to: String,
}

impl ClientSummary {
    fn of(client: Client, redirect_uri: &str) -> Self {
        Self {
            name: client.name,
            dynamic: client.dynamic,
            returns_to: returns_to(redirect_uri),
        }
    }
}

/// The tenant the access is for.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = OAuthTenant)]
pub struct TenantSummary {
    #[schema(example = "Acme Industrie")]
    name: String,
    #[schema(example = "https://acme.example.org")]
    url: String,
}

/// What an authorization request asks, or where to send the browser back
/// when it cannot be granted (`redirectTo` and `client` only).
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = OAuthAuthorization)]
pub struct AuthorizationView {
    /// Set when the request is refused: the application's address with the
    /// error. Only `client` is then set too: the page goes there at once
    /// for an application an admin registered, and asks first for one that
    /// registered itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    redirect_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    client: Option<ClientSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tenant: Option<TenantSummary>,
    /// The scopes the application gets: those asked that the member may
    /// hold.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    scopes: Vec<ScopeView>,
}

/// The member's answer.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = OAuthDecision)]
pub struct DecisionBody {
    /// The request, as `GET /oauth/authorization` took it.
    request: RequestParams,
    /// `true`: authorize; `false`: refuse (`access_denied`).
    approve: bool,
}

/// Where the browser goes next.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = OAuthRedirect)]
pub struct RedirectView {
    #[schema(
        example = "https://claude.ai/api/mcp/auth_callback?code=mlbpp_oac_…&state=xyz&iss=https%3A%2F%2Facme.example.org"
    )]
    redirect_to: String,
}

/// `uri` with the parameters `params` added to its query, and the issuer
/// (RFC 9207).
fn answer(uri: &str, params: &[(&str, &str)], state: Option<&str>, issuer: &str) -> Result<String, Problem> {
    let mut url = url::Url::parse(uri).map_err(|_| Problem::new(ErrorCode::OAuthInvalidRedirectUri))?;
    {
        let mut query = url.query_pairs_mut();
        for (name, value) in params {
            query.append_pair(name, value);
        }
        if let Some(state) = state {
            query.append_pair("state", state);
        }
        query.append_pair("iss", issuer);
    }
    Ok(url.into())
}

/// The host of a web address `uri`; else its scheme, with its colon: the
/// host an application's own scheme carries (`evil://claude.ai`) is no
/// website, and must not pass for one.
fn returns_to(uri: &str) -> String {
    let Ok(url) = url::Url::parse(uri) else {
        return uri.to_owned();
    };
    match url.host_str() {
        Some(host) if matches!(url.scheme(), "http" | "https") => host.to_owned(),
        _ => format!("{}:", url.scheme()),
    }
}

/// A request checked: its client and where to answer, or the address
/// sending the error back.
enum Checked {
    Ask {
        client: Client,
        redirect_uri: String,
        scopes: Vec<domain::api_tokens::Scope>,
        code_challenge: String,
        audience: domain::oauth::Audience,
    },
    Refused {
        client: Client,
        redirect_to: String,
    },
}

async fn check(tx: &mut TenantTx, state: &AppState, params: &RequestParams) -> Result<Checked, Problem> {
    let client_id = params
        .client_id
        .as_deref()
        .ok_or(Problem::new(ErrorCode::OAuthInvalidClient))?;
    let client = infra::oauth::find_client(tx, client_id)
        .await?
        .ok_or(Problem::new(ErrorCode::OAuthInvalidClient))?;
    let request = params.request();
    let redirect_uri = answer_uri(&request, &client.redirect_uris)
        .ok_or(Problem::new(ErrorCode::OAuthInvalidRedirectUri))?;
    let issuer = crate::oauth::issuer(state, tx.slug());
    let refuse = |error: &str, description: &str| {
        answer(
            &redirect_uri,
            &[("error", error), ("error_description", description)],
            params.state.as_deref(),
            &issuer,
        )
    };
    let refused = |client: Client, redirect_to: String| Checked::Refused { client, redirect_to };
    let checked = match check_authorization(&request, redirect_uri.clone(), &issuer) {
        Ok(checked) => checked,
        Err(error) => return Ok(refused(client, refuse(error.error, error.description)?)),
    };
    let member = tx.member();
    let scopes = offered_scopes(checked.scopes.as_deref(), member.account_type, member.tenant_role);
    if scopes.is_empty() {
        return Ok(refused(
            client,
            refuse("invalid_scope", "none of the requested scopes may be granted")?,
        ));
    }
    Ok(Checked::Ask {
        client,
        redirect_uri: checked.redirect_uri,
        scopes,
        code_challenge: checked.code_challenge,
        audience: checked.audience,
    })
}

/// `GET /api/v1/oauth/authorization`.
#[utoipa::path(
    get,
    path = "/oauth/authorization",
    tag = TAG,
    security(("session" = [])),
    operation_id = "getOAuthAuthorization",
    summary = "Check an authorization request and describe what it asks",
    description = "For the consent page. The application, the tenant and the scopes it would get, \
                   or `redirectTo` when the request cannot be granted (the error goes back to the \
                   application).",
    params(RequestParams),
    responses(
        (status = 200, description = "What is asked, or where to go back", body = AuthorizationView),
        (status = 400, description = "`oauth.invalid_client`: unknown client; \
                                      `oauth.invalid_redirect_uri`: a redirect URI it did not register", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: an external account; `session_required`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn describe(
    axum::extract::State(state): axum::extract::State<AppState>,
    mut tx: TenantTx,
    ApiQuery(params): ApiQuery<RequestParams>,
) -> Result<ApiJson<AuthorizationView>, Problem> {
    let view = match check(&mut tx, &state, &params).await? {
        Checked::Refused { client, redirect_to } => AuthorizationView {
            client: Some(ClientSummary::of(client, &redirect_to)),
            redirect_to: Some(redirect_to),
            tenant: None,
            scopes: Vec::new(),
        },
        Checked::Ask {
            client,
            scopes,
            redirect_uri,
            ..
        } => AuthorizationView {
            redirect_to: None,
            client: Some(ClientSummary::of(client, &redirect_uri)),
            tenant: Some(TenantSummary {
                name: infra::oauth::tenant_name(&mut tx).await?,
                url: crate::oauth::issuer(&state, tx.slug()),
            }),
            scopes: scopes.into_iter().map(ScopeView::from).collect(),
        },
    };
    tx.commit().await?;
    Ok(ApiJson(view))
}

/// `POST /api/v1/oauth/authorization`.
#[utoipa::path(
    post,
    path = "/oauth/authorization",
    tag = TAG,
    security(("session" = [])),
    operation_id = "decideOAuthAuthorization",
    summary = "Authorize an application, or refuse",
    description = "Authorized: the application gets a code, single-use and valid 5 minutes, for \
                   the scopes shown, in this tenant only; it replaces the member's earlier \
                   authorization of the same application. Refused: `access_denied`. Either way, the \
                   browser goes to `redirectTo`.",
    request_body = DecisionBody,
    responses(
        (status = 200, description = "Where the browser goes", body = RedirectView),
        (status = 400, description = "`oauth.invalid_client`, `oauth.invalid_redirect_uri`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: an external account; `csrf.invalid`; `session_required`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn decide(
    axum::extract::State(state): axum::extract::State<AppState>,
    mut tx: TenantTx,
    ApiJson(body): ApiJson<DecisionBody>,
) -> Result<Response, Problem> {
    let params = &body.request;
    let issuer = crate::oauth::issuer(&state, tx.slug());
    let redirect_to = match check(&mut tx, &state, params).await? {
        Checked::Refused { redirect_to, .. } => redirect_to,
        Checked::Ask { redirect_uri, .. } if !body.approve => answer(
            &redirect_uri,
            &[
                ("error", "access_denied"),
                ("error_description", "the member refused"),
            ],
            params.state.as_deref(),
            &issuer,
        )?,
        Checked::Ask {
            client,
            redirect_uri,
            scopes,
            code_challenge,
            audience,
        } => {
            let code = infra::oauth::authorize(
                &mut tx,
                client.id,
                &scopes,
                &redirect_uri,
                &code_challenge,
                audience,
            )
            .await?;
            tracing::info!(oauth_client = %client.client_id, "OAuth application authorized");
            answer(
                &redirect_uri,
                &[("code", &code)],
                params.state.as_deref(),
                &issuer,
            )?
        }
    };
    tx.commit().await?;
    let mut response = ApiJson(RedirectView { redirect_to }).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    Ok(response)
}

// --- The member's authorized applications ---------------------------------------------------

/// An application the signed-in account authorized.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = OAuthGrant)]
pub struct GrantView {
    id: Uuid,
    /// The tenant the access is for, only.
    tenant_id: Uuid,
    #[schema(example = "acme")]
    tenant_slug: String,
    #[schema(example = "Acme Industrie")]
    tenant_name: String,
    #[schema(example = "Claude")]
    client_name: String,
    /// Registered by itself: its name is its own claim.
    client_dynamic: bool,
    scopes: Vec<ScopeView>,
    #[serde(with = "time::serde::rfc3339")]
    granted_at: OffsetDateTime,
    /// Last token issued or call made, to the minute; `null`: never.
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    last_used_at: Option<OffsetDateTime>,
}

impl From<MyGrant> for GrantView {
    fn from(grant: MyGrant) -> Self {
        Self {
            id: grant.id,
            tenant_id: grant.tenant_id,
            tenant_slug: grant.tenant_slug,
            tenant_name: grant.tenant_name,
            client_name: grant.client_name,
            client_dynamic: grant.client_dynamic,
            scopes: grant.scopes.into_iter().map(ScopeView::from).collect(),
            granted_at: grant.granted_at,
            last_used_at: grant.last_used_at,
        }
    }
}

/// `GET /api/v1/me/oauth-grants`.
#[utoipa::path(
    get,
    path = "/me/oauth-grants",
    tag = TAG,
    security(("session" = [])),
    operation_id = "listMyOAuthGrants",
    summary = "The applications the signed-in account authorized",
    description = "In every tenant of the account (of this tenant only when signed in through its \
                   identity provider), newest first; revoked ones are left out.",
    responses(
        (status = 200, description = "The applications", body = Vec<GrantView>),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: an external account; `session_required`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list_grants(mut tx: TenantTx) -> Result<ApiJson<Vec<GrantView>>, Problem> {
    let mut grants = infra::oauth::list_my_grants(&mut tx).await?;
    if let Some(tenant) = tx.confined_to() {
        grants.retain(|g| g.tenant_id == tenant);
    }
    tx.commit().await?;
    Ok(ApiJson(grants.into_iter().map(GrantView::from).collect()))
}

/// `DELETE /api/v1/me/oauth-grants/{id}`.
#[utoipa::path(
    delete,
    path = "/me/oauth-grants/{id}",
    tag = TAG,
    security(("session" = [])),
    operation_id = "revokeMyOAuthGrant",
    summary = "Revoke an application the signed-in account authorized",
    description = "In any tenant of the account. Its access and refresh tokens are refused from \
                   their next use on.",
    params(("id" = Uuid, Path, description = "The authorization")),
    responses(
        (status = 204, description = "Revoked"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: an external account; `csrf.invalid`; `session_required`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such authorization of this account, or already revoked", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn revoke_grant(mut tx: TenantTx, ApiPath(id): ApiPath<Uuid>) -> Result<StatusCode, Problem> {
    if let Some(tenant) = tx.confined_to() {
        let grants = infra::oauth::list_my_grants(&mut tx).await?;
        if !grants.iter().any(|g| g.id == id && g.tenant_id == tenant) {
            return Err(Problem::new(ErrorCode::NotFound));
        }
    }
    if !infra::oauth::revoke_my_grant(&mut tx, id).await? {
        return Err(Problem::new(ErrorCode::NotFound));
    }
    tx.commit().await?;
    tracing::info!(oauth_grant = %id, "OAuth application revoked by its member");
    Ok(StatusCode::NO_CONTENT)
}

// --- Clients, for the tenant admin -------------------------------------------------------

/// How a client authenticates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = OAuthClientKind)]
pub enum KindView {
    /// No secret: native, browser or MCP applications; PKCE protects them.
    Public,
    /// A server application holding a secret.
    Confidential,
}

impl From<ClientKind> for KindView {
    fn from(kind: ClientKind) -> Self {
        match kind {
            ClientKind::Public => Self::Public,
            ClientKind::Confidential => Self::Confidential,
        }
    }
}

impl From<KindView> for ClientKind {
    fn from(kind: KindView) -> Self {
        match kind {
            KindView::Public => Self::Public,
            KindView::Confidential => Self::Confidential,
        }
    }
}

/// A client of the tenant.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = OAuthClient)]
pub struct ClientView {
    id: Uuid,
    /// What the application sends as `client_id`.
    #[schema(example = "mlbpp_client_3q2-7wAbZx9yLkLmNoPqRs")]
    client_id: String,
    #[schema(example = "ERP connector")]
    name: String,
    redirect_uris: Vec<String>,
    kind: KindView,
    /// Registered by itself (RFC 7591) rather than by an admin.
    dynamic: bool,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
}

impl From<Client> for ClientView {
    fn from(client: Client) -> Self {
        Self {
            id: client.id,
            client_id: client.client_id,
            name: client.name,
            redirect_uris: client.redirect_uris,
            kind: client.kind.into(),
            dynamic: client.dynamic,
            created_at: client.created_at,
        }
    }
}

/// `POST /tenant/oauth-clients` body.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = OAuthClientInput, example = json!({
    "name": "ERP connector",
    "redirectUris": ["https://erp.example.org/oauth/callback"],
    "kind": "confidential"
}))]
pub struct ClientBody {
    /// 1 to 100 characters, shown on the consent page.
    name: String,
    /// 1 to 10: `https`, `http` to the machine itself (any port), or an
    /// application's own scheme; no fragment.
    redirect_uris: Vec<String>,
    kind: KindView,
}

/// A client just registered, with its secret for a confidential one:
/// shown this once.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = CreatedOAuthClient)]
pub struct CreatedClientView {
    client: ClientView,
    /// Only a hash of it is kept. `null` for a public client.
    #[schema(example = "mlbpp_ocs_c2VjcmV0LW9mLWEtY29uZmlkZW50aWFsLWNsaWVudC1vbmx5")]
    client_secret: Option<String>,
}

/// `GET /api/v1/tenant/oauth-clients`.
#[utoipa::path(
    get,
    path = "/tenant/oauth-clients",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "listOAuthClients",
    summary = "The applications registered in the tenant",
    description = "Tenant admins only. Newest first, those registered by themselves included.",
    responses(
        (status = 200, description = "The clients", body = Vec<ClientView>),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list_clients(mut tx: TenantTx) -> Result<ApiJson<Vec<ClientView>>, Problem> {
    require_tenant_admin(&tx)?;
    let clients = infra::oauth::list_clients(&mut tx).await?;
    tx.commit().await?;
    Ok(ApiJson(clients.into_iter().map(ClientView::from).collect()))
}

/// `POST /api/v1/tenant/oauth-clients`.
#[utoipa::path(
    post,
    path = "/tenant/oauth-clients",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "createOAuthClient",
    summary = "Register an application",
    description = "Tenant admins only. A confidential client's secret is returned this once. Not \
                   idempotent: replaying registers another client.",
    request_body = ClientBody,
    responses(
        (status = 201, description = "Registered", body = CreatedClientView),
        (status = 400, description = "`validation_failed`: `name` required or `too_long`; \
                                      `redirectUris` `required` or `too_many`; `redirectUris[i]` \
                                      `invalid`, `fragment` or `insecure`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin; `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create_client(
    mut tx: TenantTx,
    ApiJson(body): ApiJson<ClientBody>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let client = validate_new_client(NewClient {
        name: body.name,
        redirect_uris: body.redirect_uris,
        kind: body.kind.into(),
    })
    .map_err(Problem::validation)?;
    let admin = tx.account_id();
    let (client, secret) = infra::oauth::create_client(&mut tx, &client, false, Some(admin)).await?;
    tx.commit().await?;
    tracing::info!(oauth_client = %client.client_id, "OAuth client registered by an admin");
    let mut response = (
        StatusCode::CREATED,
        ApiJson(CreatedClientView {
            client: client.into(),
            client_secret: secret,
        }),
    )
        .into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    Ok(response)
}

/// `DELETE /api/v1/tenant/oauth-clients/{id}`.
#[utoipa::path(
    delete,
    path = "/tenant/oauth-clients/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "deleteOAuthClient",
    summary = "Delete an application",
    description = "Tenant admins only. Every member's authorization of it and every token it \
                   holds stop at once.",
    params(("id" = Uuid, Path, description = "The client")),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin; `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such client", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn delete_client(mut tx: TenantTx, ApiPath(id): ApiPath<Uuid>) -> Result<StatusCode, Problem> {
    require_tenant_admin(&tx)?;
    if !infra::oauth::delete_client(&mut tx, id).await? {
        return Err(Problem::new(ErrorCode::NotFound));
    }
    tx.commit().await?;
    tracing::info!(oauth_client = %id, "OAuth client deleted");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_return_address_is_named_by_its_host() {
        assert_eq!(returns_to("https://claude.ai/api/mcp/auth_callback"), "claude.ai");
        assert_eq!(returns_to("http://127.0.0.1:5000/cb"), "127.0.0.1");
        assert_eq!(returns_to("com.example.app:/cb"), "com.example.app:");
        assert_eq!(returns_to("cursor://claude.ai/cb"), "cursor:");
        assert_eq!(returns_to("claude.ai://claude.ai/cb"), "claude.ai:");
    }

    #[test]
    fn the_answer_keeps_the_query_and_adds_state_and_issuer() {
        let to = answer(
            "https://app.example/cb?tenant=x",
            &[("code", "mlbpp_oac_abc")],
            Some("s t"),
            "https://acme.example.org",
        )
        .unwrap();
        assert_eq!(
            to,
            "https://app.example/cb?tenant=x&code=mlbpp_oac_abc&state=s+t&iss=https%3A%2F%2Facme.example.org"
        );
        let native = answer(
            "com.example.app:/cb",
            &[("error", "access_denied")],
            None,
            "https://a.example",
        )
        .unwrap();
        assert_eq!(
            native,
            "com.example.app:/cb?error=access_denied&iss=https%3A%2F%2Fa.example"
        );
    }
}
