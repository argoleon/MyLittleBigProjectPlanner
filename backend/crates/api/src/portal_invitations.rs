//! Invitations to a request portal (specification §11, L13-US04).
//!
//! A tenant admin invites an email to a portal (`/portals/{id}/invitations`)
//! that is not internal; the worker emails a link valid for 7 days. Its
//! owner opens it on the portal (`POST /portal/{slug}/invitation`) and
//! accepts it (`/accept`): an external account is created with the name and
//! password chosen then, or the account the email has joins, and the
//! invitation lets it into the portal, an invitation-only one included, until
//! revoked. An external account is signed in at once; an internal member
//! signs in through the organization.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::account::normalize_email;
use domain::members::InvitationStatus;
use domain::portal_accounts::{PORTAL_INVITATION_LIFETIME, joining, takes_invitations};
use domain::validation::FieldError;
use infra::email::EmailMessage;
use infra::portal_accounts::{self as repo, InvitationConflict, NewPortalInvitation, PortalInvitation};
use infra::portals::Portal;
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};

use crate::auth::ClientIp;
use crate::etag::{etag, require_if_match};
use crate::extract::{ApiJson, ApiPath, ApiQuery};
use crate::pagination::{PageParams, encode_cursor};
use crate::portal_auth::{
    PortalEntry, PortalJoinBody, PortalLinkPreview, PortalTokenBody, entry_response, holder_of, join,
    limit_ip, open_session, portal_at, portal_page, send_email,
};
use crate::portals::{FORBIDDEN, TAG, require_tenant_admin};
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::tenant::{AppState, PublicTenantTx, TenantTx};

/// Where an invitation to a portal stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PortalInvitationStatus)]
pub enum StatusView {
    /// Sent, waiting for the invitee.
    Pending,
    /// Not accepted in time: send it again.
    Expired,
    /// The invitee has access.
    Accepted,
    Revoked,
}

impl From<InvitationStatus> for StatusView {
    fn from(status: InvitationStatus) -> Self {
        match status {
            InvitationStatus::Pending => Self::Pending,
            InvitationStatus::Expired => Self::Expired,
            InvitationStatus::Accepted => Self::Accepted,
            InvitationStatus::Revoked => Self::Revoked,
        }
    }
}

/// An invitation to a portal.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalInvitation)]
pub struct InvitationView {
    id: Uuid,
    #[schema(example = "p.durand@client.example")]
    email: String,
    status: StatusView,
    /// The link works until then (pending invitations).
    #[serde(with = "time::serde::rfc3339")]
    expires_at: OffsetDateTime,
    /// Name of the admin who sent it, if their account still exists.
    #[schema(required = true, example = "Lucas Bernard")]
    invited_by: Option<String>,
    /// Name of the account that accepted it.
    #[schema(required = true, example = "Paul Durand")]
    accepted_by: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(required = true)]
    accepted_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    #[schema(example = 1)]
    version: i64,
}

impl InvitationView {
    fn new(invitation: PortalInvitation) -> Self {
        Self {
            status: invitation.status(OffsetDateTime::now_utc()).into(),
            id: invitation.id,
            email: invitation.email,
            expires_at: invitation.expires_at,
            invited_by: invitation.invited_by_name,
            accepted_by: invitation.account_name,
            accepted_at: invitation.accepted_at,
            created_at: invitation.created_at,
            version: invitation.version,
        }
    }

    fn response(self, status: StatusCode) -> Response {
        let version = self.version;
        let mut response = (status, ApiJson(self)).into_response();
        response
            .headers_mut()
            .insert(axum::http::header::ETAG, etag(version));
        response
    }
}

/// A page of a portal's invitations.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PortalInvitationPage {
    items: Vec<InvitationView>,
    /// Cursor of the next page, `null` on the last page.
    #[schema(required = true)]
    next_cursor: Option<String>,
}

/// `?search=&limit=&cursor=` of a portal's invitations.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(rename_all = "camelCase")]
pub struct PortalInvitationParams {
    /// Part of the email, any case.
    pub search: Option<String>,
    /// Page size, from 1 to 200 (default 50).
    #[param(minimum = 1, maximum = 200)]
    pub limit: Option<usize>,
    /// `nextCursor` of the previous page.
    pub cursor: Option<String>,
}

/// An email to invite.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = NewPortalInvitation, example = json!({"email": "p.durand@client.example"}))]
pub struct NewInvitationBody {
    email: String,
}

fn conflict_problem(conflict: InvitationConflict) -> Problem {
    match conflict {
        InvitationConflict::NotFound => Problem::new(ErrorCode::NotFound),
        InvitationConflict::VersionMismatch => Problem::new(ErrorCode::PreconditionFailed),
        InvitationConflict::Pending => Problem::new(ErrorCode::PortalInvitationPending),
        InvitationConflict::Accepted => Problem::new(ErrorCode::PortalInvitationAccepted),
        InvitationConflict::Revoked => Problem::new(ErrorCode::PortalInvitationClosed),
    }
}

/// The portal `id`, for a tenant admin.
async fn managed_portal(tx: &mut TenantTx, id: Uuid) -> Result<Portal, Problem> {
    require_tenant_admin(tx)?;
    infra::portals::find(tx, id)
        .await?
        .ok_or_else(|| Problem::new(ErrorCode::NotFound))
}

fn expiry() -> OffsetDateTime {
    OffsetDateTime::now_utc() + PORTAL_INVITATION_LIFETIME
}

/// Queues the email of `invitation` to `portal`, with its new `token`.
async fn send(
    state: &AppState,
    tx: &mut TenantTx,
    portal: &Portal,
    invitation: &PortalInvitation,
    token: &str,
) -> Result<(), Problem> {
    let tenant_name = sqlx::query_scalar!("SELECT name FROM tenant")
        .fetch_one(&mut **tx)
        .await?;
    let link = portal_page(
        state,
        tx.slug(),
        &portal.slug,
        &format!("accept-invitation?token={token}"),
    );
    let message = EmailMessage::PortalInvitation {
        inviter_name: tx.member().display_name.clone(),
        portal_name: portal.name.clone(),
        tenant_name,
        link,
        valid_days: PORTAL_INVITATION_LIFETIME.as_secs() / 86_400,
    };
    // Nobody knows the invitee's language yet.
    let locale = tx.default_locale().to_owned();
    send_email(tx, &invitation.email, &locale, message).await
}

/// `GET /api/v1/portals/{id}/invitations`.
#[utoipa::path(
    get,
    path = "/portals/{id}/invitations",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "listPortalInvitations",
    summary = "List the invitations of a portal",
    description = "Tenant admins only. Every invitation, whatever its status, in creation order.",
    params(("id" = Uuid, Path, description = "Id of the portal"), PortalInvitationParams),
    responses(
        (status = 200, description = "A page of invitations", body = PortalInvitationPage),
        (status = 400, description = "Invalid `limit` or `cursor`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list(
    mut tx: TenantTx,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(params): ApiQuery<PortalInvitationParams>,
) -> Result<ApiJson<PortalInvitationPage>, Problem> {
    let portal = managed_portal(&mut tx, id).await?;
    let (limit, after) = PageParams {
        limit: params.limit,
        cursor: params.cursor,
    }
    .resolve()?;
    let search = params.search.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let page = repo::list(&mut tx, portal.id, search, after, limit).await?;
    tx.commit().await?;
    Ok(ApiJson(PortalInvitationPage {
        items: page.items.into_iter().map(InvitationView::new).collect(),
        next_cursor: page.next.map(encode_cursor),
    }))
}

/// `POST /api/v1/portals/{id}/invitations`.
#[utoipa::path(
    post,
    path = "/portals/{id}/invitations",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "invitePortal",
    summary = "Invite an email to a portal",
    description = "Tenant admins only, on a portal that is not internal. Emails a link valid for 7 days, \
                   which lets its owner into the portal (an invitation-only one included) once accepted, \
                   with a new external account or the account the email has. Inviting again an email \
                   whose invitation was revoked or expired sends a new link.",
    params(("id" = Uuid, Path, description = "Id of the portal")),
    request_body = NewInvitationBody,
    responses(
        (status = 201, description = "Sent", body = InvitationView, headers(
            ("ETag" = String, description = "Version of the invitation"),
        )),
        (status = 400, description = "`validation_failed`: missing or invalid email", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`portal.invitations_not_allowed` (internal portal), \
                                      `portal_invitation.pending` (send it again instead) or \
                                      `portal_invitation.accepted`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<NewInvitationBody>,
) -> Result<Response, Problem> {
    let portal = managed_portal(&mut tx, id).await?;
    let email = if body.email.trim().is_empty() {
        Err(FieldError::new("email", "required"))
    } else {
        normalize_email(&body.email).ok_or_else(|| FieldError::new("email", "email"))
    }
    .map_err(|e| Problem::validation(vec![e]))?;
    if !takes_invitations(portal.visibility) {
        return Err(Problem::new(ErrorCode::PortalInvitationsNotAllowed));
    }
    let token = infra::credentials::random_token();
    let invited_by = tx.account_id();
    let invitation = repo::invite(
        &mut tx,
        &NewPortalInvitation {
            portal_id: portal.id,
            email: &email,
            token_hash: &infra::credentials::token_hash(&token),
            expires_at: expiry(),
            invited_by,
        },
    )
    .await?
    .map_err(conflict_problem)?;
    send(&state, &mut tx, &portal, &invitation, &token).await?;
    tracing::info!(
        target: "audit",
        actor = %tx.account_id(),
        portal = %portal.id,
        invitation = %invitation.id,
        "invited to a portal"
    );
    tx.commit().await?;
    Ok(InvitationView::new(invitation).response(StatusCode::CREATED))
}

/// `POST /api/v1/portals/{id}/invitations/{invitationId}/resend`.
#[utoipa::path(
    post,
    path = "/portals/{id}/invitations/{invitationId}/resend",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "resendPortalInvitation",
    summary = "Send an invitation to a portal again",
    description = "Tenant admins only. Emails a new link, valid for 7 days from now; the previous link \
                   stops working. For pending and expired invitations.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("invitationId" = Uuid, Path, description = "Id of the invitation"),
    ),
    responses(
        (status = 200, description = "Sent again", body = InvitationView, headers(
            ("ETag" = String, description = "New version of the invitation"),
        )),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal or invitation", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`portal_invitation.accepted`, `portal_invitation.closed` (revoked: invite \
                                      the email again) or `portal.invitations_not_allowed`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn resend(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiPath((id, invitation_id)): ApiPath<(Uuid, Uuid)>,
) -> Result<Response, Problem> {
    let portal = managed_portal(&mut tx, id).await?;
    if !takes_invitations(portal.visibility) {
        return Err(Problem::new(ErrorCode::PortalInvitationsNotAllowed));
    }
    let token = infra::credentials::random_token();
    let invitation = repo::renew(
        &mut tx,
        portal.id,
        invitation_id,
        None,
        &infra::credentials::token_hash(&token),
        expiry(),
    )
    .await?
    .map_err(conflict_problem)?;
    send(&state, &mut tx, &portal, &invitation, &token).await?;
    tracing::info!(target: "audit", actor = %tx.account_id(), invitation = %invitation_id, "portal invitation sent again");
    tx.commit().await?;
    Ok(InvitationView::new(invitation).response(StatusCode::OK))
}

/// `DELETE /api/v1/portals/{id}/invitations/{invitationId}`: requires `If-Match`.
#[utoipa::path(
    delete,
    path = "/portals/{id}/invitations/{invitationId}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "revokePortalInvitation",
    summary = "Revoke an invitation to a portal",
    description = "Tenant admins only. A pending invitation's link stops working; an accepted one no \
                   longer lets its account into an invitation-only portal. The account itself stays.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("invitationId" = Uuid, Path, description = "Id of the invitation"),
        ("If-Match" = String, Header, description = "ETag of the invitation, or `*`"),
    ),
    responses(
        (status = 204, description = "Revoked"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal or invitation", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`portal_invitation.closed`: revoked already", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The invitation changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn revoke(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath((id, invitation_id)): ApiPath<(Uuid, Uuid)>,
) -> Result<StatusCode, Problem> {
    let portal = managed_portal(&mut tx, id).await?;
    let if_match = require_if_match(&headers)?;
    repo::revoke(&mut tx, portal.id, invitation_id, if_match.versions())
        .await?
        .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %tx.account_id(), invitation = %invitation_id, "portal invitation revoked");
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// --- Invitee ----------------------------------------------------------------------

/// The open invitation of `token` to the portal at `slug`, draft included
/// (an admin may invite before publishing).
async fn open_invitation(
    tx: &mut PublicTenantTx,
    slug: &str,
    token: &str,
) -> Result<(Portal, PortalInvitation), Problem> {
    let portal = portal_at(tx, slug, true).await?;
    let invitation = repo::find_by_token(tx, &infra::credentials::token_hash(token))
        .await?
        .filter(|i| i.portal_id == portal.id)
        .ok_or(Problem::new(ErrorCode::PortalLinkInvalid))?;
    Ok((portal, invitation))
}

/// `POST /api/v1/portal/{slug}/invitation`.
#[utoipa::path(
    post,
    path = "/portal/{slug}/invitation",
    tag = TAG,
    operation_id = "getPortalInvitation",
    summary = "Show an invitation to a portal to its invitee",
    description = "With the token of the invitation link (in the body, so that it is never logged): \
                   the email invited, who sent it, and whether accepting asks for a name and a password.",
    security(()),
    params(("slug" = String, Path, description = "Slug of the portal")),
    request_body = PortalTokenBody,
    responses(
        (status = 200, description = "The invitation", body = PortalLinkPreview),
        (status = 400, description = "`portal.link_invalid`: unknown, expired, accepted or revoked", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`, with `Retry-After`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn preview(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    mut tx: PublicTenantTx,
    ApiPath(slug): ApiPath<String>,
    ApiJson(body): ApiJson<PortalTokenBody>,
) -> Result<ApiJson<PortalLinkPreview>, Problem> {
    limit_ip(&state, "portal-link", &ip).await?;
    let (portal, invitation) = open_invitation(&mut tx, &slug, &body.token).await?;
    let (holder, _) = holder_of(&mut tx, &invitation.email).await?;
    tx.commit().await?;
    Ok(ApiJson(PortalLinkPreview::new(
        invitation.email,
        &portal,
        invitation.invited_by_name,
        joining(holder),
        invitation.expires_at,
    )))
}

/// `POST /api/v1/portal/{slug}/invitation/accept`.
#[utoipa::path(
    post,
    path = "/portal/{slug}/invitation/accept",
    tag = TAG,
    operation_id = "acceptPortalInvitation",
    summary = "Accept an invitation to a portal",
    description = "Creates the external account of the invited email with `displayName` and `password`, \
                   or brings the account it has (its password unchanged), and lets it into the portal. \
                   An external account is signed in at once; an internal member signs in through the \
                   organization (`organizationSignIn`). The link works once.",
    security(()),
    params(("slug" = String, Path, description = "Slug of the portal")),
    request_body = PortalJoinBody,
    responses(
        (status = 200, description = "Accepted", body = PortalEntry, headers(
            ("Set-Cookie" = String, description = "`mlbpp_session` and `mlbpp_csrf`, when a session opens"),
        )),
        (status = 400, description = "`portal.link_invalid`, or `validation_failed` (name, password)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`portal.access_denied`: a suspended member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`, with `Retry-After`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn accept(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    mut tx: PublicTenantTx,
    ApiPath(slug): ApiPath<String>,
    ApiJson(body): ApiJson<PortalJoinBody>,
) -> Result<Response, Problem> {
    limit_ip(&state, "portal-link", &ip).await?;
    let (portal, invitation) = open_invitation(&mut tx, &slug, &body.token).await?;
    let (joining, account_id) = join(&mut tx, &invitation.email, body).await?;
    let Some(account_id) = account_id else {
        return Err(Problem::new(ErrorCode::PortalAccessDenied));
    };
    if !repo::accept(&mut tx, invitation.id, account_id).await? {
        return Err(Problem::new(ErrorCode::PortalLinkInvalid));
    }
    tracing::info!(
        target: "audit",
        account = %account_id,
        portal = %portal.id,
        invitation = %invitation.id,
        joining = ?joining,
        "portal invitation accepted"
    );
    let cookies = if joining.signs_in() {
        Some(open_session(&state, &headers, tx.tenant_id(), account_id).await?)
    } else {
        None
    };
    tx.commit().await?;
    Ok(entry_response(joining, cookies))
}
