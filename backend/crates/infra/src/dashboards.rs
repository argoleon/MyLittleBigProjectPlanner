//! SQL of dashboards and their gadgets (L14-US01). Row-level security
//! scopes every query to the current tenant; what a member sees of it is
//! decided here: their own dashboards (shares come with L14-US04).
//!
//! Every change to a dashboard or to one of its gadgets bumps the
//! dashboard's version, checked against the version the writer read: the
//! row lock this takes also serializes concurrent writes to one dashboard.

use sqlx::postgres::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

/// A dashboard, as the selector lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DashboardSummary {
    pub id: Uuid,
    pub name: String,
    /// `None`: the account no longer exists.
    pub owner_id: Option<Uuid>,
    /// Their name, or their pseudonym once erased.
    pub owner_name: Option<String>,
    pub version: i64,
    pub created_at: OffsetDateTime,
}

/// A gadget, in its dashboard's order.
#[derive(Debug, Clone, PartialEq)]
pub struct Gadget {
    pub id: Uuid,
    pub kind: String,
    pub title: Option<String>,
    pub width: i16,
    pub height: i16,
    pub settings: serde_json::Value,
}

/// A dashboard with its gadgets.
#[derive(Debug, Clone, PartialEq)]
pub struct Dashboard {
    pub summary: DashboardSummary,
    pub gadgets: Vec<Gadget>,
}

/// A gadget as written.
#[derive(Debug, Clone, PartialEq)]
pub struct GadgetInput<'a> {
    pub kind: &'a str,
    /// `None`: the kind's own title.
    pub title: Option<&'a str>,
    pub width: i16,
    pub height: i16,
    pub settings: &'a serde_json::Value,
}

/// One gadget of a new layout, in its new place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub gadget: Uuid,
    pub width: i16,
    pub height: i16,
}

/// Why a write did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteConflict {
    NotFound,
    VersionMismatch,
}

pub type WriteResult<T> = Result<Result<T, WriteConflict>, sqlx::Error>;

/// The dashboards `reader` sees, by name; `only` restricts them to one id.
async fn visible(
    conn: &mut PgConnection,
    reader: Uuid,
    only: Option<Uuid>,
) -> Result<Vec<DashboardSummary>, sqlx::Error> {
    sqlx::query_as!(
        DashboardSummary,
        r#"
        SELECT d.id, d.name, d.owner_id, app_member_name(d.owner_id) AS owner_name, d.version, d.created_at
        FROM dashboard d
        WHERE ($2::uuid IS NULL OR d.id = $2) AND d.owner_id = $1
        ORDER BY lower(d.name), d.id
        "#,
        reader,
        only
    )
    .fetch_all(conn)
    .await
}

/// The dashboards `reader` sees, by name.
pub async fn list(conn: &mut PgConnection, reader: Uuid) -> Result<Vec<DashboardSummary>, sqlx::Error> {
    visible(conn, reader, None).await
}

/// The dashboard `id` with its gadgets, if `reader` sees it.
pub async fn find(conn: &mut PgConnection, reader: Uuid, id: Uuid) -> Result<Option<Dashboard>, sqlx::Error> {
    let Some(summary) = visible(conn, reader, Some(id)).await?.pop() else {
        return Ok(None);
    };
    let gadgets = sqlx::query_as!(
        Gadget,
        r#"
        SELECT id, kind, title, width, height, settings
        FROM gadget WHERE dashboard_id = $1
        ORDER BY position
        "#,
        id
    )
    .fetch_all(conn)
    .await?;
    Ok(Some(Dashboard { summary, gadgets }))
}

/// How many dashboards `owner` has.
pub async fn count_owned(conn: &mut PgConnection, owner: Uuid) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM dashboard WHERE owner_id = $1"#,
        owner
    )
    .fetch_one(conn)
    .await
}

/// Creates an empty dashboard of `owner`.
pub async fn insert(conn: &mut PgConnection, id: Uuid, owner: Uuid, name: &str) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO dashboard (id, tenant_id, owner_id, name) VALUES ($1, app_current_tenant(), $2, $3)",
        id,
        owner,
        name.trim()
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Bumps the version of the dashboard `id` if it is one of
/// `expected_versions` (`None`: any), locking its row until commit.
async fn bump(conn: &mut PgConnection, id: Uuid, expected_versions: Option<&[i64]>) -> WriteResult<()> {
    let bumped = sqlx::query_scalar!(
        r#"
        UPDATE dashboard SET version = version + 1
        WHERE id = $1 AND ($2::bigint[] IS NULL OR version = ANY($2))
        RETURNING version
        "#,
        id,
        expected_versions
    )
    .fetch_optional(&mut *conn)
    .await?;
    if bumped.is_some() {
        Ok(Ok(()))
    } else {
        Ok(Err(missing_or_stale(conn, id).await?))
    }
}

/// Renames the dashboard `id` and lays its gadgets out in the order of
/// `layout` (every gadget of it, checked by the caller).
pub async fn update(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    name: &str,
    layout: &[Placement],
) -> WriteResult<()> {
    if let Err(conflict) = bump(conn, id, expected_versions).await? {
        return Ok(Err(conflict));
    }
    sqlx::query!("UPDATE dashboard SET name = $2 WHERE id = $1", id, name.trim())
        .execute(&mut *conn)
        .await?;
    let gadgets: Vec<Uuid> = layout.iter().map(|p| p.gadget).collect();
    let widths: Vec<i16> = layout.iter().map(|p| p.width).collect();
    let heights: Vec<i16> = layout.iter().map(|p| p.height).collect();
    // Positions are unique at commit only: they may be swapped here.
    sqlx::query!(
        r#"
        UPDATE gadget g
        SET position = l.position - 1, width = l.width, height = l.height
        FROM unnest($2::uuid[], $3::smallint[], $4::smallint[]) WITH ORDINALITY AS l(id, width, height, position)
        WHERE g.dashboard_id = $1 AND g.id = l.id
          AND (g.position, g.width, g.height) IS DISTINCT FROM (l.position - 1, l.width, l.height)
        "#,
        id,
        &gadgets,
        &widths,
        &heights
    )
    .execute(conn)
    .await?;
    Ok(Ok(()))
}

/// Adds a gadget at the end of the dashboard `id`.
pub async fn add_gadget(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    gadget: Uuid,
    input: &GadgetInput<'_>,
) -> WriteResult<()> {
    if let Err(conflict) = bump(conn, id, expected_versions).await? {
        return Ok(Err(conflict));
    }
    sqlx::query!(
        r#"
        INSERT INTO gadget (id, tenant_id, dashboard_id, kind, title, position, width, height, settings)
        VALUES ($1, app_current_tenant(), $2, $3, $4,
                (SELECT count(*) FROM gadget WHERE dashboard_id = $2), $5, $6, $7)
        "#,
        gadget,
        id,
        input.kind,
        input.title.map(str::trim).filter(|t| !t.is_empty()),
        input.width,
        input.height,
        input.settings
    )
    .execute(conn)
    .await?;
    Ok(Ok(()))
}

/// Changes the gadget `gadget` of the dashboard `id` (its kind stays).
pub async fn update_gadget(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    gadget: Uuid,
    input: &GadgetInput<'_>,
) -> WriteResult<()> {
    if let Err(conflict) = bump(conn, id, expected_versions).await? {
        return Ok(Err(conflict));
    }
    let updated = sqlx::query!(
        r#"
        UPDATE gadget SET title = $3, width = $4, height = $5, settings = $6
        WHERE id = $2 AND dashboard_id = $1
        "#,
        id,
        gadget,
        input.title.map(str::trim).filter(|t| !t.is_empty()),
        input.width,
        input.height,
        input.settings
    )
    .execute(conn)
    .await?;
    Ok(if updated.rows_affected() == 1 {
        Ok(())
    } else {
        Err(WriteConflict::NotFound)
    })
}

/// Removes the gadget `gadget` of the dashboard `id`; those after it move
/// up one place.
pub async fn remove_gadget(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    gadget: Uuid,
) -> WriteResult<()> {
    if let Err(conflict) = bump(conn, id, expected_versions).await? {
        return Ok(Err(conflict));
    }
    let removed = sqlx::query_scalar!(
        "DELETE FROM gadget WHERE id = $2 AND dashboard_id = $1 RETURNING position",
        id,
        gadget
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(position) = removed else {
        return Ok(Err(WriteConflict::NotFound));
    };
    sqlx::query!(
        "UPDATE gadget SET position = position - 1 WHERE dashboard_id = $1 AND position > $2",
        id,
        position
    )
    .execute(conn)
    .await?;
    Ok(Ok(()))
}

/// Deletes the dashboard `id` and its gadgets, if its version is expected.
pub async fn delete(conn: &mut PgConnection, id: Uuid, expected_versions: Option<&[i64]>) -> WriteResult<()> {
    let deleted = sqlx::query!(
        "DELETE FROM dashboard WHERE id = $1 AND ($2::bigint[] IS NULL OR version = ANY($2))",
        id,
        expected_versions
    )
    .execute(&mut *conn)
    .await?;
    if deleted.rows_affected() == 1 {
        Ok(Ok(()))
    } else {
        Ok(Err(missing_or_stale(conn, id).await?))
    }
}

/// The dashboard `account` viewed last, whether or not they still see it.
pub async fn last_viewed(conn: &mut PgConnection, account: Uuid) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar!(
        "SELECT dashboard_id FROM dashboard_last_viewed WHERE account_id = $1",
        account
    )
    .fetch_optional(conn)
    .await
}

/// Records that `account` viewed the dashboard `dashboard` last.
pub async fn set_last_viewed(
    conn: &mut PgConnection,
    account: Uuid,
    dashboard: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        INSERT INTO dashboard_last_viewed (id, tenant_id, account_id, dashboard_id)
        VALUES ($1, app_current_tenant(), $2, $3)
        ON CONFLICT (tenant_id, account_id) DO UPDATE SET dashboard_id = EXCLUDED.dashboard_id
        "#,
        crate::id::new_id(),
        account,
        dashboard
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Deletes the dashboards of `account` and what they last viewed: they
/// leave the tenant, or are erased. Returns how many dashboards.
pub async fn delete_private_of(conn: &mut PgConnection, account: Uuid) -> Result<u64, sqlx::Error> {
    sqlx::query!("DELETE FROM dashboard_last_viewed WHERE account_id = $1", account)
        .execute(&mut *conn)
        .await?;
    let deleted = sqlx::query!("DELETE FROM dashboard WHERE owner_id = $1", account)
        .execute(conn)
        .await?;
    Ok(deleted.rows_affected())
}

async fn missing_or_stale(conn: &mut PgConnection, id: Uuid) -> Result<WriteConflict, sqlx::Error> {
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM dashboard WHERE id = $1) AS "exists!""#,
        id
    )
    .fetch_one(conn)
    .await?;
    Ok(if exists {
        WriteConflict::VersionMismatch
    } else {
        WriteConflict::NotFound
    })
}
