//! SQL of links between tickets (L05-US03). Row-level security scopes every
//! query to the current tenant.

use domain::links::{Link, LinkType};
use sqlx::postgres::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

/// A link as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredLink {
    pub id: Uuid,
    pub source_id: Uuid,
    pub target_id: Uuid,
    pub link_type: LinkType,
    /// The lag of a dependency ("blocks", "depends on"), in working days.
    pub lag_days: i32,
    pub created_at: OffsetDateTime,
}

impl StoredLink {
    pub fn domain(&self) -> Link {
        Link {
            source: self.source_id.as_u128(),
            target: self.target_id.as_u128(),
            link_type: self.link_type,
        }
    }

    /// The other ticket, seen from `issue`.
    pub fn other(&self, issue: Uuid) -> Uuid {
        if self.source_id == issue {
            self.target_id
        } else {
            self.source_id
        }
    }
}

struct Row {
    id: Uuid,
    source_id: Uuid,
    target_id: Uuid,
    link_type: String,
    lag_days: i32,
    created_at: OffsetDateTime,
}

impl Row {
    fn stored(self) -> Option<StoredLink> {
        Some(StoredLink {
            id: self.id,
            source_id: self.source_id,
            target_id: self.target_id,
            link_type: LinkType::parse(&self.link_type)?,
            lag_days: self.lag_days,
            created_at: self.created_at,
        })
    }
}

/// The links of the ticket `issue`, from either side, oldest first.
pub async fn of_issue(conn: &mut PgConnection, issue: Uuid) -> Result<Vec<StoredLink>, sqlx::Error> {
    let rows = sqlx::query_as!(
        Row,
        r#"
        SELECT id, source_id, target_id, link_type, lag_days, created_at FROM issue_link
        WHERE source_id = $1 OR target_id = $1
        ORDER BY created_at, id
        "#,
        issue
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().filter_map(Row::stored).collect())
}

/// The links of the kinds `kinds` between two of the tickets `issues`,
/// oldest first (the Gantt's dependencies, L12-US02).
pub async fn among(
    conn: &mut PgConnection,
    issues: &[Uuid],
    kinds: &[LinkType],
) -> Result<Vec<StoredLink>, sqlx::Error> {
    let kinds: Vec<&str> = kinds.iter().map(|k| k.as_str()).collect();
    let rows = sqlx::query_as!(
        Row,
        r#"
        SELECT id, source_id, target_id, link_type, lag_days, created_at FROM issue_link
        WHERE source_id = ANY($1) AND target_id = ANY($1) AND link_type = ANY($2)
        ORDER BY created_at, id
        "#,
        issues,
        &kinds as &[&str]
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().filter_map(Row::stored).collect())
}

/// The link `id`.
pub async fn find(conn: &mut PgConnection, id: Uuid) -> Result<Option<StoredLink>, sqlx::Error> {
    let row = sqlx::query_as!(
        Row,
        "SELECT id, source_id, target_id, link_type, lag_days, created_at FROM issue_link WHERE id = $1",
        id
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.and_then(Row::stored))
}

/// The link already joins the two tickets this way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exists;

/// Stores `link` with `lag_days` (0 but for a dependency); [`Exists`] if
/// the two tickets already have it (a concurrent request may have stored
/// it first).
pub async fn insert(
    conn: &mut PgConnection,
    id: Uuid,
    link: &Link,
    lag_days: i32,
    created_by: Uuid,
) -> Result<Result<StoredLink, Exists>, sqlx::Error> {
    let result = sqlx::query_as!(
        Row,
        r#"
        INSERT INTO issue_link (id, tenant_id, source_id, target_id, link_type, lag_days, created_by)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6)
        RETURNING id, source_id, target_id, link_type, lag_days, created_at
        "#,
        id,
        Uuid::from_u128(link.source),
        Uuid::from_u128(link.target),
        link.link_type.as_str(),
        lag_days,
        created_by
    )
    .fetch_one(conn)
    .await;
    match result {
        Ok(row) => Ok(row.stored().ok_or(Exists)),
        Err(sqlx::Error::Database(err))
            if err
                .constraint()
                .is_some_and(|c| ["issue_link_unique", "issue_link_relates_once"].contains(&c)) =>
        {
            Ok(Err(Exists))
        }
        Err(err) => Err(err),
    }
}

/// Deletes the link `id`; whether it existed.
pub async fn delete(conn: &mut PgConnection, id: Uuid) -> Result<bool, sqlx::Error> {
    let deleted = sqlx::query!("DELETE FROM issue_link WHERE id = $1", id)
        .execute(conn)
        .await?;
    Ok(deleted.rows_affected() == 1)
}

/// Changes the lag of the dependency `id`; the link as changed, if it exists.
pub async fn set_lag(
    conn: &mut PgConnection,
    id: Uuid,
    lag_days: i32,
) -> Result<Option<StoredLink>, sqlx::Error> {
    let row = sqlx::query_as!(
        Row,
        r#"
        UPDATE issue_link SET lag_days = $2, updated_at = now() WHERE id = $1
        RETURNING id, source_id, target_id, link_type, lag_days, created_at
        "#,
        id,
        lag_days
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.and_then(Row::stored))
}

/// Serializes the checks of new dependencies of the tenant until the
/// transaction ends: two created at once never close a cycle together.
pub async fn lock_dependencies(conn: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended('issue_dependency ' || app_current_tenant()::text, 0))"
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// The finish-to-start dependencies (predecessor, successor) reachable
/// from the ticket `from`, following "blocks" and "depends on" links of
/// the tenant forward: what a new dependency to `from` may close a cycle
/// with.
pub async fn dependencies_from(
    conn: &mut PgConnection,
    from: Uuid,
) -> Result<Vec<(Uuid, Uuid)>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        WITH RECURSIVE edge AS (
            SELECT CASE WHEN link_type = 'blocks' THEN source_id ELSE target_id END AS predecessor,
                   CASE WHEN link_type = 'blocks' THEN target_id ELSE source_id END AS successor
            FROM issue_link
            WHERE link_type IN ('blocks', 'depends_on')
        ),
        reached (id) AS (
            SELECT $1::uuid
            UNION
            SELECT edge.successor FROM edge JOIN reached ON edge.predecessor = reached.id
        )
        SELECT edge.predecessor AS "predecessor!", edge.successor AS "successor!"
        FROM edge JOIN reached ON edge.predecessor = reached.id
        "#,
        from
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.predecessor, r.successor)).collect())
}
