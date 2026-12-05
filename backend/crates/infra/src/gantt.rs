//! SQL of the Gantt chart (specification §7, L12-US02) besides the search
//! that picks its tickets. Row-level security scopes every query to the
//! current tenant.

use sqlx::postgres::PgConnection;
use uuid::Uuid;

/// A child of a ticket and its status, for the ticket's progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Child {
    pub parent_id: Uuid,
    pub status_id: Uuid,
}

/// The children of the tickets `parents` (in their projects, as a parent
/// always is), with their status.
pub async fn children_of(conn: &mut PgConnection, parents: &[Uuid]) -> Result<Vec<Child>, sqlx::Error> {
    sqlx::query_as!(
        Child,
        r#"SELECT parent_id AS "parent_id!", status_id FROM issue WHERE parent_id = ANY($1)"#,
        parents
    )
    .fetch_all(conn)
    .await
}

/// How many assignments each of the tickets `ids` has (those with none
/// left out), for the Gantt to tell which moves may take them along.
pub async fn assignment_counts(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> Result<Vec<(Uuid, i64)>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"SELECT issue_id, count(*) AS "count!" FROM assignment WHERE issue_id = ANY($1) GROUP BY issue_id"#,
        ids
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.issue_id, r.count)).collect())
}
