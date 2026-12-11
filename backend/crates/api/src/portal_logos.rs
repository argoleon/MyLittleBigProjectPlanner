//! Logos of request portals (L13-US07), uploaded like attachments: the
//! browser sends the file straight to the storage, the API only checks and
//! records (`crate::issue_attachments`).
//!
//! 1. `POST /portals/{id}/logos` announces a logo (size, type): a PNG, JPEG
//!    or WebP image of 2 MB at most; the answer holds the URL to `PUT` it to.
//! 2. `POST …/logos/{logoId}/uploaded` once it is: its size is checked in
//!    the storage and the worker's job queued, which scans it with the
//!    antivirus and draws it again as a PNG fitting the portal's header
//!    (`infra::portal_logos::scan`).
//! 3. `GET …/logos/{logoId}` tells where it stands; `…/content`
//!    redirects to the image once clean, for the Appearance tab's preview.
//! 4. `PUT /portals/{id}/appearance` with its `logoId` shows it on the
//!    portal; the portal's other logos then go.
//!
//! An upload that never comes is forgotten after an hour. Tenant admins
//! only.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::attachments::Status;
use domain::validation::FieldError;
use infra::portal_logos::{self as repo, Logo, LogoJob};
use infra::portals::Portal;
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::extract::{ApiJson, ApiPath};
use crate::issue_attachments::{StatusView, browser_host, storage_of};
use crate::portals::{FORBIDDEN, TAG, require_tenant_admin};
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::tenant::{AppState, TenantTx};

/// A logo of a portal and where it stands.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalLogo)]
pub struct LogoView {
    id: Uuid,
    /// `clean` once usable; `infected` or `rejected` (not a PNG, JPEG or
    /// WebP image within 4096 × 4096 pixels) never.
    status: StatusView,
    /// In pixels once clean, at most 480 × 128.
    #[schema(required = true, example = 240)]
    width: Option<i32>,
    #[schema(required = true, example = 64)]
    height: Option<i32>,
}

impl From<Logo> for LogoView {
    fn from(logo: Logo) -> Self {
        Self {
            id: logo.id,
            status: logo.status.into(),
            width: logo.width,
            height: logo.height,
        }
    }
}

/// A logo to upload.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = NewPortalLogo, example = json!({"size": 18342, "mediaType": "image/png"}))]
pub struct NewLogoBody {
    /// In bytes, 2 MB (2,097,152) at most.
    size: u64,
    /// `image/png`, `image/jpeg` or `image/webp`.
    media_type: String,
}

/// A logo announced, and where to send it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalLogoUpload)]
pub struct UploadView {
    logo: LogoView,
    /// Relative URL to `PUT` the file to, with exactly `size` bytes, within
    /// 15 minutes.
    upload_url: String,
}

/// The portal `id`, for a tenant admin; 404 otherwise.
async fn managed_portal(tx: &mut TenantTx, id: Uuid) -> Result<Portal, Problem> {
    require_tenant_admin(tx)?;
    infra::portals::find(tx, id)
        .await?
        .ok_or_else(|| Problem::new(ErrorCode::NotFound))
}

/// The logo `id` of `portal`; 404 otherwise.
async fn logo_of(tx: &mut TenantTx, portal: &Portal, id: Uuid, lock: bool) -> Result<Logo, Problem> {
    let found = if lock {
        repo::lock(tx, id).await?
    } else {
        repo::find(tx, id).await?
    };
    found
        .filter(|l| l.portal_id == portal.id)
        .ok_or_else(|| Problem::new(ErrorCode::NotFound).with_detail("no such logo"))
}

/// `POST /api/v1/portals/{id}/logos`.
#[utoipa::path(
    post,
    path = "/portals/{id}/logos",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "createPortalLogo",
    summary = "Announce a logo to upload for a portal",
    description = "Tenant admins. Answers the URL to `PUT` the file to; call `…/uploaded` once it is. An upload \
                   that never comes is forgotten after an hour.",
    params(("id" = Uuid, Path, description = "Id of the portal")),
    request_body = NewLogoBody,
    responses(
        (status = 201, description = "The logo, pending its upload", body = UploadView),
        (status = 400, description = "`validation_failed`: `size` `empty` or `too_large` (2 MB at most), \
                                      `mediaType` `unsupported`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal in this organization", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 503, description = "`storage.unavailable`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(portal_id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<NewLogoBody>,
) -> Result<Response, Problem> {
    let storage = storage_of(&state)?;
    let portal = managed_portal(&mut tx, portal_id).await?;
    if let Err(refusal) = domain::portal_branding::check_logo(body.size, &body.media_type) {
        let (field, code) = refusal.error();
        return Err(Problem::validation(vec![FieldError::new(field, code)]));
    }
    let id = infra::id::new_id();
    let upload_key = repo::upload_key(tx.tenant_id(), id);
    let size = i64::try_from(body.size).map_err(|e| Problem::internal(&e))?;
    let account = tx.account_id();
    let logo = repo::insert(&mut tx, id, portal.id, size, &upload_key, account).await?;
    let payload = serde_json::to_value(LogoJob { logo_id: id }).map_err(|e| Problem::internal(&e))?;
    infra::jobs::enqueue_in(
        &mut tx,
        repo::EXPIRE_JOB,
        &payload,
        infra::attachments::UPLOAD_WINDOW,
    )
    .await?;
    let upload_url =
        storage.upload_url(&browser_host(&state, tx.slug(), &headers), &upload_key, body.size)?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        ApiJson(UploadView {
            logo: logo.into(),
            upload_url,
        }),
    )
        .into_response())
}

/// `POST /api/v1/portals/{id}/logos/{logoId}/uploaded`.
#[utoipa::path(
    post,
    path = "/portals/{id}/logos/{logoId}/uploaded",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "completePortalLogo",
    summary = "Confirm a portal logo is uploaded",
    description = "Tenant admins. Once the storage holds the whole file, queues its antivirus scan and \
                   re-encoding: follow `…/logos/{logoId}` until it is `clean`. A logo already confirmed is \
                   answered as it stands.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("logoId" = Uuid, Path, description = "Id of the logo"),
    ),
    responses(
        (status = 200, description = "The logo, being scanned", body = LogoView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal or logo", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`attachment.not_uploaded`: the storage does not hold the file announced",
         body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 503, description = "`storage.unavailable`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn uploaded(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiPath((portal_id, logo_id)): ApiPath<(Uuid, Uuid)>,
) -> Result<ApiJson<LogoView>, Problem> {
    let storage = storage_of(&state)?;
    let portal = managed_portal(&mut tx, portal_id).await?;
    let logo = logo_of(&mut tx, &portal, logo_id, true).await?;
    if logo.status != Status::Pending {
        tx.commit().await?;
        return Ok(ApiJson(logo.into()));
    }
    let stored = storage.size_of(&logo.upload_key).await?;
    if stored != u64::try_from(logo.size).ok() {
        return Err(Problem::new(ErrorCode::AttachmentNotUploaded));
    }
    repo::mark_uploaded(&mut tx, logo.id).await?;
    let payload = serde_json::to_value(LogoJob { logo_id: logo.id }).map_err(|e| Problem::internal(&e))?;
    infra::jobs::enqueue(&mut tx, repo::SCAN_JOB, &payload).await?;
    tracing::info!(target: "audit", actor = %tx.account_id(), portal = %portal.id, logo = %logo.id, "portal logo uploaded");
    let logo = logo_of(&mut tx, &portal, logo_id, false).await?;
    tx.commit().await?;
    Ok(ApiJson(logo.into()))
}

/// `GET /api/v1/portals/{id}/logos/{logoId}`.
#[utoipa::path(
    get,
    path = "/portals/{id}/logos/{logoId}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "getPortalLogo",
    summary = "Where a portal logo stands",
    description = "Tenant admins.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("logoId" = Uuid, Path, description = "Id of the logo"),
    ),
    responses(
        (status = 200, description = "The logo", body = LogoView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal or logo", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn read(
    mut tx: TenantTx,
    ApiPath((portal_id, logo_id)): ApiPath<(Uuid, Uuid)>,
) -> Result<ApiJson<LogoView>, Problem> {
    let portal = managed_portal(&mut tx, portal_id).await?;
    let logo = logo_of(&mut tx, &portal, logo_id, false).await?;
    tx.commit().await?;
    Ok(ApiJson(logo.into()))
}

/// `GET /api/v1/portals/{id}/logos/{logoId}/content`.
#[utoipa::path(
    get,
    path = "/portals/{id}/logos/{logoId}/content",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "readPortalLogoContent",
    summary = "The image of a portal logo",
    description = "Tenant admins, once the logo is clean: redirects (303) to the PNG the server drew from it.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("logoId" = Uuid, Path, description = "Id of the logo"),
    ),
    responses(
        (status = 303, description = "To the image", headers(("Location" = String, description = "A presigned URL of the image"))),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal or logo", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`portal.logo_not_scanned`: not clean (yet)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 503, description = "`storage.unavailable`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn content(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath((portal_id, logo_id)): ApiPath<(Uuid, Uuid)>,
) -> Result<Response, Problem> {
    let storage = storage_of(&state)?;
    let portal = managed_portal(&mut tx, portal_id).await?;
    let logo = logo_of(&mut tx, &portal, logo_id, false).await?;
    let Some(key) = logo.image_key.filter(|_| logo.status == Status::Clean) else {
        return Err(Problem::new(ErrorCode::PortalLogoNotScanned));
    };
    let host = browser_host(&state, tx.slug(), &headers);
    tx.commit().await?;
    let url = storage.download_url(
        &host,
        &key,
        "image/png",
        &infra::storage::content_disposition("inline", "logo.png"),
    )?;
    crate::portals::image_redirect(&url)
}
