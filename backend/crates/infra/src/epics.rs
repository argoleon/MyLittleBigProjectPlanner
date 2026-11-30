//! SQL of the progress of epics (L09-US07): the tickets under them.
//! Row-level security scopes every query to the current tenant; which
//! projects the member sees is the caller's.

use sqlx::postgres::PgConnection;
use uuid::Uuid;

/// A ticket under an epic.
#[derive(Debug, Clone, PartialEq)]
pub struct Descendant {
    pub epic_id: Uuid,
    pub issue_id: Uuid,
    pub project_id: Uuid,
    pub type_id: Uuid,
    pub status_id: Uuid,
    /// Its custom field values, by field id.
    pub fields: serde_json::Value,
}

/// Every ticket under each of `epics`, at any depth (8 levels at most),
/// among the projects `visible` (`None`: all). A ticket out of sight still
/// leads to those under it that are in sight.
pub async fn descendants(
    conn: &mut PgConnection,
    epics: &[Uuid],
    visible: Option<&[Uuid]>,
) -> Result<Vec<Descendant>, sqlx::Error> {
    sqlx::query_as!(
        Descendant,
        r#"
        WITH RECURSIVE down AS (
            SELECT i.parent_id AS epic_id, i.id, i.project_id, i.type_id, i.status_id, i.fields, 1 AS depth
            FROM issue i
            WHERE i.parent_id = ANY($1)
            UNION ALL
            SELECT down.epic_id, i.id, i.project_id, i.type_id, i.status_id, i.fields, down.depth + 1
            FROM down JOIN issue i ON i.parent_id = down.id
            WHERE down.depth < 8
        )
        SELECT epic_id AS "epic_id!", id AS "issue_id!", project_id AS "project_id!", type_id AS "type_id!",
               status_id AS "status_id!", fields AS "fields!"
        FROM down
        WHERE $2::uuid[] IS NULL OR project_id = ANY($2)
        ORDER BY epic_id, id
        "#,
        epics,
        visible
    )
    .fetch_all(conn)
    .await
}
