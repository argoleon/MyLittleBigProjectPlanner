//! SQL of dashboards, their gadgets (L14-US01) and their shares
//! (L14-US04). Row-level security scopes every query to the current
//! tenant; what a member sees of it is decided here: their own dashboards,
//! and those shared with them, with the members, groups and teams they are
//! in, or with the whole organization.
//!
//! Every change to a dashboard or to one of its gadgets bumps the
//! dashboard's version, checked against the version the writer read: the
//! row lock this takes also serializes concurrent writes to one dashboard.

use std::collections::BTreeMap;

use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::events::{Signal, Topic};
use crate::notifications::{PUBLISH_JOB, PublishJob};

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
    /// The strongest role the reader's shares give (`viewer`, `editor`);
    /// `None`: none (their own dashboard).
    pub role: Option<String>,
    /// Whether it is shared with anyone.
    pub shared: bool,
}

/// A share of a dashboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Share {
    pub id: Uuid,
    /// `member`, `group`, `team` or `organization`.
    pub target: String,
    /// The member's account, the group or the team; `None`: the organization.
    pub target_id: Option<Uuid>,
    /// `viewer` or `editor`.
    pub role: String,
    /// The member's name (their pseudonym once erased), or the group's.
    pub name: Option<String>,
    /// The team's name, per language.
    pub team_name: Option<BTreeMap<String, String>>,
}

/// Someone to share a dashboard with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: Uuid,
    pub name: String,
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
        WITH theirs AS (
            SELECT s.dashboard_id,
                   CASE WHEN bool_or(s.role = 'editor') THEN 'editor' ELSE 'viewer' END AS role
            FROM dashboard_share s
            WHERE ($2::uuid IS NULL OR s.dashboard_id = $2)
              AND (s.target = 'organization'
                   OR s.account_id = $1
                   OR s.group_id IN (SELECT gm.group_id FROM group_member gm WHERE gm.account_id = $1)
                   OR s.team_id IN (
                       SELECT tm.team_id FROM team_member tm
                       JOIN resource r ON r.id = tm.resource_id
                       WHERE r.account_id = $1 AND r.active))
            GROUP BY s.dashboard_id
        )
        SELECT d.id, d.name, d.owner_id, app_member_name(d.owner_id) AS owner_name, d.version, d.created_at,
               t.role AS "role?",
               EXISTS (SELECT 1 FROM dashboard_share x WHERE x.dashboard_id = d.id) AS "shared!"
        FROM dashboard d
        LEFT JOIN theirs t ON t.dashboard_id = d.id
        WHERE ($2::uuid IS NULL OR d.id = $2) AND (d.owner_id = $1 OR t.dashboard_id IS NOT NULL)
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

/// How many dashboards `owner` has, shared or not.
pub async fn count_owned(conn: &mut PgConnection, owner: Uuid) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM dashboard WHERE owner_id = $1"#,
        owner
    )
    .fetch_one(conn)
    .await
}

/// The shares of the dashboard `id`: the organization first, then teams,
/// groups and members, each in the order they were shared.
pub async fn shares(conn: &mut PgConnection, id: Uuid) -> Result<Vec<Share>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT s.id, s.target, COALESCE(s.account_id, s.group_id, s.team_id) AS target_id, s.role,
               CASE s.target WHEN 'member' THEN app_member_name(s.account_id) WHEN 'group' THEN g.name END AS name,
               tm.name AS "team_name?: Json<BTreeMap<String, String>>"
        FROM dashboard_share s
        LEFT JOIN "group" g ON g.id = s.group_id
        LEFT JOIN team tm ON tm.id = s.team_id
        WHERE s.dashboard_id = $1
        ORDER BY CASE s.target WHEN 'organization' THEN 0 WHEN 'team' THEN 1 WHEN 'group' THEN 2 ELSE 3 END,
                 s.created_at, s.id
        "#,
        id
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Share {
            id: row.id,
            target: row.target,
            target_id: row.target_id,
            role: row.role,
            name: row.name,
            team_name: row.team_name.map(|Json(names)| names),
        })
        .collect())
}

/// How many shares the dashboard `id` has.
pub async fn count_shares(conn: &mut PgConnection, id: Uuid) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM dashboard_share WHERE dashboard_id = $1"#,
        id
    )
    .fetch_one(conn)
    .await
}

/// Whether `target` (`member`, `group`, `team`) `id` exists in the tenant: an
/// active member, a group, a team.
pub async fn target_exists(conn: &mut PgConnection, target: &str, id: Uuid) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"
        SELECT CASE $1::text
            WHEN 'member' THEN EXISTS (SELECT 1 FROM membership WHERE account_id = $2 AND status = 'active')
            WHEN 'group' THEN EXISTS (SELECT 1 FROM "group" WHERE id = $2)
            WHEN 'team' THEN EXISTS (SELECT 1 FROM team WHERE id = $2)
            ELSE false
        END AS "exists!"
        "#,
        target,
        id
    )
    .fetch_one(conn)
    .await
}

/// Up to `limit` active members, then up to `limit` groups, whose name
/// holds `search` (all if `None`), each by name. Teams, with names per
/// language, come from `crate::teams::list`.
pub async fn candidates(
    conn: &mut PgConnection,
    search: Option<&str>,
    limit: usize,
) -> Result<(Vec<Candidate>, Vec<Candidate>), sqlx::Error> {
    let pattern = search.map(crate::invitations::like_pattern);
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let members = sqlx::query_as!(
        Candidate,
        r#"
        SELECT a.id, a.display_name AS name
        FROM membership m
        JOIN account a ON a.id = m.account_id
        WHERE m.status = 'active' AND ($1::text IS NULL OR lower(a.display_name) LIKE $1)
        ORDER BY lower(a.display_name), a.id
        LIMIT $2
        "#,
        pattern,
        limit
    )
    .fetch_all(&mut *conn)
    .await?;
    let groups = sqlx::query_as!(
        Candidate,
        r#"
        SELECT id, name FROM "group"
        WHERE $1::text IS NULL OR lower(name) LIKE $1
        ORDER BY lower(name), id
        LIMIT $2
        "#,
        pattern,
        limit
    )
    .fetch_all(conn)
    .await?;
    Ok((members, groups))
}

/// Shares the dashboard `id` with `target` (`member`, `group`, `team`,
/// with its id; `organization` without) as `role`: `false` when it already
/// is (its role stays).
#[allow(clippy::too_many_arguments)]
pub async fn add_share(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    share: Uuid,
    target: &str,
    target_id: Option<Uuid>,
    role: &str,
) -> WriteResult<bool> {
    if let Err(conflict) = bump(conn, id, expected_versions).await? {
        return Ok(Err(conflict));
    }
    let only = |kind: &str| target_id.filter(|_| target == kind);
    let added = sqlx::query!(
        r#"
        INSERT INTO dashboard_share (id, tenant_id, dashboard_id, target, account_id, group_id, team_id, role)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, $7)
        ON CONFLICT (tenant_id, dashboard_id, target, account_id, group_id, team_id) DO NOTHING
        "#,
        share,
        id,
        target,
        only("member"),
        only("group"),
        only("team"),
        role
    )
    .execute(conn)
    .await?;
    Ok(Ok(added.rows_affected() == 1))
}

/// Gives the share `share` of the dashboard `id` the role `role`.
pub async fn update_share(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    share: Uuid,
    role: &str,
) -> WriteResult<()> {
    if let Err(conflict) = bump(conn, id, expected_versions).await? {
        return Ok(Err(conflict));
    }
    let updated = sqlx::query!(
        "UPDATE dashboard_share SET role = $3 WHERE id = $2 AND dashboard_id = $1",
        id,
        share,
        role
    )
    .execute(conn)
    .await?;
    Ok(if updated.rows_affected() == 1 {
        Ok(())
    } else {
        Err(WriteConflict::NotFound)
    })
}

/// Revokes the share `share` of the dashboard `id`.
pub async fn remove_share(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    share: Uuid,
) -> WriteResult<()> {
    if let Err(conflict) = bump(conn, id, expected_versions).await? {
        return Ok(Err(conflict));
    }
    let removed = sqlx::query!(
        "DELETE FROM dashboard_share WHERE id = $2 AND dashboard_id = $1",
        id,
        share
    )
    .execute(conn)
    .await?;
    Ok(if removed.rows_affected() == 1 {
        Ok(())
    } else {
        Err(WriteConflict::NotFound)
    })
}

/// Tells the browsers of the tenant, once committed, that the dashboard
/// `id` changed (`kind`: `dashboard.updated`, `dashboard.renamed`,
/// `dashboard.shared` or `dashboard.deleted`). The signal names it only:
/// each browser reads it again with its member's rights.
pub async fn signal(conn: &mut PgConnection, id: Uuid, kind: &str) -> Result<(), sqlx::Error> {
    let job = PublishJob {
        signals: vec![Signal {
            topic: Topic::Dashboard,
            kind: Some(kind.to_owned()),
            issue_id: None,
            issue_key: None,
            project_id: None,
            actor_id: None,
            recipients: Vec::new(),
            dashboard_id: Some(id),
            bulk_id: None,
            from: None,
            until: None,
        }],
    };
    let payload = serde_json::to_value(job).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
    crate::jobs::enqueue(conn, PUBLISH_JOB, &payload).await?;
    Ok(())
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

/// The dashboard `account` chose as their home page, whether or not they
/// still see it.
pub async fn home(conn: &mut PgConnection, account: Uuid) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar!(
        "SELECT dashboard_id FROM dashboard_home WHERE account_id = $1",
        account
    )
    .fetch_optional(conn)
    .await
}

/// Makes `dashboard` the home page of `account`; `None`: they have none.
pub async fn set_home(
    conn: &mut PgConnection,
    account: Uuid,
    dashboard: Option<Uuid>,
) -> Result<(), sqlx::Error> {
    let Some(dashboard) = dashboard else {
        sqlx::query!("DELETE FROM dashboard_home WHERE account_id = $1", account)
            .execute(conn)
            .await?;
        return Ok(());
    };
    sqlx::query!(
        r#"
        INSERT INTO dashboard_home (id, tenant_id, account_id, dashboard_id)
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

/// Deletes what `account` last viewed, their home page, the shares naming them and the
/// dashboards they own that are shared with no one: they leave the tenant,
/// or are erased. Their shared dashboards stay, shown under their former
/// name. Returns how many dashboards.
pub async fn delete_private_of(conn: &mut PgConnection, account: Uuid) -> Result<u64, sqlx::Error> {
    sqlx::query!("DELETE FROM dashboard_last_viewed WHERE account_id = $1", account)
        .execute(&mut *conn)
        .await?;
    set_home(conn, account, None).await?;
    sqlx::query!("DELETE FROM dashboard_share WHERE account_id = $1", account)
        .execute(&mut *conn)
        .await?;
    let deleted = sqlx::query!(
        r#"
        DELETE FROM dashboard d
        WHERE d.owner_id = $1
          AND NOT EXISTS (SELECT 1 FROM dashboard_share s WHERE s.dashboard_id = d.id)
        "#,
        account
    )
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
