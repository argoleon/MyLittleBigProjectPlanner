//! Request portals (specification §11, L13-US01). Tenant admins create a
//! portal on a project, set who reaches it and publish it; requesters open
//! it at `/portal/<slug>`, where `GET /api/v1/portal/{slug}` decides access
//! with [`domain::portals::access`].

use std::collections::BTreeMap;

use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use domain::account::{AccountType, TenantRole};
use domain::portals::{
    Access, PortalAccess, PortalInput, Visibility, Visitor, options_not_allowed, validate,
};
use domain::validation::FieldError;
use infra::portals::{self as repo, Portal, WriteConflict};
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;

use crate::etag::{etag, if_none_match, require_if_match};
use crate::extract::{ApiJson, ApiPath};
use crate::idempotency::{self, Start};
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::tenant::{AppState, PortalTx, TenantTx};

pub const TAG: &str = "portals";

const PATH: &str = "/api/v1/portals";

/// 403 unless the signed-in member is a tenant admin.
pub(crate) fn require_tenant_admin(tx: &TenantTx) -> Result<(), Problem> {
    if tx.member().tenant_role == TenantRole::TenantAdmin {
        Ok(())
    } else {
        Err(Problem::new(ErrorCode::Forbidden).with_detail("tenant admins only"))
    }
}

/// Who reaches a portal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PortalVisibility)]
pub enum VisibilityView {
    /// Everyone; without an account only if anonymous access is enabled.
    Public,
    /// Any account of the organization, internal or external.
    Authenticated,
    /// Internal accounts of the organization (through its SSO when required).
    #[default]
    Internal,
    /// Invited accounts only.
    InvitationOnly,
}

impl From<VisibilityView> for Visibility {
    fn from(view: VisibilityView) -> Self {
        match view {
            VisibilityView::Public => Self::Public,
            VisibilityView::Authenticated => Self::Authenticated,
            VisibilityView::Internal => Self::Internal,
            VisibilityView::InvitationOnly => Self::InvitationOnly,
        }
    }
}

impl From<Visibility> for VisibilityView {
    fn from(visibility: Visibility) -> Self {
        match visibility {
            Visibility::Public => Self::Public,
            Visibility::Authenticated => Self::Authenticated,
            Visibility::Internal => Self::Internal,
            Visibility::InvitationOnly => Self::InvitationOnly,
        }
    }
}

/// The project a portal feeds.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalProject)]
pub struct ProjectView {
    id: Uuid,
    #[schema(example = "SUP")]
    key: String,
    #[schema(example = "IT support")]
    name: String,
    /// Read-only: the portal cannot be published while it is.
    archived: bool,
}

/// A portal, as its administrators see it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = Portal)]
pub struct PortalView {
    id: Uuid,
    #[schema(example = "IT support")]
    name: String,
    #[schema(example = "it-support")]
    slug: String,
    /// Address of the portal on the organization's host.
    #[schema(example = "/portal/it-support")]
    path: String,
    project: ProjectView,
    visibility: VisibilityView,
    anonymous_enabled: bool,
    self_signup_enabled: bool,
    /// Reachable by requesters; a draft or unpublished portal answers 404
    /// to everyone but tenant admins.
    published: bool,
    /// When it was last published.
    #[schema(required = true)]
    #[serde(with = "time::serde::rfc3339::option")]
    published_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    /// Its request types: while it has some, its project stays.
    #[schema(example = 4)]
    request_type_count: i64,
    /// Seed of its color scheme, `#rrggbb`; none: the product's theme.
    #[schema(required = true, example = "#0b6e4f")]
    brand_color: Option<String>,
    /// Headline of its home per language; none: its name.
    #[schema(example = json!({"fr": "Comment pouvons-nous vous aider ?", "en": "How can we help?"}))]
    welcome_translations: BTreeMap<String, String>,
    /// The logo of its header; none: an icon.
    #[schema(required = true)]
    logo: Option<LogoView>,
    /// Requests a minute to its routes it sets for itself; none: the default.
    #[schema(required = true, example = 300)]
    rate_limit_per_minute: Option<i32>,
    /// Requests a minute to a portal that sets none
    /// (`PORTAL_RATE_LIMIT_PER_MINUTE`).
    #[schema(example = 300)]
    default_rate_limit_per_minute: u32,
    /// Requests a minute to all the portals of the organization together
    /// (`PORTAL_TENANT_RATE_LIMIT_PER_MINUTE`).
    #[schema(example = 1000)]
    tenant_rate_limit_per_minute: u32,
    #[schema(example = 1)]
    version: i64,
}

/// The logo of a portal: a PNG the server drew from the upload.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalLogoRef)]
pub struct LogoView {
    id: Uuid,
    /// In pixels, at most 480 × 128.
    #[schema(example = 240)]
    width: i32,
    #[schema(example = 64)]
    height: i32,
}

impl PortalView {
    pub(crate) fn of(portal: Portal, quota: domain::portal_branding::QuotaDefaults) -> Self {
        Self {
            id: portal.id,
            path: format!("/portal/{}", portal.slug),
            name: portal.name,
            slug: portal.slug,
            published: portal.published_at.is_some(),
            project: ProjectView {
                id: portal.project.id,
                key: portal.project.key,
                name: portal.project.name,
                archived: portal.project.archived,
            },
            visibility: portal.visibility.into(),
            anonymous_enabled: portal.anonymous_enabled,
            self_signup_enabled: portal.self_signup_enabled,
            published_at: portal.published_at,
            created_at: portal.created_at,
            request_type_count: portal.request_type_count,
            brand_color: portal.brand_color,
            welcome_translations: portal.welcome,
            logo: portal.logo.map(|l| LogoView {
                id: l.id,
                width: l.width,
                height: l.height,
            }),
            rate_limit_per_minute: portal.rate_limit_per_minute,
            default_rate_limit_per_minute: quota.portal,
            tenant_rate_limit_per_minute: quota.tenant,
            version: portal.version,
        }
    }
}

/// The portals of the tenant.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PortalList {
    /// By name.
    items: Vec<PortalView>,
}

/// A portal to create, or its new settings.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = PortalFields, example = json!({
    "name": "IT support",
    "slug": "it-support",
    "projectId": "01938c9e-7f3a-7cc2-9a41-6b1d2c3e4f50",
    "visibility": "public",
    "anonymousEnabled": true,
    "selfSignupEnabled": true
}))]
pub struct PortalBody {
    /// 1 to 100 characters.
    name: String,
    /// Address `/portal/<slug>`: 2 to 40 lower-case letters, digits and
    /// single hyphens, unique in the organization; fixed while published.
    slug: String,
    /// A project of the organization, not archived when it changes.
    project_id: Uuid,
    /// `internal` when left out.
    #[serde(default)]
    visibility: VisibilityView,
    /// Requests without an account: `public` portals only.
    #[serde(default)]
    anonymous_enabled: bool,
    /// External accounts sign themselves up: `public` and `authenticated`
    /// portals only.
    #[serde(default)]
    self_signup_enabled: bool,
    /// Requests a minute to its routes, 1 to 100,000; none: the default.
    #[serde(default)]
    rate_limit_per_minute: Option<u32>,
}

impl PortalBody {
    fn checked(&self) -> Result<PortalInput, Problem> {
        let input = PortalInput {
            name: self.name.clone(),
            slug: self.slug.clone(),
            visibility: self.visibility.into(),
            anonymous_enabled: self.anonymous_enabled,
            self_signup_enabled: self.self_signup_enabled,
        };
        let mut errors = validate(&input).err().unwrap_or_default();
        if self
            .rate_limit_per_minute
            .is_some_and(|l| !domain::portal_branding::valid_limit(l))
        {
            errors.push(FieldError::new("rateLimitPerMinute", "out_of_range"));
        }
        if !errors.is_empty() {
            return Err(Problem::validation(errors));
        }
        let not_allowed = options_not_allowed(&input);
        if !not_allowed.is_empty() {
            return Err(Problem::new(ErrorCode::PortalOptionNotAllowed).with_errors(not_allowed));
        }
        Ok(input)
    }
}

/// Whether requesters reach the portal.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(example = json!({"published": true}))]
pub struct PublicationBody {
    /// `true`: reachable by requesters; `false`: 404 to them.
    published: bool,
}

fn conflict_problem(conflict: WriteConflict) -> Problem {
    match conflict {
        WriteConflict::NotFound => Problem::new(ErrorCode::NotFound),
        WriteConflict::VersionMismatch => Problem::new(ErrorCode::PreconditionFailed),
        WriteConflict::SlugTaken => {
            Problem::new(ErrorCode::PortalSlugTaken).with_errors(vec![FieldError::new("slug", "taken")])
        }
        WriteConflict::SlugLocked => {
            Problem::new(ErrorCode::PortalSlugLocked).with_errors(vec![FieldError::new("slug", "immutable")])
        }
        WriteConflict::NoProject => Problem::validation(vec![FieldError::new("projectId", "not_found")]),
        WriteConflict::ProjectArchived => Problem::new(ErrorCode::NodeArchived),
        WriteConflict::Published => Problem::new(ErrorCode::PortalPublished),
        WriteConflict::ProjectLocked => Problem::new(ErrorCode::PortalProjectLocked)
            .with_errors(vec![FieldError::new("projectId", "locked")]),
        WriteConflict::LogoNotFound => Problem::validation(vec![FieldError::new("logoId", "not_found")]),
        WriteConflict::LogoNotScanned => Problem::new(ErrorCode::PortalLogoNotScanned),
    }
}

pub(crate) fn with_etag(mut response: Response, version: i64) -> Response {
    response
        .headers_mut()
        .insert(axum::http::header::ETAG, etag(version));
    response
}

pub(crate) const FORBIDDEN: &str = "`forbidden`: not a tenant admin; or `csrf.invalid`";

/// `GET /api/v1/portals`.
#[utoipa::path(
    get,
    path = "/portals",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "listPortals",
    summary = "List the portals of the organization",
    description = "Tenant admins. Every portal, published or not, by name: an organization has a few, no pages.",
    responses(
        (status = 200, description = "The portals", body = PortalList),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list(State(state): State<AppState>, mut tx: TenantTx) -> Result<ApiJson<PortalList>, Problem> {
    require_tenant_admin(&tx)?;
    let items = repo::list(&mut tx)
        .await?
        .into_iter()
        .map(|p| PortalView::of(p, state.portal_quota))
        .collect();
    tx.commit().await?;
    Ok(ApiJson(PortalList { items }))
}

/// `POST /api/v1/portals`: idempotent with `Idempotency-Key`.
#[utoipa::path(
    post,
    path = "/portals",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "createPortal",
    summary = "Create a portal",
    description = "Tenant admins. The portal starts as a draft: requesters reach it once published.",
    params(
        ("Idempotency-Key" = Option<String>, Header, description = "Unique key of this creation, 1 to 255 visible ASCII characters"),
    ),
    request_body = PortalBody,
    responses(
        (status = 201, description = "Created, unpublished", body = PortalView, headers(
            ("ETag" = String, description = "Version of the portal"),
            ("Location" = String, description = "URL of the portal"),
        )),
        (status = 400, description = "`validation_failed` (`name`: `required`, `too_long`; `slug`: `required`, \
                                      `format`; `projectId`: `not_found`); `portal.option_not_allowed` \
                                      (`anonymousEnabled`, `selfSignupEnabled`: `not_allowed` by the visibility)",
         body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`portal.slug_taken`; `node.archived`: the project is archived; or \
                                      `idempotency_key.in_flight`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 422, description = "`Idempotency-Key` already used for another request", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiJson(body): ApiJson<PortalBody>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let key = match idempotency::start(&mut tx, &headers, &format!("POST {PATH}"), &body).await? {
        Start::Proceed(key) => key,
        Start::Replay(response) => return Ok(response),
    };
    let input = body.checked()?;
    let account_id = tx.account_id();
    let portal = repo::insert(&mut tx, infra::id::new_id(), body.project_id, &input, account_id)
        .await?
        .map_err(conflict_problem)?;
    let portal = with_rate_limit(&mut tx, portal, body.rate_limit_per_minute).await?;
    tracing::info!(target: "audit", actor = %account_id, portal = %portal.id, "portal created");
    let (id, version) = (portal.id, portal.version);
    let view = PortalView::of(portal, state.portal_quota);
    let response =
        idempotency::created(&mut tx, key.as_deref(), &view, format!("{PATH}/{id}"), version).await?;
    tx.commit().await?;
    Ok(response)
}

/// `GET /api/v1/portals/{id}`.
#[utoipa::path(
    get,
    path = "/portals/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "getPortal",
    summary = "Read a portal",
    description = "Tenant admins.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("If-None-Match" = Option<String>, Header, description = "ETag already held: 304 if still current"),
    ),
    responses(
        (status = 200, description = "The portal", body = PortalView, headers(
            ("ETag" = String, description = "Version of the portal"),
        )),
        (status = 304, description = "Not modified since the `If-None-Match` ETag"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal in this organization", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn read(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let portal = repo::find(&mut tx, id)
        .await?
        .ok_or_else(|| Problem::new(ErrorCode::NotFound))?;
    tx.commit().await?;
    let version = portal.version;
    if if_none_match(&headers, version) {
        return Ok(with_etag(StatusCode::NOT_MODIFIED.into_response(), version));
    }
    Ok(with_etag(
        ApiJson(PortalView::of(portal, state.portal_quota)).into_response(),
        version,
    ))
}

/// `PUT /api/v1/portals/{id}`: requires `If-Match`.
#[utoipa::path(
    put,
    path = "/portals/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "updatePortal",
    summary = "Change a portal's settings",
    description = "Tenant admins. The slug stays while the portal is published, the project while it has \
                   request types.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("If-Match" = String, Header, description = "ETag of the version being replaced, or `*`"),
    ),
    request_body = PortalBody,
    responses(
        (status = 200, description = "The portal", body = PortalView, headers(
            ("ETag" = String, description = "New version of the portal"),
        )),
        (status = 400, description = "`validation_failed` or `portal.option_not_allowed`, as on creation",
         body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal in this organization", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`portal.slug_taken`; `portal.slug_locked`: published, the slug stays; \
                                      `portal.project_locked`: it has request types, the project stays; \
                                      `node.archived`: the new project is archived", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The portal changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<PortalBody>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let if_match = require_if_match(&headers)?;
    let input = body.checked()?;
    let portal = repo::update(&mut tx, id, if_match.versions(), body.project_id, &input)
        .await?
        .map_err(conflict_problem)?;
    let portal = with_rate_limit(&mut tx, portal, body.rate_limit_per_minute).await?;
    tracing::info!(target: "audit", actor = %tx.account_id(), portal = %id, "portal changed");
    let version = portal.version;
    tx.commit().await?;
    Ok(with_etag(
        ApiJson(PortalView::of(portal, state.portal_quota)).into_response(),
        version,
    ))
}

/// `portal` once it takes `limit` requests a minute (none: the default).
async fn with_rate_limit(tx: &mut TenantTx, portal: Portal, limit: Option<u32>) -> Result<Portal, Problem> {
    let limit = limit.and_then(|l| i32::try_from(l).ok());
    if portal.rate_limit_per_minute == limit {
        return Ok(portal);
    }
    repo::set_rate_limit(tx, portal.id, limit).await?;
    repo::find(tx, portal.id)
        .await?
        .ok_or_else(|| Problem::new(ErrorCode::NotFound))
}

/// `PUT /api/v1/portals/{id}/publication`: requires `If-Match`.
#[utoipa::path(
    put,
    path = "/portals/{id}/publication",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "setPortalPublication",
    summary = "Publish or unpublish a portal",
    description = "Tenant admins. Requesters reach a published portal; an unpublished one answers 404 to them. \
                   Setting the current state changes nothing.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("If-Match" = String, Header, description = "ETag of the portal, or `*`"),
    ),
    request_body = PublicationBody,
    responses(
        (status = 200, description = "The portal", body = PortalView, headers(
            ("ETag" = String, description = "Version of the portal"),
        )),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal in this organization", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`node.archived`: its project is archived, it cannot be published", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The portal changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn set_publication(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<PublicationBody>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let if_match = require_if_match(&headers)?;
    let portal = repo::set_published(&mut tx, id, if_match.versions(), body.published)
        .await?
        .map_err(conflict_problem)?;
    let what = if body.published {
        "portal published"
    } else {
        "portal unpublished"
    };
    tracing::info!(target: "audit", actor = %tx.account_id(), portal = %id, "{what}");
    let version = portal.version;
    tx.commit().await?;
    Ok(with_etag(
        ApiJson(PortalView::of(portal, state.portal_quota)).into_response(),
        version,
    ))
}

/// `DELETE /api/v1/portals/{id}`: requires `If-Match`.
#[utoipa::path(
    delete,
    path = "/portals/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "deletePortal",
    summary = "Delete an unpublished portal",
    description = "Tenant admins. The tickets it created stay in their project.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("If-Match" = String, Header, description = "ETag of the portal, or `*`"),
    ),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal in this organization", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`portal.published`: unpublish it first", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The portal changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn delete(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<StatusCode, Problem> {
    require_tenant_admin(&tx)?;
    let if_match = require_if_match(&headers)?;
    let logos = infra::portal_logos::keys_of_portal(&mut tx, id).await?;
    repo::delete(&mut tx, id, if_match.versions())
        .await?
        .map_err(conflict_problem)?;
    infra::attachments::delete_objects_later(&mut tx, &logos).await?;
    tracing::info!(target: "audit", actor = %tx.account_id(), portal = %id, "portal deleted");
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The appearance of a portal (L13-US07).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = PortalAppearance, example = json!({
    "brandColor": "#0b6e4f",
    "welcomeTranslations": {"fr": "Comment pouvons-nous vous aider ?", "en": "How can we help?"},
    "logoId": "01938c9e-7f3a-7cc2-9a41-6b1d2c3e4f50"
}))]
pub struct AppearanceBody {
    /// `#rrggbb`: the portal's whole Material 3 color scheme, light and
    /// dark, is derived from it. None: the product's theme.
    #[serde(default)]
    brand_color: Option<String>,
    /// The headline of the portal's home per language (`fr`, `en`), at
    /// most 120 characters on one line; a language left out shows another,
    /// none shows the portal's name.
    #[serde(default)]
    welcome_translations: BTreeMap<String, String>,
    /// A logo of the portal the antivirus found clean (`POST
    /// /portals/{id}/logos`); none: no logo. Its other logos are removed.
    #[serde(default)]
    logo_id: Option<Uuid>,
}

/// `PUT /api/v1/portals/{id}/appearance`: requires `If-Match`.
#[utoipa::path(
    put,
    path = "/portals/{id}/appearance",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "updatePortalAppearance",
    summary = "Change a portal's appearance",
    description = "Tenant admins. The brand color, welcome headline and logo requesters see.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("If-Match" = String, Header, description = "ETag of the version being replaced, or `*`"),
    ),
    request_body = AppearanceBody,
    responses(
        (status = 200, description = "The portal", body = PortalView, headers(
            ("ETag" = String, description = "New version of the portal"),
        )),
        (status = 400, description = "`validation_failed` (`brandColor`: `format`; `welcomeTranslations.<locale>`: \
                                      `too_long`, `unsupported_locale`; `logoId`: `not_found`, not a clean logo \
                                      of the portal)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal in this organization", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`portal.logo_not_scanned`: the logo is still being uploaded or scanned",
         body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The portal changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn set_appearance(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<AppearanceBody>,
) -> Result<Response, Problem> {
    use domain::portal_branding::{clean_welcome, parse_color, validate};
    require_tenant_admin(&tx)?;
    let if_match = require_if_match(&headers)?;
    validate(body.brand_color.as_deref(), &body.welcome_translations).map_err(Problem::validation)?;
    let appearance = repo::Appearance {
        brand_color: body.brand_color.as_deref().and_then(parse_color),
        welcome: clean_welcome(&body.welcome_translations),
        logo_id: body.logo_id,
    };
    let (portal, removed) = repo::set_appearance(&mut tx, id, if_match.versions(), &appearance)
        .await?
        .map_err(conflict_problem)?;
    infra::attachments::delete_objects_later(&mut tx, &removed).await?;
    tracing::info!(target: "audit", actor = %tx.account_id(), portal = %id, "portal appearance changed");
    let version = portal.version;
    tx.commit().await?;
    Ok(with_etag(
        ApiJson(PortalView::of(portal, state.portal_quota)).into_response(),
        version,
    ))
}

/// What every visitor of a portal sees of it before getting in: its name
/// and appearance (L13-US07).
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PortalBranding {
    #[schema(example = "IT support")]
    name: String,
    /// `#rrggbb`, the seed of the portal's color scheme; none: the
    /// product's theme.
    #[schema(required = true, example = "#0b6e4f")]
    brand_color: Option<String>,
    /// The logo of its header.
    #[schema(required = true)]
    logo: Option<BrandingLogo>,
}

/// A portal's logo, for an `<img>`.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalBrandingLogo)]
pub struct BrandingLogo {
    /// Its address (`GET /portal/{slug}/logo`), changing with the logo.
    #[schema(example = "/api/v1/portal/it-support/logo?v=01938c9e-7f3a-7cc2-9a41-6b1d2c3e4f50")]
    url: String,
    #[schema(example = 240)]
    width: i32,
    #[schema(example = 64)]
    height: i32,
}

/// The portal at `slug` if it shows itself to the visitor of `tx`:
/// published, or opened by a tenant admin (preview); else 404.
async fn shown(tx: &mut PortalTx, slug: &str) -> Result<Portal, Problem> {
    let portal = repo::find_by_slug(tx, slug)
        .await?
        .ok_or_else(|| Problem::new(ErrorCode::NotFound))?;
    let tenant_admin = tx
        .member()
        .is_some_and(|m| m.tenant_role == TenantRole::TenantAdmin);
    if portal.published() || tenant_admin {
        Ok(portal)
    } else {
        Err(Problem::new(ErrorCode::NotFound))
    }
}

/// `GET /api/v1/portal/{slug}/branding`.
#[utoipa::path(
    get,
    path = "/portal/{slug}/branding",
    tag = TAG,
    operation_id = "getPortalBranding",
    security((), ("session" = [])),
    summary = "The appearance of a portal",
    description = "Anyone, whatever the portal's visibility, so that its pages look like it before signing in: \
                   its name, brand color and logo. Unpublished portals: tenant admins only (preview).",
    params(("slug" = String, Path, description = "Slug of the portal")),
    responses(
        (status = 200, description = "Its appearance", body = PortalBranding),
        (status = 404, description = "No such portal, or not published", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn branding(
    mut tx: PortalTx,
    ApiPath(slug): ApiPath<String>,
) -> Result<ApiJson<PortalBranding>, Problem> {
    let portal = shown(&mut tx, &slug).await?;
    tx.commit().await?;
    let logo = portal.logo.map(|l| BrandingLogo {
        url: format!("/api/v1/portal/{}/logo?v={}", portal.slug, l.id),
        width: l.width,
        height: l.height,
    });
    Ok(ApiJson(PortalBranding {
        name: portal.name,
        brand_color: portal.brand_color,
        logo,
    }))
}

/// `GET /api/v1/portal/{slug}/logo`.
#[utoipa::path(
    get,
    path = "/portal/{slug}/logo",
    tag = TAG,
    operation_id = "readPortalLogo",
    security((), ("session" = [])),
    summary = "The logo of a portal",
    description = "Anyone, as its appearance: redirects (303) to the PNG the server drew from the uploaded logo. \
                   The address of the appearance carries the logo's id, so a new logo is a new address.",
    params(
        ("slug" = String, Path, description = "Slug of the portal"),
        ("v" = Option<String>, Query, description = "Id of the logo, ignored: makes each logo an address of its own"),
    ),
    responses(
        (status = 303, description = "To the image", headers(("Location" = String, description = "A presigned URL of the image"))),
        (status = 404, description = "No such portal, not published, or no logo", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 503, description = "`storage.unavailable`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn logo(
    State(state): State<AppState>,
    mut tx: PortalTx,
    headers: HeaderMap,
    ApiPath(slug): ApiPath<String>,
) -> Result<Response, Problem> {
    let storage = crate::issue_attachments::storage_of(&state)?;
    let portal = shown(&mut tx, &slug).await?;
    let logo = portal
        .logo
        .ok_or_else(|| Problem::new(ErrorCode::NotFound).with_detail("no logo"))?;
    let host = crate::issue_attachments::browser_host(&state, tx.slug(), &headers);
    tx.commit().await?;
    let url = storage.download_url(
        &host,
        &logo.image_key,
        "image/png",
        &infra::storage::content_disposition("inline", "logo.png"),
    )?;
    image_redirect(&url)
}

/// A redirect to an image the browser may keep for five minutes: well
/// within the life of the presigned URL.
pub(crate) fn image_redirect(url: &str) -> Result<Response, Problem> {
    let location = HeaderValue::from_str(url).map_err(|e| Problem::internal(&e))?;
    let mut response = StatusCode::SEE_OTHER.into_response();
    response.headers_mut().insert(header::LOCATION, location);
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=300"),
    );
    Ok(response)
}

/// A portal, as its requesters see it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PortalSite {
    #[schema(example = "it-support")]
    slug: String,
    #[schema(example = "IT support")]
    name: String,
    visibility: VisibilityView,
    /// Requests without an account are accepted.
    anonymous_enabled: bool,
    /// External accounts may sign themselves up.
    self_signup_enabled: bool,
    /// Opened by a tenant admin while unpublished: requesters do not reach it yet.
    preview: bool,
    /// The headline of its home per language; empty: its name.
    #[schema(example = json!({"fr": "Comment pouvons-nous vous aider ?", "en": "How can we help?"}))]
    welcome_translations: BTreeMap<String, String>,
    /// The requester signed in; None for an anonymous visitor.
    #[schema(required = true)]
    viewer: Option<PortalViewer>,
}

/// The requester signed in on a portal.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PortalViewer {
    #[schema(example = "Camille Martin")]
    name: String,
    /// An internal account, which also reaches the application.
    internal: bool,
}

/// Who opens `portal`, as [`access`](domain::portals::access) sees them:
/// invited when they accepted an invitation to it, not revoked since.
async fn visitor(tx: &mut PortalTx, portal: &Portal) -> Result<Visitor, Problem> {
    let Some(member) = tx.member() else {
        return Ok(Visitor::Anonymous);
    };
    let (account_id, account_type) = (member.account_id, member.account_type);
    let tenant_admin = member.tenant_role == TenantRole::TenantAdmin;
    // Only an invitation-only portal asks.
    let invited = portal.visibility == Visibility::InvitationOnly
        && infra::portal_accounts::is_invited(tx, portal.id, account_id).await?;
    Ok(match account_type {
        AccountType::Internal => Visitor::Internal {
            tenant_admin,
            invited,
        },
        AccountType::External => Visitor::External { invited },
    })
}

/// What `portal` says of itself to decide access.
pub(crate) fn gate(portal: &Portal) -> PortalAccess {
    PortalAccess {
        visibility: portal.visibility,
        published: portal.published(),
        anonymous_enabled: portal.anonymous_enabled,
    }
}

/// The portal at `slug`, if the visitor of `tx` gets in; else the problem
/// that says why not (sign in, refused, or 404 for an unpublished portal).
pub(crate) async fn open(tx: &mut PortalTx, slug: &str) -> Result<Portal, Problem> {
    let portal = repo::find_by_slug(tx, slug)
        .await?
        .ok_or_else(|| Problem::new(ErrorCode::NotFound))?;
    let visitor = visitor(tx, &portal).await?;
    match domain::portals::access(gate(&portal), visitor) {
        Access::Granted => Ok(portal),
        Access::SignInRequired => Err(Problem::new(ErrorCode::PortalSignInRequired)),
        Access::Denied => Err(Problem::new(ErrorCode::PortalAccessDenied)),
        Access::NotFound => Err(Problem::new(ErrorCode::NotFound)),
    }
}

/// `GET /api/v1/portal/{slug}`.
#[utoipa::path(
    get,
    path = "/portal/{slug}",
    tag = TAG,
    operation_id = "getPortalSite",
    security((), ("session" = [])),
    summary = "Open a portal",
    description = "Anyone the portal's visibility lets in: without an account on a public portal with anonymous \
                   access, any member of the organization on an authenticated one, internal members on an \
                   internal one, invited accounts on an invitation-only one. Tenant admins open every portal, \
                   unpublished ones included (preview).",
    params(("slug" = String, Path, description = "Slug of the portal")),
    responses(
        (status = 200, description = "The portal", body = PortalSite),
        (status = 401, description = "`portal.sign_in_required`: an account may get in", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`portal.access_denied`: this account does not get in", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal, or not published", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn site(mut tx: PortalTx, ApiPath(slug): ApiPath<String>) -> Result<ApiJson<PortalSite>, Problem> {
    let portal = open(&mut tx, &slug).await?;
    let viewer = tx.member().map(|m| PortalViewer {
        name: m.display_name.clone(),
        internal: m.account_type == AccountType::Internal,
    });
    tx.commit().await?;
    Ok(ApiJson(PortalSite {
        preview: !portal.published(),
        slug: portal.slug,
        name: portal.name,
        visibility: portal.visibility.into(),
        anonymous_enabled: portal.anonymous_enabled,
        self_signup_enabled: portal.self_signup_enabled,
        welcome_translations: portal.welcome,
        viewer,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(value: serde_json::Value) -> PortalBody {
        serde_json::from_value(value).expect("body")
    }

    #[test]
    fn a_body_without_visibility_makes_an_internal_portal_without_options() {
        let input = body(serde_json::json!({"name": "Help", "slug": "help", "projectId": Uuid::nil()}))
            .checked()
            .expect("valid");
        assert_eq!(input.visibility, Visibility::Internal);
        assert!(!input.anonymous_enabled && !input.self_signup_enabled);
    }

    #[test]
    fn invalid_fields_come_before_options_not_allowed() {
        let problem = body(serde_json::json!({
            "name": "", "slug": "help", "projectId": Uuid::nil(), "anonymousEnabled": true
        }))
        .checked()
        .unwrap_err();
        assert_eq!(problem.code, ErrorCode::ValidationFailed);
        assert_eq!(problem.errors, vec![FieldError::new("name", "required")]);

        let problem = body(serde_json::json!({
            "name": "Help", "slug": "help", "projectId": Uuid::nil(), "anonymousEnabled": true
        }))
        .checked()
        .unwrap_err();
        assert_eq!(problem.code, ErrorCode::PortalOptionNotAllowed);
        assert_eq!(
            problem.errors,
            vec![FieldError::new("anonymousEnabled", "not_allowed")]
        );
    }

    #[test]
    fn a_rate_limit_out_of_range_is_named() {
        let problem = body(serde_json::json!({
            "name": "Help", "slug": "help", "projectId": Uuid::nil(), "rateLimitPerMinute": 0
        }))
        .checked()
        .unwrap_err();
        assert_eq!(problem.code, ErrorCode::ValidationFailed);
        assert_eq!(
            problem.errors,
            vec![FieldError::new("rateLimitPerMinute", "out_of_range")]
        );
        assert!(
            body(serde_json::json!({
                "name": "Help", "slug": "help", "projectId": Uuid::nil(), "rateLimitPerMinute": 100_000
            }))
            .checked()
            .is_ok()
        );
    }

    #[test]
    fn appearance_bodies_default_to_nothing_and_refuse_unknown_fields() {
        let empty: AppearanceBody = serde_json::from_value(serde_json::json!({})).expect("body");
        assert!(
            empty.brand_color.is_none() && empty.welcome_translations.is_empty() && empty.logo_id.is_none()
        );
        let unknown = serde_json::json!({"brandColor": "#000000", "logo": "x"});
        assert!(serde_json::from_value::<AppearanceBody>(unknown).is_err());
    }

    #[test]
    fn unknown_fields_and_visibilities_are_refused() {
        let unknown =
            serde_json::json!({"name": "Help", "slug": "help", "projectId": Uuid::nil(), "logo": "x"});
        assert!(serde_json::from_value::<PortalBody>(unknown).is_err());
        let visibility = serde_json::json!({"name": "Help", "slug": "help", "projectId": Uuid::nil(), "visibility": "all"});
        assert!(serde_json::from_value::<PortalBody>(visibility).is_err());
    }

    #[test]
    fn visibilities_map_both_ways() {
        for visibility in Visibility::ALL {
            assert_eq!(Visibility::from(VisibilityView::from(visibility)), visibility);
        }
    }
}
