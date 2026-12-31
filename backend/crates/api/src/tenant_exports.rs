//! Exports of a whole organization (specification §3 and §14, L18-US01):
//! asked by its tenant admins (`/tenant/exports`), or by the platform super
//! admin for any organization (`/platform/tenants/{id}/exports`).
//!
//! The worker writes the archive in the background, then emails whoever
//! asked. One export at a time for an organization; its last archive is
//! kept 7 days, and goes with the organization when that is deleted.
//!
//! Sessions only: no API token takes a whole organization away.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use infra::platform::Tenant;
use infra::tenant_exports::{self as repo, TenantExport};
use infra::uuid::Uuid;
use serde::Serialize;
use time::OffsetDateTime;
use utoipa::ToSchema;

use crate::extract::{ApiJson, ApiPath};
use crate::issue_attachments::{browser_host, redirect, storage_of};
use crate::platform::{self, PlatformAdmin, conflict_problem};
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::tenant::{AppState, TenantTx};

pub const TAG: &str = "tenant-exports";

/// Where the export of an organization stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = TenantExportStatus)]
pub enum StatusView {
    /// Waiting for the worker, or to be tried again.
    Queued,
    /// Being written.
    Running,
    /// Its archive can be downloaded.
    Ready,
    /// Given up after three attempts: ask for another one.
    Failed,
}

/// An export of the whole organization.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TenantExport)]
pub struct ExportView {
    id: Uuid,
    status: StatusView,
    /// Asked by the platform super admin, not by an admin of the organization.
    by_platform: bool,
    /// Name of the member who asked; `null` for the platform super admin, or
    /// someone no longer a member.
    #[schema(required = true)]
    requested_by: Option<String>,
    /// Size of the archive, once ready.
    #[schema(required = true)]
    size_bytes: Option<i64>,
    /// Rows of all its tables, once ready.
    #[schema(required = true)]
    rows: Option<i64>,
    /// Attachments and logos in it, once ready.
    #[schema(required = true)]
    files: Option<i64>,
    /// `GET` it to download the archive, once ready.
    #[schema(
        required = true,
        example = "/api/v1/tenant/exports/01933b2e-7c4a-7b9e-8f3d-2a6c5e1f0b9a/file"
    )]
    download_path: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(required = true)]
    completed_at: Option<OffsetDateTime>,
    /// When the archive is deleted, once ready.
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(required = true)]
    expires_at: Option<OffsetDateTime>,
}

/// The exports of an organization.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TenantExportList)]
pub struct ExportList {
    /// Those not expired, newest first.
    items: Vec<ExportView>,
}

/// `export`, under the collection `base`.
fn view(export: &TenantExport, requested_by: Option<String>, base: &str) -> ExportView {
    let status = match export.status.as_str() {
        "running" => StatusView::Running,
        "ready" => StatusView::Ready,
        "failed" => StatusView::Failed,
        _ => StatusView::Queued,
    };
    ExportView {
        id: export.id,
        status,
        by_platform: export.by_platform,
        requested_by,
        size_bytes: export.size_bytes,
        rows: export.row_count,
        files: export.file_count,
        download_path: (status == StatusView::Ready).then(|| format!("{base}/{}/file", export.id)),
        created_at: export.created_at,
        completed_at: export.completed_at,
        expires_at: export.expires_at,
    }
}

fn no_such_export() -> Problem {
    Problem::new(ErrorCode::NotFound).with_detail("no such export, or expired")
}

/// The redirect to the archive of `export`, of the organization `slug`, for
/// the browser of the request, on the host of `host_slug`.
fn archive_link(
    state: &AppState,
    headers: &HeaderMap,
    host_slug: &str,
    slug: &str,
    export: &TenantExport,
) -> Result<Response, Problem> {
    let storage = storage_of(state)?;
    if export.status != "ready" {
        return Err(Problem::new(ErrorCode::ExportNotReady));
    }
    let name = format!("{slug}-export-{}.zip", export.created_at.date());
    let url = storage.download_url(
        &browser_host(state, host_slug, headers),
        &infra::storage::tenant_export_key(export.tenant_id, export.id),
        "application/zip",
        &infra::storage::content_disposition("attachment", &name),
    )?;
    redirect(&url)
}

// --- By the organization's admins ------------------------------------------

const TENANT_PATH: &str = "/api/v1/tenant/exports";

fn require_tenant_admin(tx: &TenantTx) -> Result<(), Problem> {
    if tx.member().tenant_role == infra::accounts::TenantRole::TenantAdmin {
        Ok(())
    } else {
        Err(Problem::new(ErrorCode::Forbidden))
    }
}

/// `exports` of the current tenant, with the names of who asked.
async fn views(tx: &mut TenantTx, exports: &[TenantExport]) -> Result<Vec<ExportView>, Problem> {
    let ids: Vec<Uuid> = exports
        .iter()
        .filter(|e| !e.by_platform)
        .filter_map(|e| e.requested_by)
        .collect();
    let names = infra::audit::names(tx, &ids).await?;
    Ok(exports
        .iter()
        .map(|export| {
            let name = export
                .requested_by
                .filter(|_| !export.by_platform)
                .and_then(|id| names.get(&id).cloned());
            view(export, name, TENANT_PATH)
        })
        .collect())
}

async fn of_tenant(tx: &mut TenantTx, id: Uuid) -> Result<TenantExport, Problem> {
    repo::list(tx, Some(id)).await?.pop().ok_or_else(no_such_export)
}

/// `GET /api/v1/tenant/exports`.
#[utoipa::path(
    get,
    path = "/tenant/exports",
    tag = TAG,
    security(("session" = [])),
    operation_id = "listTenantExports",
    summary = "The exports of the organization",
    description = "Tenant admins only: those not expired, newest first.",
    responses(
        (status = 200, description = "The exports", body = ExportList),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list(mut tx: TenantTx) -> Result<ApiJson<ExportList>, Problem> {
    require_tenant_admin(&tx)?;
    let exports = repo::list(&mut tx, None).await?;
    let items = views(&mut tx, &exports).await?;
    tx.commit().await?;
    Ok(ApiJson(ExportList { items }))
}

/// `POST /api/v1/tenant/exports`.
#[utoipa::path(
    post,
    path = "/tenant/exports",
    tag = TAG,
    security(("session" = [])),
    operation_id = "requestTenantExport",
    summary = "Export the whole organization",
    description = "Tenant admins only. The worker writes an archive of all the data of the organization \
                   (JSON) and its files, without any secret, then emails whoever asked. It includes \
                   confidential projects. The last archive is kept 7 days: a new one replaces it.",
    responses(
        (status = 202, description = "Queued", body = ExportView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin; `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`tenant_export.in_progress`: another one is under way", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 503, description = "`storage.unavailable`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    mut tx: TenantTx,
) -> Result<(StatusCode, ApiJson<ExportView>), Problem> {
    require_tenant_admin(&tx)?;
    storage_of(&state)?;
    let account = tx.person()?;
    let export = repo::request(&mut tx, infra::id::new_id(), account)
        .await?
        .map_err(|_| Problem::new(ErrorCode::TenantExportInProgress))?;
    let body = views(&mut tx, std::slice::from_ref(&export))
        .await?
        .pop()
        .ok_or_else(|| Problem::new(ErrorCode::Internal))?;
    let tenant = tx.tenant_id();
    tx.commit().await?;
    tracing::info!(target: "audit", actor = %account, %tenant, export = %export.id, "organization export asked");
    Ok((StatusCode::ACCEPTED, ApiJson(body)))
}

/// `GET /api/v1/tenant/exports/{id}`.
#[utoipa::path(
    get,
    path = "/tenant/exports/{id}",
    tag = TAG,
    security(("session" = [])),
    operation_id = "getTenantExport",
    summary = "Read an export of the organization",
    description = "Tenant admins only.",
    params(("id" = Uuid, Path, description = "Id of the export")),
    responses(
        (status = 200, description = "The export", body = ExportView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such export of the organization, or expired", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn read(mut tx: TenantTx, ApiPath(id): ApiPath<Uuid>) -> Result<ApiJson<ExportView>, Problem> {
    require_tenant_admin(&tx)?;
    let export = of_tenant(&mut tx, id).await?;
    let body = views(&mut tx, &[export])
        .await?
        .pop()
        .ok_or_else(no_such_export)?;
    tx.commit().await?;
    Ok(ApiJson(body))
}

/// `GET /api/v1/tenant/exports/{id}/file`.
#[utoipa::path(
    get,
    path = "/tenant/exports/{id}/file",
    tag = TAG,
    security(("session" = [])),
    operation_id = "downloadTenantExport",
    summary = "Download an export of the organization",
    description = "Tenant admins only, until it expires: a redirect to a link of the storage valid 15 minutes.",
    params(("id" = Uuid, Path, description = "Id of the export")),
    responses(
        (status = 303, description = "To the archive", headers(("Location" = String, description = "Short-lived link to the archive"))),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such export of the organization, or expired", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`export.not_ready`: under way or failed", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 503, description = "`storage.unavailable`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn download(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let export = of_tenant(&mut tx, id).await?;
    let response = archive_link(&state, &headers, tx.slug(), tx.slug(), &export)?;
    let (actor, tenant) = (tx.account_id(), tx.tenant_id());
    tx.commit().await?;
    tracing::info!(target: "audit", %actor, %tenant, export = %id, "organization export downloaded");
    Ok(response)
}

// --- By the platform super admin -------------------------------------------

/// The organization `id` and its exports not expired; only `export` when given.
async fn of_platform(
    tx: &mut PlatformAdmin,
    id: Uuid,
    export: Option<Uuid>,
) -> Result<(Tenant, Vec<TenantExport>), Problem> {
    let actor = tx.actor();
    let tenant = infra::platform::get(tx, actor, id)
        .await?
        .map_err(conflict_problem)?;
    let exports = repo::list_for_platform(tx, actor, id, export)
        .await?
        .map_err(conflict_problem)?;
    Ok((tenant, exports))
}

fn platform_path(tenant: Uuid) -> String {
    format!("{}/{tenant}/exports", platform::PATH)
}

/// `GET /api/v1/platform/tenants/{id}/exports`.
#[utoipa::path(
    get,
    path = "/platform/tenants/{id}/exports",
    tag = platform::TAG,
    security(("session" = [])),
    operation_id = "listPlatformTenantExports",
    summary = "The exports of a tenant",
    description = "Platform super admin only: those not expired, newest first.",
    params(("id" = Uuid, Path, description = "Id of the tenant")),
    responses(
        (status = 200, description = "The exports", body = ExportList),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a platform super admin", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such tenant", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn platform_list(
    mut tx: PlatformAdmin,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<ApiJson<ExportList>, Problem> {
    let (_, exports) = of_platform(&mut tx, id, None).await?;
    tx.commit().await?;
    let base = platform_path(id);
    Ok(ApiJson(ExportList {
        items: exports.iter().map(|e| view(e, None, &base)).collect(),
    }))
}

/// `POST /api/v1/platform/tenants/{id}/exports`.
#[utoipa::path(
    post,
    path = "/platform/tenants/{id}/exports",
    tag = platform::TAG,
    security(("session" = [])),
    operation_id = "requestPlatformTenantExport",
    summary = "Export a whole tenant",
    description = "Platform super admin only, to hand its data over or keep it before a deletion. The worker \
                   writes an archive of all the data of the tenant (JSON) and its files, without any secret, \
                   then emails whoever asked. The last archive is kept 7 days, and goes with the tenant: \
                   download it before deleting the tenant.",
    params(("id" = Uuid, Path, description = "Id of the tenant")),
    responses(
        (status = 202, description = "Queued", body = ExportView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a platform super admin; `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such tenant, or it is being deleted", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`tenant_export.in_progress`: another one is under way", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 503, description = "`storage.unavailable`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn platform_create(
    State(state): State<AppState>,
    mut tx: PlatformAdmin,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<(StatusCode, ApiJson<ExportView>), Problem> {
    storage_of(&state)?;
    let actor = tx.actor();
    let export = repo::request_by_platform(&mut tx, actor, id, infra::id::new_id())
        .await?
        .map_err(conflict_problem)?
        .map_err(|_| Problem::new(ErrorCode::TenantExportInProgress))?;
    tx.commit().await?;
    tracing::info!(target: "audit", %actor, tenant = %id, export = %export.id, "organization export asked by the platform");
    Ok((
        StatusCode::ACCEPTED,
        ApiJson(view(&export, None, &platform_path(id))),
    ))
}

/// `GET /api/v1/platform/tenants/{id}/exports/{exportId}`.
#[utoipa::path(
    get,
    path = "/platform/tenants/{id}/exports/{exportId}",
    tag = platform::TAG,
    security(("session" = [])),
    operation_id = "getPlatformTenantExport",
    summary = "Read an export of a tenant",
    description = "Platform super admin only.",
    params(
        ("id" = Uuid, Path, description = "Id of the tenant"),
        ("exportId" = Uuid, Path, description = "Id of the export"),
    ),
    responses(
        (status = 200, description = "The export", body = ExportView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a platform super admin", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such tenant or export, or expired", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn platform_read(
    mut tx: PlatformAdmin,
    ApiPath((id, export)): ApiPath<(Uuid, Uuid)>,
) -> Result<ApiJson<ExportView>, Problem> {
    let (_, exports) = of_platform(&mut tx, id, Some(export)).await?;
    tx.commit().await?;
    let export = exports.first().ok_or_else(no_such_export)?;
    Ok(ApiJson(view(export, None, &platform_path(id))))
}

/// `GET /api/v1/platform/tenants/{id}/exports/{exportId}/file`.
#[utoipa::path(
    get,
    path = "/platform/tenants/{id}/exports/{exportId}/file",
    tag = platform::TAG,
    security(("session" = [])),
    operation_id = "downloadPlatformTenantExport",
    summary = "Download an export of a tenant",
    description = "Platform super admin only, until it expires: a redirect to a link of the storage valid 15 minutes.",
    params(
        ("id" = Uuid, Path, description = "Id of the tenant"),
        ("exportId" = Uuid, Path, description = "Id of the export"),
    ),
    responses(
        (status = 303, description = "To the archive", headers(("Location" = String, description = "Short-lived link to the archive"))),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a platform super admin", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such tenant or export, or expired", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`export.not_ready`: under way or failed", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 503, description = "`storage.unavailable`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn platform_download(
    State(state): State<AppState>,
    mut tx: PlatformAdmin,
    headers: HeaderMap,
    ApiPath((id, export_id)): ApiPath<(Uuid, Uuid)>,
) -> Result<Response, Problem> {
    let (tenant, exports) = of_platform(&mut tx, id, Some(export_id)).await?;
    let export = exports.first().ok_or_else(no_such_export)?;
    let response = archive_link(&state, &headers, tx.slug(), &tenant.slug, export)?;
    let actor = tx.actor();
    tx.commit().await?;
    tracing::info!(target: "audit", %actor, tenant = %id, export = %export_id, "organization export downloaded by the platform");
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_ready_export_has_a_download_path() {
        let at = OffsetDateTime::UNIX_EPOCH;
        let mut export = TenantExport {
            id: Uuid::nil(),
            tenant_id: Uuid::nil(),
            requested_by: None,
            by_platform: true,
            status: "running".to_owned(),
            size_bytes: None,
            row_count: None,
            file_count: None,
            created_at: at,
            completed_at: None,
            expires_at: None,
        };
        let running = view(&export, None, TENANT_PATH);
        assert_eq!(
            (running.status, running.download_path),
            (StatusView::Running, None)
        );
        export.status = "ready".to_owned();
        assert_eq!(
            view(&export, None, TENANT_PATH).download_path.as_deref(),
            Some("/api/v1/tenant/exports/00000000-0000-0000-0000-000000000000/file")
        );
        export.status = "failed".to_owned();
        assert_eq!(view(&export, None, TENANT_PATH).status, StatusView::Failed);
    }
}
