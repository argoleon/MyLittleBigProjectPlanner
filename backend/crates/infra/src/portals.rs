//! SQL of request portals (L13-US01). Row-level security scopes every query
//! to the current tenant.

use std::collections::BTreeMap;

use domain::portals::{PortalInput, Visibility};
use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

/// Name of the unique index of slugs.
const SLUG_UNIQUE: &str = "portal_tenant_slug_idx";

/// A portal, with its project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Portal {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub project: PortalProject,
    pub visibility: Visibility,
    pub anonymous_enabled: bool,
    pub self_signup_enabled: bool,
    /// `None` while a draft or unpublished.
    pub published_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub version: i64,
    /// Its request types: while it has some, its project stays.
    pub request_type_count: i64,
    /// `#rrggbb`; none: the product's theme (L13-US07).
    pub brand_color: Option<String>,
    /// The headline of its home, per language; empty: its name.
    pub welcome: BTreeMap<String, String>,
    /// The logo of its header, once clean.
    pub logo: Option<PortalLogo>,
    /// Requests a minute to its routes; none: the default.
    pub rate_limit_per_minute: Option<i32>,
}

/// The logo shown in a portal's header: a re-encoded PNG.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortalLogo {
    pub id: Uuid,
    pub width: i32,
    pub height: i32,
    /// Where the image is in the storage.
    pub image_key: String,
}

/// The appearance of a portal, validated, to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Appearance {
    pub brand_color: Option<String>,
    pub welcome: BTreeMap<String, String>,
    /// A clean logo of the portal; none: no logo.
    pub logo_id: Option<Uuid>,
}

impl Portal {
    pub fn published(&self) -> bool {
        self.published_at.is_some()
    }
}

/// The project a portal feeds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortalProject {
    pub id: Uuid,
    pub key: String,
    pub name: String,
    pub archived: bool,
}

/// Why a write did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteConflict {
    NotFound,
    VersionMismatch,
    /// Another portal of the tenant has this slug.
    SlugTaken,
    /// The target is not a project of the tenant.
    NoProject,
    /// The target project is archived.
    ProjectArchived,
    /// The slug of a published portal does not change.
    SlugLocked,
    /// A published portal is not deleted: unpublish it first.
    Published,
    /// The project of a portal with request types does not change: they
    /// create tickets of its configuration's types.
    ProjectLocked,
    /// The logo is not one of the portal's (or was refused).
    LogoNotFound,
    /// The logo is still being uploaded or scanned.
    LogoNotScanned,
}

pub type WriteResult<T> = Result<Result<T, WriteConflict>, sqlx::Error>;

struct Row {
    id: Uuid,
    name: String,
    slug: String,
    visibility: String,
    anonymous_enabled: bool,
    self_signup_enabled: bool,
    published_at: Option<OffsetDateTime>,
    created_at: OffsetDateTime,
    version: i64,
    project_id: Uuid,
    project_key: Option<String>,
    project_name: String,
    project_archived: bool,
    request_type_count: i64,
    brand_color: Option<String>,
    welcome: Option<Json<BTreeMap<String, String>>>,
    rate_limit_per_minute: Option<i32>,
    logo_id: Option<Uuid>,
    logo_width: Option<i32>,
    logo_height: Option<i32>,
    logo_key: Option<String>,
}

impl From<Row> for Portal {
    fn from(row: Row) -> Self {
        Self {
            id: row.id,
            name: row.name,
            slug: row.slug,
            project: PortalProject {
                id: row.project_id,
                key: row.project_key.unwrap_or_default(),
                name: row.project_name,
                archived: row.project_archived,
            },
            // The column's constraint lists the visibilities.
            visibility: Visibility::parse(&row.visibility).unwrap_or(Visibility::Internal),
            anonymous_enabled: row.anonymous_enabled,
            self_signup_enabled: row.self_signup_enabled,
            published_at: row.published_at,
            created_at: row.created_at,
            version: row.version,
            request_type_count: row.request_type_count,
            brand_color: row.brand_color,
            welcome: row.welcome.map(|w| w.0).unwrap_or_default(),
            logo: match (row.logo_id, row.logo_width, row.logo_height, row.logo_key) {
                (Some(id), Some(width), Some(height), Some(image_key)) => Some(PortalLogo {
                    id,
                    width,
                    height,
                    image_key,
                }),
                _ => None,
            },
            rate_limit_per_minute: row.rate_limit_per_minute,
        }
    }
}

/// Every portal of the tenant, by name (a tenant has a few).
pub async fn list(conn: &mut PgConnection) -> Result<Vec<Portal>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        r#"
        SELECT p.id, p.name, p.slug, p.visibility, p.anonymous_enabled, p.self_signup_enabled,
               p.published_at, p.created_at, p.version,
               n.id AS project_id, n.key AS project_key, n.name AS project_name,
               (n.archived_at IS NOT NULL) AS "project_archived!",
               (SELECT count(*) FROM request_type r WHERE r.portal_id = p.id) AS "request_type_count!",
               p.brand_color, p.welcome AS "welcome: Json<BTreeMap<String, String>>", p.rate_limit_per_minute,
               l.id AS "logo_id?", l.width AS "logo_width?", l.height AS "logo_height?",
               l.image_key AS "logo_key?"
        FROM portal p
        JOIN node n ON n.id = p.project_id
        LEFT JOIN portal_logo l ON l.id = p.logo_id AND l.status = 'clean'
        ORDER BY lower(p.name), p.id
        "#
    )
    .fetch_all(conn)
    .await
    .map(|rows| rows.into_iter().map(Portal::from).collect())
}

/// The portal `id`.
pub async fn find(conn: &mut PgConnection, id: Uuid) -> Result<Option<Portal>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        r#"
        SELECT p.id, p.name, p.slug, p.visibility, p.anonymous_enabled, p.self_signup_enabled,
               p.published_at, p.created_at, p.version,
               n.id AS project_id, n.key AS project_key, n.name AS project_name,
               (n.archived_at IS NOT NULL) AS "project_archived!",
               (SELECT count(*) FROM request_type r WHERE r.portal_id = p.id) AS "request_type_count!",
               p.brand_color, p.welcome AS "welcome: Json<BTreeMap<String, String>>", p.rate_limit_per_minute,
               l.id AS "logo_id?", l.width AS "logo_width?", l.height AS "logo_height?",
               l.image_key AS "logo_key?"
        FROM portal p
        JOIN node n ON n.id = p.project_id
        LEFT JOIN portal_logo l ON l.id = p.logo_id AND l.status = 'clean'
        WHERE p.id = $1
        "#,
        id
    )
    .fetch_optional(conn)
    .await
    .map(|row| row.map(Portal::from))
}

/// The portal at `slug`.
pub async fn find_by_slug(conn: &mut PgConnection, slug: &str) -> Result<Option<Portal>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        r#"
        SELECT p.id, p.name, p.slug, p.visibility, p.anonymous_enabled, p.self_signup_enabled,
               p.published_at, p.created_at, p.version,
               n.id AS project_id, n.key AS project_key, n.name AS project_name,
               (n.archived_at IS NOT NULL) AS "project_archived!",
               (SELECT count(*) FROM request_type r WHERE r.portal_id = p.id) AS "request_type_count!",
               p.brand_color, p.welcome AS "welcome: Json<BTreeMap<String, String>>", p.rate_limit_per_minute,
               l.id AS "logo_id?", l.width AS "logo_width?", l.height AS "logo_height?",
               l.image_key AS "logo_key?"
        FROM portal p
        JOIN node n ON n.id = p.project_id
        LEFT JOIN portal_logo l ON l.id = p.logo_id AND l.status = 'clean'
        WHERE p.slug = $1
        "#,
        slug
    )
    .fetch_optional(conn)
    .await
    .map(|row| row.map(Portal::from))
}

/// Whether `project_id` is a project of the tenant, and archived.
async fn project_state(conn: &mut PgConnection, project_id: Uuid) -> Result<Option<bool>, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT (archived_at IS NOT NULL) AS "archived!" FROM node WHERE id = $1 AND node_type = 'project'"#,
        project_id
    )
    .fetch_optional(conn)
    .await
}

/// Whether the portal `id` has request types.
async fn has_request_types(conn: &mut PgConnection, id: Uuid) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM request_type WHERE portal_id = $1) AS "exists!""#,
        id
    )
    .fetch_one(conn)
    .await
}

/// Checks the target project: a live project of the tenant.
async fn check_project(
    conn: &mut PgConnection,
    project_id: Uuid,
) -> Result<Option<WriteConflict>, sqlx::Error> {
    Ok(match project_state(conn, project_id).await? {
        None => Some(WriteConflict::NoProject),
        Some(true) => Some(WriteConflict::ProjectArchived),
        Some(false) => None,
    })
}

/// Creates the portal `id`, unpublished, on `project_id`. `input` is
/// validated, its options allowed by its visibility.
pub async fn insert(
    conn: &mut PgConnection,
    id: Uuid,
    project_id: Uuid,
    input: &PortalInput,
    created_by: Uuid,
) -> WriteResult<Portal> {
    if let Some(conflict) = check_project(conn, project_id).await? {
        return Ok(Err(conflict));
    }
    let inserted = sqlx::query!(
        r#"
        INSERT INTO portal (id, tenant_id, project_id, name, slug, visibility, anonymous_enabled,
                            self_signup_enabled, created_by)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, $7, $8)
        "#,
        id,
        project_id,
        input.name(),
        input.slug(),
        input.visibility.as_str(),
        input.anonymous_enabled,
        input.self_signup_enabled,
        created_by
    )
    .execute(&mut *conn)
    .await;
    if let Err(conflict) = map_unique_violation(inserted)? {
        return Ok(Err(conflict));
    }
    Ok(find(conn, id).await?.ok_or(WriteConflict::NotFound))
}

/// Replaces the portal `id`, if its version is one of `expected_versions`
/// (`None`: any). The slug of a published portal stays; a project change
/// needs a live project, and a portal without request types.
pub async fn update(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    project_id: Uuid,
    input: &PortalInput,
) -> WriteResult<Portal> {
    let Some(current) = lock(conn, id).await? else {
        return Ok(Err(WriteConflict::NotFound));
    };
    if expected_versions.is_some_and(|versions| !versions.contains(&current.version)) {
        return Ok(Err(WriteConflict::VersionMismatch));
    }
    if current.published_at.is_some() && current.slug != input.slug() {
        return Ok(Err(WriteConflict::SlugLocked));
    }
    if current.project_id != project_id {
        if let Some(conflict) = check_project(conn, project_id).await? {
            return Ok(Err(conflict));
        }
        if has_request_types(conn, id).await? {
            return Ok(Err(WriteConflict::ProjectLocked));
        }
    }
    let updated = sqlx::query!(
        r#"
        UPDATE portal
        SET project_id = $2, name = $3, slug = $4, visibility = $5, anonymous_enabled = $6,
            self_signup_enabled = $7, version = version + 1
        WHERE id = $1
        "#,
        id,
        project_id,
        input.name(),
        input.slug(),
        input.visibility.as_str(),
        input.anonymous_enabled,
        input.self_signup_enabled
    )
    .execute(&mut *conn)
    .await;
    if let Err(conflict) = map_unique_violation(updated)? {
        return Ok(Err(conflict));
    }
    Ok(find(conn, id).await?.ok_or(WriteConflict::NotFound))
}

/// Publishes or unpublishes the portal `id`, if its version is one of
/// `expected_versions`. Publishing needs a live project; publishing a
/// published portal (or the reverse) changes nothing, version included.
pub async fn set_published(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    published: bool,
) -> WriteResult<Portal> {
    let Some(current) = lock(conn, id).await? else {
        return Ok(Err(WriteConflict::NotFound));
    };
    if expected_versions.is_some_and(|versions| !versions.contains(&current.version)) {
        return Ok(Err(WriteConflict::VersionMismatch));
    }
    if current.published_at.is_some() != published {
        if published && let Some(conflict) = check_project(conn, current.project_id).await? {
            return Ok(Err(conflict));
        }
        sqlx::query!(
            r#"
            UPDATE portal
            SET published_at = CASE WHEN $2 THEN now() END, version = version + 1
            WHERE id = $1
            "#,
            id,
            published
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(find(conn, id).await?.ok_or(WriteConflict::NotFound))
}

/// Deletes the portal `id`, if unpublished and its version is one of
/// `expected_versions`. The tickets it created stay in their project.
pub async fn delete(conn: &mut PgConnection, id: Uuid, expected_versions: Option<&[i64]>) -> WriteResult<()> {
    let Some(current) = lock(conn, id).await? else {
        return Ok(Err(WriteConflict::NotFound));
    };
    if expected_versions.is_some_and(|versions| !versions.contains(&current.version)) {
        return Ok(Err(WriteConflict::VersionMismatch));
    }
    if current.published_at.is_some() {
        return Ok(Err(WriteConflict::Published));
    }
    sqlx::query!("DELETE FROM portal WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(Ok(()))
}

/// Sets the requests a minute the portal `id` takes (none: the default),
/// within the write that changes its settings: its version stays.
pub async fn set_rate_limit(
    conn: &mut PgConnection,
    id: Uuid,
    limit: Option<i32>,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE portal SET rate_limit_per_minute = $2 WHERE id = $1",
        id,
        limit
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Replaces the appearance of the portal `id`, if its version is one of
/// `expected_versions`. The logo must be a clean logo of the portal. The
/// portal's other logos are removed: the keys of their objects, to delete
/// from the storage, come with the portal.
pub async fn set_appearance(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    appearance: &Appearance,
) -> WriteResult<(Portal, Vec<String>)> {
    let Some(current) = lock(conn, id).await? else {
        return Ok(Err(WriteConflict::NotFound));
    };
    if expected_versions.is_some_and(|versions| !versions.contains(&current.version)) {
        return Ok(Err(WriteConflict::VersionMismatch));
    }
    if let Some(logo_id) = appearance.logo_id {
        let status = sqlx::query_scalar!(
            "SELECT status FROM portal_logo WHERE id = $1 AND portal_id = $2",
            logo_id,
            id
        )
        .fetch_optional(&mut *conn)
        .await?;
        match status.as_deref() {
            Some("clean") => {}
            Some("pending" | "scanning") => return Ok(Err(WriteConflict::LogoNotScanned)),
            _ => return Ok(Err(WriteConflict::LogoNotFound)),
        }
    }
    let welcome = (!appearance.welcome.is_empty()).then_some(Json(&appearance.welcome));
    sqlx::query!(
        r#"
        UPDATE portal
        SET brand_color = $2, welcome = $3, logo_id = $4, version = version + 1
        WHERE id = $1
        "#,
        id,
        appearance.brand_color,
        welcome as Option<Json<&BTreeMap<String, String>>>,
        appearance.logo_id
    )
    .execute(&mut *conn)
    .await?;
    let removed = crate::portal_logos::remove_others(conn, id, appearance.logo_id).await?;
    let portal = find(conn, id).await?.ok_or(sqlx::Error::RowNotFound)?;
    Ok(Ok((portal, removed)))
}

/// The requests a minute the portal at `slug` sets for itself (inner
/// none: the default); none for an unknown portal.
pub async fn rate_limit_of(conn: &mut PgConnection, slug: &str) -> Result<Option<Option<i32>>, sqlx::Error> {
    sqlx::query_scalar!("SELECT rate_limit_per_minute FROM portal WHERE slug = $1", slug)
        .fetch_optional(conn)
        .await
}

struct Locked {
    project_id: Uuid,
    slug: String,
    published_at: Option<OffsetDateTime>,
    version: i64,
}

/// The current state of the portal `id`, locked until the end of the
/// transaction.
async fn lock(conn: &mut PgConnection, id: Uuid) -> Result<Option<Locked>, sqlx::Error> {
    sqlx::query_as!(
        Locked,
        "SELECT project_id, slug, published_at, version FROM portal WHERE id = $1 FOR UPDATE",
        id
    )
    .fetch_optional(conn)
    .await
}

fn map_unique_violation<T>(result: Result<T, sqlx::Error>) -> WriteResult<T> {
    match result {
        Ok(value) => Ok(Ok(value)),
        Err(sqlx::Error::Database(err)) if err.constraint() == Some(SLUG_UNIQUE) => {
            Ok(Err(WriteConflict::SlugTaken))
        }
        Err(err) => Err(err),
    }
}
