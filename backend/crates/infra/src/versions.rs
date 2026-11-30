//! SQL of a project's versions and of the versions tickets are to be
//! delivered in (L09-US06). Row-level security scopes every query to the
//! current tenant; what a member sees and may change is decided by the
//! caller.

use sqlx::postgres::PgConnection;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

/// Name of the unique index on `(tenant_id, project_id, lower(name))`.
const NAME_UNIQUE: &str = "version_project_name_idx";

/// A version of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub id: Uuid,
    pub project_id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub release_date: Option<Date>,
    /// `unreleased`, `released` or `archived`.
    pub status: String,
    /// When it was released, kept while archived.
    pub released_at: Option<OffsetDateTime>,
    pub version: i64,
    pub created_at: OffsetDateTime,
}

/// A version as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VersionInput<'a> {
    pub name: &'a str,
    pub description: Option<&'a str>,
    pub release_date: Option<Date>,
}

/// Why a write did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteConflict {
    NotFound,
    VersionMismatch,
    /// The project has another version of this name (whatever its case).
    NameTaken,
}

pub type WriteResult<T> = Result<Result<T, WriteConflict>, sqlx::Error>;

/// The versions `ids`, or those of `project`: the unreleased and released
/// ones by release date (none last), then by creation, the archived ones
/// after them if asked for.
async fn select(
    conn: &mut PgConnection,
    ids: Option<&[Uuid]>,
    project: Option<Uuid>,
    with_archived: bool,
) -> Result<Vec<Version>, sqlx::Error> {
    sqlx::query_as!(
        Version,
        r#"
        SELECT id, project_id, name, description, release_date, status, released_at, version, created_at
        FROM version
        WHERE ($1::uuid[] IS NULL OR id = ANY($1))
          AND ($2::uuid IS NULL OR project_id = $2)
          AND ($3 OR status <> 'archived')
        ORDER BY (status = 'archived'), release_date NULLS LAST, created_at, id
        "#,
        ids,
        project,
        with_archived
    )
    .fetch_all(conn)
    .await
}

/// The versions of `project`, the archived ones too if `with_archived`.
pub async fn of_project(
    conn: &mut PgConnection,
    project: Uuid,
    with_archived: bool,
) -> Result<Vec<Version>, sqlx::Error> {
    select(conn, None, Some(project), with_archived).await
}

/// The versions `ids` there are, archived or not.
pub async fn find_many(conn: &mut PgConnection, ids: &[Uuid]) -> Result<Vec<Version>, sqlx::Error> {
    select(conn, Some(ids), None, true).await
}

/// The version `id`.
pub async fn find(conn: &mut PgConnection, id: Uuid) -> Result<Option<Version>, sqlx::Error> {
    Ok(find_many(conn, &[id]).await?.pop())
}

fn map_unique_violation<T>(result: Result<T, sqlx::Error>) -> WriteResult<T> {
    match result {
        Ok(value) => Ok(Ok(value)),
        Err(sqlx::Error::Database(err)) if err.constraint() == Some(NAME_UNIQUE) => {
            Ok(Err(WriteConflict::NameTaken))
        }
        Err(err) => Err(err),
    }
}

async fn missing_or_stale(conn: &mut PgConnection, id: Uuid) -> Result<WriteConflict, sqlx::Error> {
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM version WHERE id = $1) AS "exists!""#,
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

/// The outcome of an update by id: the version, or why not.
async fn reread(conn: &mut PgConnection, id: Uuid, updated: Option<Uuid>) -> WriteResult<Version> {
    if updated.is_none() {
        return Ok(Err(missing_or_stale(conn, id).await?));
    }
    Ok(find(conn, id).await?.ok_or(WriteConflict::NotFound))
}

/// Creates the version `id` of `project`, unreleased.
pub async fn insert(
    conn: &mut PgConnection,
    id: Uuid,
    project: Uuid,
    created_by: Uuid,
    input: &VersionInput<'_>,
) -> WriteResult<Version> {
    let inserted = sqlx::query!(
        r#"
        INSERT INTO version (id, tenant_id, project_id, name, description, release_date, created_by)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6)
        "#,
        id,
        project,
        input.name.trim(),
        input.description.map(str::trim).filter(|d| !d.is_empty()),
        input.release_date,
        created_by
    )
    .execute(&mut *conn)
    .await;
    if let Err(conflict) = map_unique_violation(inserted)? {
        return Ok(Err(conflict));
    }
    Ok(find(conn, id).await?.ok_or(WriteConflict::NotFound))
}

/// Changes the version `id`, if its version is expected: its name,
/// description and release date, and its status when given (archiving it
/// or bringing it back).
pub async fn update(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    input: &VersionInput<'_>,
    status: Option<&str>,
) -> WriteResult<Version> {
    let updated = sqlx::query_scalar!(
        r#"
        UPDATE version
        SET name = $3, description = $4, release_date = $5, status = coalesce($6, status), version = version + 1
        WHERE id = $1 AND ($2::bigint[] IS NULL OR version = ANY($2))
        RETURNING id
        "#,
        id,
        expected_versions,
        input.name.trim(),
        input.description.map(str::trim).filter(|d| !d.is_empty()),
        input.release_date,
        status
    )
    .fetch_optional(&mut *conn)
    .await;
    match map_unique_violation(updated)? {
        Ok(updated) => reread(conn, id, updated).await,
        Err(conflict) => Ok(Err(conflict)),
    }
}

/// Releases the unreleased version `id` on `release_date`, if its version
/// is expected.
pub async fn release(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    release_date: Date,
) -> WriteResult<Version> {
    let updated = sqlx::query_scalar!(
        r#"
        UPDATE version
        SET status = 'released', released_at = now(), release_date = $3, version = version + 1
        WHERE id = $1 AND status = 'unreleased' AND ($2::bigint[] IS NULL OR version = ANY($2))
        RETURNING id
        "#,
        id,
        expected_versions,
        release_date
    )
    .fetch_optional(&mut *conn)
    .await?;
    reread(conn, id, updated).await
}

/// Brings the released version `id` back to unreleased, if its version is
/// expected; its release date stays, as planned.
pub async fn unrelease(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
) -> WriteResult<Version> {
    let updated = sqlx::query_scalar!(
        r#"
        UPDATE version
        SET status = 'unreleased', released_at = NULL, version = version + 1
        WHERE id = $1 AND status = 'released' AND ($2::bigint[] IS NULL OR version = ANY($2))
        RETURNING id
        "#,
        id,
        expected_versions
    )
    .fetch_optional(&mut *conn)
    .await?;
    reread(conn, id, updated).await
}

/// Deletes the version `id`, if its version is expected: the tickets no
/// longer have it.
pub async fn delete(conn: &mut PgConnection, id: Uuid, expected_versions: Option<&[i64]>) -> WriteResult<()> {
    let deleted = sqlx::query!(
        "DELETE FROM version WHERE id = $1 AND ($2::bigint[] IS NULL OR version = ANY($2))",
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

/// A ticket to be delivered in a version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionTicket {
    pub version_id: Uuid,
    pub issue_id: Uuid,
    pub project_id: Uuid,
    pub key: String,
    pub key_number: i32,
    pub summary: String,
    pub type_id: Uuid,
    pub status_id: Uuid,
}

/// The tickets of the versions `versions`, by key number.
pub async fn tickets_of(
    conn: &mut PgConnection,
    versions: &[Uuid],
) -> Result<Vec<VersionTicket>, sqlx::Error> {
    sqlx::query_as!(
        VersionTicket,
        r#"
        SELECT fv.version_id, i.id AS issue_id, i.project_id, i.key, i.key_number, i.summary, i.type_id, i.status_id
        FROM issue_fix_version fv JOIN issue i ON i.id = fv.issue_id
        WHERE fv.version_id = ANY($1)
        ORDER BY i.key_number, i.id
        "#,
        versions
    )
    .fetch_all(conn)
    .await
}

/// A version a ticket is to be delivered in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixVersion {
    pub issue_id: Uuid,
    pub version_id: Uuid,
    pub name: String,
    pub status: String,
    pub release_date: Option<Date>,
}

/// The fix versions of the tickets `issues`, in the order of the project's
/// versions.
pub async fn fix_versions_of(
    conn: &mut PgConnection,
    issues: &[Uuid],
) -> Result<Vec<FixVersion>, sqlx::Error> {
    sqlx::query_as!(
        FixVersion,
        r#"
        SELECT fv.issue_id, v.id AS version_id, v.name, v.status, v.release_date
        FROM issue_fix_version fv JOIN version v ON v.id = fv.version_id
        WHERE fv.issue_id = ANY($1)
        ORDER BY fv.issue_id, (v.status = 'archived'), v.release_date NULLS LAST, v.created_at, v.id
        "#,
        issues
    )
    .fetch_all(conn)
    .await
}

/// Sets the fix versions of the ticket `issue` to `versions` exactly.
pub async fn set_fix_versions(
    conn: &mut PgConnection,
    issue: Uuid,
    versions: &[Uuid],
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "DELETE FROM issue_fix_version WHERE issue_id = $1 AND NOT version_id = ANY($2)",
        issue,
        versions
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        r#"
        INSERT INTO issue_fix_version (tenant_id, issue_id, version_id)
        SELECT app_current_tenant(), $1, v FROM unnest($2::uuid[]) AS v
        ON CONFLICT DO NOTHING
        "#,
        issue,
        versions
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Moves the tickets `issues` from the version `from` to `to`: they keep
/// their other versions.
pub async fn move_tickets(
    conn: &mut PgConnection,
    issues: &[Uuid],
    from: Uuid,
    to: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        INSERT INTO issue_fix_version (tenant_id, issue_id, version_id)
        SELECT app_current_tenant(), i, $3 FROM unnest($1::uuid[]) AS i
        WHERE EXISTS (SELECT 1 FROM issue_fix_version fv WHERE fv.issue_id = i AND fv.version_id = $2)
        ON CONFLICT DO NOTHING
        "#,
        issues,
        from,
        to
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "DELETE FROM issue_fix_version WHERE issue_id = ANY($1) AND version_id = $2",
        issues,
        from
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Removes from the tickets `issues`, now in `project`, the versions of
/// other projects: those of the project they left. The names removed, by
/// ticket.
pub async fn drop_foreign(
    conn: &mut PgConnection,
    issues: &[Uuid],
    project: Uuid,
) -> Result<Vec<(Uuid, String)>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        DELETE FROM issue_fix_version fv USING version v
        WHERE v.id = fv.version_id AND fv.issue_id = ANY($1) AND v.project_id <> $2
        RETURNING fv.issue_id, v.name
        "#,
        issues,
        project
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.issue_id, r.name)).collect())
}
