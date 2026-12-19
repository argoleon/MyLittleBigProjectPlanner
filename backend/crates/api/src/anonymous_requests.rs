//! Requests without an account on a portal (specification §11, §14,
//! L13-US05).
//!
//! A published public portal with anonymous access takes requests from an
//! email alone, behind a proof-of-work captcha ([`domain::captcha`]), an
//! invisible honeypot field and limits per address and per email
//! (`PORTAL_ANONYMOUS_HOURLY_LIMIT`, 5 an hour by default). The ticket has no
//! reporter but the anonymous requester of the email; the requester gets an
//! emailed tracking link (each email of the worker carries a new one,
//! `infra::portal_emails`), whose token opens this one ticket only: its
//! public status, public comments and clean files, and takes their comments.
//!
//! The emailed link proves the email: opening it attaches the requester's
//! tickets to the member of the same email, if there is one; proving the
//! email by signing up or accepting an invitation does too
//! ([`crate::portal_auth::join`]).
//!
//! Tokens travel in request bodies, never in URLs the API logs. Tenant
//! admins erase an anonymous requester by its email.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::account::normalize_email;
use domain::anonymous_requests::{
    ANONYMOUS_WINDOW, MAX_CHALLENGES_PER_IP, OnOpen, Screening, on_open, screen,
};
use domain::portals::{Access, Visitor, access};
use domain::validation::FieldError;
use infra::anonymous_requests::{self as repo, Link};
use infra::captcha::CaptchaStore;
use infra::credentials;
use infra::issues::{self as issues_repo, Issue};
use infra::portals::Portal;
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;

use crate::auth::ClientIp;
use crate::extract::{AcceptLanguage, ApiJson, ApiPath};
use crate::issue_attachments::{browser_host, download_url, storage_of};
use crate::members::require_member_admin;
use crate::portal_auth::{email_locale, limit_ip, portal_at};
use crate::portal_requests::{
    CommentView, NewRequestBody, RequestView, Statuses, Viewer, comment_view, create, ensure_open,
    request_view, requester_doc,
};
use crate::portals::{TAG, gate};
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::request_types::localized;
use crate::roles::Language;
use crate::tenant::{AppState, PublicTenantTx, TenantTx};

// --- Bodies and views -----------------------------------------------------------

/// A captcha challenge: find a nonce whose hash starts with `difficulty`
/// zero bits.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CaptchaChallenge {
    /// Sent back with the solution.
    id: String,
    salt: String,
    /// Zero bits SHA-256 of `"{salt}:{nonce}"` starts with, `nonce` being a
    /// decimal number of 1 to 20 digits.
    #[schema(example = 18)]
    difficulty: u8,
    #[schema(example = "SHA-256")]
    algorithm: String,
    #[serde(with = "time::serde::rfc3339")]
    expires_at: OffsetDateTime,
}

/// The solution of a captcha challenge.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaptchaSolution {
    /// The `id` of the challenge.
    id: String,
    /// A decimal number.
    #[schema(example = "104729")]
    nonce: String,
}

/// A request without an account.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnonymousRequestBody {
    /// Where the tracking link goes.
    #[schema(example = "m.roche@example.org")]
    email: String,
    /// The invisible field of the form: a person leaves it empty.
    #[serde(default)]
    website: Option<String>,
    captcha: CaptchaSolution,
    request: NewRequestBody,
}

/// A request without an account received: its tracking link is emailed.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AnonymousRequestReceipt {
    #[schema(example = "SUP-42")]
    key: String,
    /// Where the tracking link went.
    email: String,
}

/// The token of a tracking link.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrackingTokenBody {
    /// The `token` parameter of the link.
    token: String,
}

/// A comment through a tracking link.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrackingCommentBody {
    token: String,
    /// A rich text document (Tiptap JSON), without mentions.
    content: serde_json::Value,
}

/// The request a tracking link opens.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrackedRequest {
    /// The email of its requester.
    email: String,
    request: RequestView,
}

/// Where to download a file.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DownloadLink {
    /// A presigned URL of the file, served as a download, for 15 minutes.
    url: String,
}

/// An anonymous requester to erase.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RequesterErasureBody {
    #[schema(example = "m.roche@example.org")]
    email: String,
}

// --- Helpers --------------------------------------------------------------------

/// The published portal at `slug` if it takes requests without an account:
/// 404 or 403 `portal.anonymous_disabled` otherwise.
async fn anonymous_portal(tx: &mut PublicTenantTx, slug: &str) -> Result<Portal, Problem> {
    let portal = portal_at(tx, slug, false).await?;
    if access(gate(&portal), Visitor::Anonymous) == Access::Granted {
        Ok(portal)
    } else {
        Err(Problem::new(ErrorCode::PortalAnonymousDisabled))
    }
}

fn captchas(state: &AppState) -> CaptchaStore {
    CaptchaStore::new(state.auth.valkey.clone(), state.auth.key_prefix.clone())
}

fn ip_key(tenant: Uuid, ip: &str) -> String {
    format!("portal-anonymous:ip:{tenant}:{ip}")
}

fn email_key(tenant: Uuid, email: &str) -> String {
    format!("portal-anonymous:email:{tenant}:{email}")
}

fn link_invalid() -> Problem {
    Problem::new(ErrorCode::PortalTrackingLinkInvalid)
}

/// The tracking link of `token` on the published portal at `slug`, and its
/// ticket, still in the portal's project: 403 `portal.tracking_link_invalid`
/// for an unknown, tampered or revoked token.
async fn tracked(tx: &mut PublicTenantTx, slug: &str, token: &str) -> Result<(Portal, Link, Issue), Problem> {
    let portal = portal_at(tx, slug, false).await?;
    let link = repo::find_link(tx, portal.id, &credentials::token_hash(token))
        .await?
        .ok_or_else(link_invalid)?;
    let issue = issues_repo::find(tx, link.issue_id)
        .await?
        .filter(|issue| issue.project_id == portal.project.id)
        .ok_or_else(link_invalid)?;
    Ok((portal, link, issue))
}

/// The link was used: its requester's email is proven, so the requester's
/// tickets without a reporter go to the active member of that email, if any.
async fn proven(tx: &mut PublicTenantTx, link: &Link) -> Result<(), Problem> {
    repo::opened(tx, link).await?;
    let member = infra::accounts::find_by_email(tx, &link.email)
        .await?
        .map(|found| found.member);
    if let (OnOpen::Attach, Some(member)) = (on_open(member.as_ref().map(|m| m.active)), member) {
        let attached = repo::attach(tx, &link.email, member.account_id).await?;
        if !attached.is_empty() {
            tracing::info!(
                target: "audit",
                account = %member.account_id,
                requester = %link.requester_id,
                tickets = attached.len(),
                "anonymous requests attached through a tracking link"
            );
        }
    }
    Ok(())
}

// --- Captcha --------------------------------------------------------------------

/// `GET /api/v1/portal/{slug}/captcha`.
#[utoipa::path(
    get,
    path = "/portal/{slug}/captcha",
    tag = TAG,
    operation_id = "getPortalCaptcha",
    summary = "A captcha challenge for a request without an account",
    description = "On a published public portal with anonymous access: a proof-of-work challenge, valid \
                   10 minutes and once, to solve before `submitAnonymousPortalRequest`. Limited per address.",
    security(()),
    params(("slug" = String, Path, description = "Slug of the portal")),
    responses(
        (status = 200, description = "The challenge", body = CaptchaChallenge),
        (status = 403, description = "`portal.anonymous_disabled`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such published portal", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`, with `Retry-After`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn captcha(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    mut tx: PublicTenantTx,
    ApiPath(slug): ApiPath<String>,
) -> Result<ApiJson<CaptchaChallenge>, Problem> {
    anonymous_portal(&mut tx, &slug).await?;
    let tenant = tx.tenant_id();
    tx.commit().await?;
    let key = format!("portal-captcha:ip:{ip}");
    if state.auth.limits.hit(&key, ANONYMOUS_WINDOW).await? > MAX_CHALLENGES_PER_IP {
        return Err(state.auth.too_many(&key).await);
    }
    let challenge = captchas(&state).issue(tenant, state.captcha_difficulty).await?;
    Ok(ApiJson(CaptchaChallenge {
        id: challenge.id,
        salt: challenge.salt,
        difficulty: challenge.difficulty,
        algorithm: "SHA-256".to_owned(),
        expires_at: challenge.expires_at,
    }))
}

// --- Submission -----------------------------------------------------------------

/// `POST /api/v1/portal/{slug}/anonymous-requests`.
#[utoipa::path(
    post,
    path = "/portal/{slug}/anonymous-requests",
    tag = TAG,
    operation_id = "submitAnonymousPortalRequest",
    summary = "Submit a request without an account",
    description = "On a published public portal with anonymous access. Checks, in this order, the honeypot \
                   (`website`, empty), the captcha (each challenge works once: ask for another after any \
                   error), the email, the limits per address and per email (`PORTAL_ANONYMOUS_HOURLY_LIMIT` \
                   requests received an hour, 5 by default), then the form as `submitPortalRequest` does. \
                   The ticket has no reporter but the requester of the email, and the origin `portal` in \
                   its history; the worker emails the acknowledgment, in the language of `Accept-Language`, \
                   with a tracking link to it, never answered.",
    security(()),
    params(
        ("slug" = String, Path, description = "Slug of the portal"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the email"),
    ),
    request_body = AnonymousRequestBody,
    responses(
        (status = 201, description = "Received: the tracking link is emailed", body = AnonymousRequestReceipt),
        (status = 400, description = "`portal.submission_rejected` (honeypot), `captcha.invalid`, or `validation_failed`: `email`, or a field of `request` as for `submitPortalRequest`, prefixed with `request.`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`portal.anonymous_disabled`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such published portal", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`node.archived`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`, with `Retry-After`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn submit(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    accept: AcceptLanguage,
    mut tx: PublicTenantTx,
    ApiPath(slug): ApiPath<String>,
    ApiJson(body): ApiJson<AnonymousRequestBody>,
) -> Result<Response, Problem> {
    let honeypot = body.website.as_deref();
    if screen(honeypot, true, 0, 0, 1) == Screening::Honeypot {
        tracing::info!(target: "audit", ip = %ip, "anonymous request rejected: honeypot");
        return Err(Problem::new(ErrorCode::PortalSubmissionRejected));
    }
    let portal = anonymous_portal(&mut tx, &slug).await?;
    let tenant = tx.tenant_id();
    let solved = captchas(&state)
        .redeem(tenant, &body.captcha.id, &body.captcha.nonce)
        .await?;
    if !solved {
        return Err(Problem::new(ErrorCode::CaptchaInvalid));
    }
    if body.email.trim().is_empty() {
        return Err(Problem::validation(vec![FieldError::new("email", "required")]));
    }
    let email = normalize_email(&body.email)
        .ok_or_else(|| Problem::validation(vec![FieldError::new("email", "email")]))?;
    let limits = &state.auth.limits;
    let (ip_key, email_key) = (ip_key(tenant, &ip), email_key(tenant, &email));
    // Counted before the request is made, given back if it is not:
    // requests sent at once get no more than the limit (L17-US03).
    let ip_count = limits.hit(&ip_key, ANONYMOUS_WINDOW).await?.saturating_sub(1);
    let email_count = limits.hit(&email_key, ANONYMOUS_WINDOW).await?.saturating_sub(1);
    if screen(honeypot, solved, ip_count, email_count, state.anonymous_limit) == Screening::TooMany {
        // A refused request does not count either.
        limits.release(&ip_key).await?;
        limits.release(&email_key).await?;
        let key = if ip_count >= state.anonymous_limit {
            &ip_key
        } else {
            &email_key
        };
        return Err(state.auth.too_many(key).await);
    }
    let made: Result<_, Problem> = async {
        ensure_open(&portal)?;
        let statuses = Statuses::of(&mut tx, &portal).await?;
        let issue = create(&mut tx, &portal, &statuses, &body.request, None)
            .await
            .map_err(|mut problem| {
                // The form's fields sit under `request` in this body.
                for error in &mut problem.errors {
                    error.field = format!("request.{}", error.field);
                }
                problem
            })?;
        let requester = repo::requester_of(&mut tx, &email).await?;
        repo::set_requester(&mut tx, issue.id, requester.id).await?;
        // The worker emails the acknowledgment with a tracking link, in
        // this language (L13-US06).
        let locale = email_locale(None, &accept, tx.default_locale());
        infra::portal_emails::set_requester_locale(&mut tx, requester.id, &locale).await?;
        tx.commit().await?;
        Ok((issue, requester))
    }
    .await;
    let (issue, requester) = match made {
        Ok(made) => made,
        Err(problem) => {
            limits.release(&ip_key).await?;
            limits.release(&email_key).await?;
            return Err(problem);
        }
    };
    tracing::info!(
        target: "audit",
        requester = %requester.id,
        issue = %issue.id,
        portal = %portal.id,
        "anonymous request submitted"
    );
    Ok((
        StatusCode::CREATED,
        ApiJson(AnonymousRequestReceipt {
            key: issue.key,
            email,
        }),
    )
        .into_response())
}

// --- Tracking -------------------------------------------------------------------

const LINK_INVALID: &str = "`portal.tracking_link_invalid`: unknown, tampered or revoked";

/// `POST /api/v1/portal/{slug}/tracking`.
#[utoipa::path(
    post,
    path = "/portal/{slug}/tracking",
    tag = TAG,
    operation_id = "getTrackedRequest",
    summary = "The request a tracking link opens",
    description = "With the token of the emailed link (in the body, so that it is never logged), on the \
                   published portal it was sent from: the one ticket of the link, with the public label \
                   of its status, its public comments and its files. The link proves the email: the \
                   requester's tickets without a reporter go to the active member of that email, if any.",
    security(()),
    params(
        ("slug" = String, Path, description = "Slug of the portal"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    request_body = TrackingTokenBody,
    responses(
        (status = 200, description = "The request", body = TrackedRequest),
        (status = 403, description = LINK_INVALID, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such published portal", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`, with `Retry-After`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn read(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    accept: AcceptLanguage,
    mut tx: PublicTenantTx,
    ApiPath(slug): ApiPath<String>,
    ApiJson(body): ApiJson<TrackingTokenBody>,
) -> Result<Response, Problem> {
    limit_ip(&state, "portal-tracking", &ip).await?;
    let (portal, link, issue) = tracked(&mut tx, &slug, &body.token).await?;
    proven(&mut tx, &link).await?;
    let statuses = Statuses::of(&mut tx, &portal).await?;
    let language = Language::negotiated(tx.default_locale(), &accept);
    let request = request_view(
        &mut tx,
        &statuses,
        &language,
        issue,
        Viewer::Requester(link.requester_id),
    )
    .await?;
    tx.commit().await?;
    Ok(localized(
        &language,
        ApiJson(TrackedRequest {
            email: link.email,
            request,
        }),
    ))
}

/// `POST /api/v1/portal/{slug}/tracking/comments`.
#[utoipa::path(
    post,
    path = "/portal/{slug}/tracking/comments",
    tag = TAG,
    operation_id = "commentTrackedRequest",
    summary = "Comment on a request through its tracking link",
    description = "Its requester, whatever its status: a public comment, seen by the team and through the \
                   link. Mentions are refused. Recorded in its history with the origin `portal`; writes \
                   `comment.created` to the event outbox.",
    security(()),
    params(("slug" = String, Path, description = "Slug of the portal")),
    request_body = TrackingCommentBody,
    responses(
        (status = 201, description = "The comment", body = CommentView),
        (status = 400, description = "`validation_failed`: `content` (`required`, `invalid`, `mentions_not_allowed`, or a rich text code)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = LINK_INVALID, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such published portal", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`node.archived`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`, with `Retry-After`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn comment(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    mut tx: PublicTenantTx,
    ApiPath(slug): ApiPath<String>,
    ApiJson(body): ApiJson<TrackingCommentBody>,
) -> Result<Response, Problem> {
    limit_ip(&state, "portal-tracking", &ip).await?;
    let (portal, link, issue) = tracked(&mut tx, &slug, &body.token).await?;
    ensure_open(&portal)?;
    let doc = requester_doc(&body.content)?;
    let written =
        infra::tickets::comments::write_by_requester(&mut tx, link.requester_id, &issue, &doc).await?;
    // After the comment: attached to the member of the email with the rest.
    proven(&mut tx, &link).await?;
    let comment = infra::comments::find(&mut tx, written.id)
        .await?
        .ok_or(Problem::new(ErrorCode::NotFound))?;
    tracing::info!(
        target: "audit",
        requester = %link.requester_id,
        issue = %issue.id,
        comment = %comment.id,
        "request commented through its tracking link"
    );
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        ApiJson(comment_view(comment, Viewer::Requester(link.requester_id))),
    )
        .into_response())
}

/// `POST /api/v1/portal/{slug}/tracking/attachments/{attachmentId}/content`.
#[utoipa::path(
    post,
    path = "/portal/{slug}/tracking/attachments/{attachmentId}/content",
    tag = TAG,
    operation_id = "downloadTrackedRequestAttachment",
    summary = "Download a file of a request through its tracking link",
    description = "Once the antivirus found the file clean: the address to download it from, for 15 minutes \
                   (a token cannot travel in a link's address, so the answer is not a redirection).",
    security(()),
    params(
        ("slug" = String, Path, description = "Slug of the portal"),
        ("attachmentId" = Uuid, Path, description = "Id of the attachment"),
    ),
    request_body = TrackingTokenBody,
    responses(
        (status = 200, description = "Where to download it", body = DownloadLink),
        (status = 403, description = LINK_INVALID, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such published portal, or attachment of the request", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`attachment.not_scanned`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`, with `Retry-After`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 503, description = "`storage.unavailable`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn download(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: axum::http::HeaderMap,
    mut tx: PublicTenantTx,
    ApiPath((slug, attachment_id)): ApiPath<(String, Uuid)>,
    ApiJson(body): ApiJson<TrackingTokenBody>,
) -> Result<ApiJson<DownloadLink>, Problem> {
    let storage = storage_of(&state)?;
    limit_ip(&state, "portal-tracking", &ip).await?;
    let (_, _, issue) = tracked(&mut tx, &slug, &body.token).await?;
    let attachment =
        crate::portal_requests::shown_attachment_of(&mut tx, &issue, attachment_id, false).await?;
    let url = download_url(storage, &browser_host(&state, tx.slug(), &headers), &attachment)?;
    tx.commit().await?;
    Ok(ApiJson(DownloadLink { url }))
}

// --- Erasure --------------------------------------------------------------------

/// `POST /api/v1/tenant/anonymous-requesters/erasure`.
#[utoipa::path(
    post,
    path = "/tenant/anonymous-requesters/erasure",
    tag = crate::members::TAG,
    security(("session" = [])),
    operation_id = "eraseAnonymousRequester",
    summary = "Erase a requester without an account by their email",
    description = "Tenant admins only (GDPR). The email is removed and every tracking link of the requester \
                   stops working; their tickets and comments stay, without the email. Tickets already \
                   attached to an account keep it.",
    request_body = RequesterErasureBody,
    responses(
        (status = 204, description = "Erased"),
        (status = 400, description = "`validation_failed`: `email` (`required`, `email`)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No requester without an account has this email", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn erase(
    mut tx: TenantTx,
    ApiJson(body): ApiJson<RequesterErasureBody>,
) -> Result<StatusCode, Problem> {
    require_member_admin(&tx)?;
    if body.email.trim().is_empty() {
        return Err(Problem::validation(vec![FieldError::new("email", "required")]));
    }
    let email = normalize_email(&body.email)
        .ok_or_else(|| Problem::validation(vec![FieldError::new("email", "email")]))?;
    if !repo::erase(&mut tx, &email).await? {
        return Err(Problem::new(ErrorCode::NotFound));
    }
    let actor = tx.account_id();
    tx.commit().await?;
    tracing::info!(target: "audit", actor = %actor, "anonymous requester erased");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_holds_the_email_the_captcha_and_the_request() {
        let body: AnonymousRequestBody = serde_json::from_value(serde_json::json!({
            "email": "m.roche@example.org",
            "website": "",
            "captcha": {"id": "abc", "nonce": "42"},
            "request": {"requestTypeId": Uuid::from_u128(1), "summary": "Mailbox"}
        }))
        .unwrap();
        assert_eq!(body.website.as_deref(), Some(""));
        assert_eq!(body.captcha.nonce, "42");
        // Unknown fields are refused, inside the request too.
        let unknown = serde_json::json!({
            "email": "m.roche@example.org",
            "captcha": {"id": "abc", "nonce": "42"},
            "request": {"requestTypeId": Uuid::from_u128(1), "summary": "Mailbox", "reporterId": Uuid::nil()}
        });
        assert!(serde_json::from_value::<AnonymousRequestBody>(unknown).is_err());
    }

    #[test]
    fn limit_keys_are_per_tenant() {
        let tenant = Uuid::from_u128(7);
        assert_eq!(
            ip_key(tenant, "203.0.113.9"),
            "portal-anonymous:ip:00000000-0000-0000-0000-000000000007:203.0.113.9"
        );
        assert!(email_key(tenant, "a@b.example").ends_with(":a@b.example"));
    }
}
