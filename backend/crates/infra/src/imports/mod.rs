//! Imports of projects from another tool (specification §21, P01): the
//! connections to sources, the imports and the tickets they read.
//! Row-level security scopes every query to the current tenant.
//!
//! - [`source`], [`jira`], [`adf`]: reading a source into the neutral model
//!   of `domain::import`;
//! - [`docs`]: what is stored as JSON;
//! - [`content`]: the comments, time and files of the tickets;
//! - [`plan`]: what the tickets become, and their creation;
//! - [`update`]: what an import run again does of those already here;
//! - here, the rows. The worker runs the imports (`worker::imports`).

pub mod adf;
pub mod content;
pub mod docs;
pub mod jira;
mod markdown;
pub mod openproject;
pub mod plan;
pub mod source;
pub mod update;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use domain::import::{Catalog, ConflictRule, State};
use sha2::{Digest, Sha256};
use sqlx::postgres::{PgConnection, PgPool};
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use docs::{CatalogDoc, MappingDoc, ReportDoc, TicketDoc};
use source::{Page, SourceProject};

/// Runs of an import in one state before it waits for an admin.
pub const MAX_ATTEMPTS: i32 = 5;
/// Days an unfinished import is kept untouched.
pub const KEPT_DAYS: i32 = 30;

// --- Connections -----------------------------------------------------------

/// A connection to a source, its token encrypted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    pub id: Uuid,
    pub system: String,
    pub name: String,
    pub site: String,
    pub login: String,
    pub secret_ciphertext: Vec<u8>,
    pub secret_nonce: Vec<u8>,
    pub created_at: OffsetDateTime,
    pub version: i64,
}

/// What an admin sets on a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectionFields<'a> {
    pub name: &'a str,
    pub site: &'a str,
    pub login: &'a str,
}

/// An encrypted token and its nonce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Encrypted<'a> {
    pub ciphertext: &'a [u8],
    pub nonce: &'a [u8],
}

/// Why a write did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteConflict {
    NotFound,
    VersionMismatch,
    /// The import is in a state that does not allow it.
    WrongState,
}

pub type WriteResult<T> = Result<Result<T, WriteConflict>, sqlx::Error>;

/// The connections of the tenant, oldest first: it has few.
pub async fn connections(conn: &mut PgConnection) -> Result<Vec<Connection>, sqlx::Error> {
    sqlx::query_as!(
        Connection,
        r#"
        SELECT id, system, name, site, login, secret_ciphertext, secret_nonce, created_at, version
        FROM import_connection ORDER BY created_at, id
        "#
    )
    .fetch_all(conn)
    .await
}

pub async fn connection(conn: &mut PgConnection, id: Uuid) -> Result<Option<Connection>, sqlx::Error> {
    sqlx::query_as!(
        Connection,
        r#"
        SELECT id, system, name, site, login, secret_ciphertext, secret_nonce, created_at, version
        FROM import_connection WHERE id = $1
        "#,
        id
    )
    .fetch_optional(conn)
    .await
}

pub async fn create_connection(
    conn: &mut PgConnection,
    id: Uuid,
    system: source::System,
    fields: &ConnectionFields<'_>,
    secret: Encrypted<'_>,
) -> Result<Connection, sqlx::Error> {
    sqlx::query_as!(
        Connection,
        r#"
        INSERT INTO import_connection (id, tenant_id, system, name, site, login, secret_ciphertext, secret_nonce)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, $7)
        RETURNING id, system, name, site, login, secret_ciphertext, secret_nonce, created_at, version
        "#,
        id,
        system.as_str(),
        fields.name,
        fields.site,
        fields.login,
        secret.ciphertext,
        secret.nonce
    )
    .fetch_one(conn)
    .await
}

/// Changes the connection if its version is one of `expected_versions`
/// (`None`: any); without `secret`, it keeps its token.
pub async fn update_connection(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    fields: &ConnectionFields<'_>,
    secret: Option<Encrypted<'_>>,
) -> WriteResult<Connection> {
    let updated = sqlx::query_as!(
        Connection,
        r#"
        UPDATE import_connection
        SET name = $3, site = $4, login = $5, secret_ciphertext = coalesce($6, secret_ciphertext),
            secret_nonce = coalesce($7, secret_nonce), version = version + 1
        WHERE id = $1 AND ($2::bigint[] IS NULL OR version = ANY($2))
        RETURNING id, system, name, site, login, secret_ciphertext, secret_nonce, created_at, version
        "#,
        id,
        expected_versions,
        fields.name,
        fields.site,
        fields.login,
        secret.map(|s| s.ciphertext),
        secret.map(|s| s.nonce)
    )
    .fetch_optional(&mut *conn)
    .await?;
    match updated {
        Some(connection) => Ok(Ok(connection)),
        None => Ok(Err(connection_conflict(conn, id).await?)),
    }
}

pub async fn delete_connection(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
) -> WriteResult<()> {
    let deleted = sqlx::query!(
        "DELETE FROM import_connection WHERE id = $1 AND ($2::bigint[] IS NULL OR version = ANY($2))",
        id,
        expected_versions
    )
    .execute(&mut *conn)
    .await?;
    if deleted.rows_affected() == 1 {
        Ok(Ok(()))
    } else {
        Ok(Err(connection_conflict(conn, id).await?))
    }
}

async fn connection_conflict(conn: &mut PgConnection, id: Uuid) -> Result<WriteConflict, sqlx::Error> {
    Ok(if connection(conn, id).await?.is_some() {
        WriteConflict::VersionMismatch
    } else {
        WriteConflict::NotFound
    })
}

// --- Imports ---------------------------------------------------------------

/// An import, without what it read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    pub id: Uuid,
    pub connection_id: Option<Uuid>,
    pub system: String,
    pub site: String,
    pub requested_by: Option<Uuid>,
    pub config_id: Option<Uuid>,
    pub state: State,
    /// Why it stopped in its state.
    pub failure: Option<String>,
    pub prepared: bool,
    pub done_count: i32,
    pub total_count: i32,
    pub created_at: OffsetDateTime,
    pub completed_at: Option<OffsetDateTime>,
    pub version: i64,
    /// The completed import this one runs again.
    pub previous_id: Option<Uuid>,
    pub conflict_rule: ConflictRule,
}

impl Import {
    /// Its mapping can still change: nothing was created, and the worker is
    /// not on it.
    pub fn can_map(&self) -> bool {
        !self.prepared
            && (self.state.can_map()
                || (self.failure.is_some() && matches!(self.state, State::Checking | State::Writing)))
    }
}

struct ImportRow {
    id: Uuid,
    connection_id: Option<Uuid>,
    system: String,
    site: String,
    requested_by: Option<Uuid>,
    config_id: Option<Uuid>,
    state: String,
    failure: Option<String>,
    prepared: bool,
    done_count: i32,
    total_count: i32,
    created_at: OffsetDateTime,
    completed_at: Option<OffsetDateTime>,
    version: i64,
    previous_id: Option<Uuid>,
    conflict_rule: String,
}

impl From<ImportRow> for Import {
    fn from(row: ImportRow) -> Self {
        Self {
            id: row.id,
            connection_id: row.connection_id,
            system: row.system,
            site: row.site,
            requested_by: row.requested_by,
            config_id: row.config_id,
            // The database only holds the states of the domain.
            state: State::parse(&row.state).unwrap_or(State::Reading),
            failure: row.failure,
            prepared: row.prepared,
            done_count: row.done_count,
            total_count: row.total_count,
            created_at: row.created_at,
            completed_at: row.completed_at,
            version: row.version,
            previous_id: row.previous_id,
            conflict_rule: ConflictRule::parse(&row.conflict_rule).unwrap_or_default(),
        }
    }
}

/// A project an import reads, and where its tickets go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportProject {
    pub external_id: String,
    pub external_key: String,
    pub name: String,
    pub cursor: Option<String>,
    pub read_done: bool,
    /// Key and name of the project to create.
    pub target_key: Option<String>,
    pub target_name: Option<String>,
    /// The existing project, or the one created.
    pub project_id: Option<Uuid>,
    pub creates_project: bool,
    /// Where an earlier import left it: only what changed since is read, and
    /// it goes to the same project.
    pub since: Option<OffsetDateTime>,
    /// Its new tickets keep their numbers in the existing project, which an
    /// import created.
    pub keeps_numbers: bool,
}

/// Asks for an import of `projects` from the connection `from`: the worker
/// reads them first.
pub async fn create(
    conn: &mut PgConnection,
    id: Uuid,
    from: &Connection,
    requested_by: Uuid,
    projects: &[SourceProject],
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        INSERT INTO data_import (id, tenant_id, connection_id, system, site, requested_by)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5)
        "#,
        id,
        from.id,
        from.system,
        from.site,
        requested_by
    )
    .execute(&mut *conn)
    .await?;
    for (position, project) in (0_i32..).zip(projects) {
        sqlx::query!(
            r#"
            INSERT INTO data_import_project (id, tenant_id, import_id, position, external_id, external_key, name)
            VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6)
            "#,
            crate::id::new_id(),
            id,
            position,
            project.id,
            project.key,
            project.name
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// How far back a source is read again before the last import started: its
/// clock and ours may differ.
const CLOCK_MARGIN_MINUTES: i32 = 10;

/// Asks for the completed import `previous` again, from the connection
/// `from`: the same projects, configuration and mapping, for what changed
/// since. `false` if another one of this site is under way.
pub async fn create_again(
    conn: &mut PgConnection,
    id: Uuid,
    previous: &Import,
    from: &Connection,
    requested_by: Uuid,
) -> Result<bool, sqlx::Error> {
    let created = sqlx::query!(
        r#"
        INSERT INTO data_import (id, tenant_id, connection_id, system, site, requested_by, config_id, catalog, mapping,
                                 previous_id, conflict_rule)
        SELECT $1, app_current_tenant(), $3, system, site, $4, config_id, catalog, mapping, id, conflict_rule
        FROM data_import WHERE id = $2
        ON CONFLICT (tenant_id, system, site) WHERE previous_id IS NOT NULL AND state <> 'completed' DO NOTHING
        "#,
        id,
        previous.id,
        from.id,
        requested_by
    )
    .execute(&mut *conn)
    .await?;
    if created.rows_affected() == 0 {
        return Ok(false);
    }
    // From its start, or from the oldest change seen and not brought. A
    // project deleted here since is read as a new one.
    for project in projects(conn, previous.id).await? {
        sqlx::query!(
            r#"
        INSERT INTO data_import_project (id, tenant_id, import_id, position, external_id, external_key, name,
                                         project_id, creates_project, keeps_numbers, target_key, target_name, since)
        SELECT $7, app_current_tenant(), $1, p.position, p.external_id, p.external_key, p.name,
               p.project_id, p.project_id IS NULL, p.project_id IS NOT NULL AND (p.creates_project OR p.keeps_numbers),
               CASE WHEN p.project_id IS NULL THEN p.target_key END,
               CASE WHEN p.project_id IS NULL THEN p.target_name END,
               CASE WHEN p.project_id IS NOT NULL THEN
                   least($3::timestamptz - make_interval(mins => $4),
                         (SELECT min(r.behind_since) FROM external_ref r WHERE r.system = $5 AND r.site = $6))
               END
        FROM data_import_project p WHERE p.import_id = $2 AND p.external_id = $8
        "#,
            id,
            previous.id,
            previous.created_at,
            CLOCK_MARGIN_MINUTES,
            previous.system,
            previous.site,
            crate::id::new_id(),
            project.external_id
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(true)
}

/// A connection to the site of `import`: its own, or one that replaced it.
pub async fn connection_to(
    conn: &mut PgConnection,
    import: &Import,
) -> Result<Option<Connection>, sqlx::Error> {
    Ok(connections(conn)
        .await?
        .into_iter()
        .filter(|c| c.system == import.system && c.site == import.site)
        .max_by_key(|c| Some(c.id) == import.connection_id))
}

/// The last imports of the tenant, newest first; only `id` when given.
pub async fn list(conn: &mut PgConnection, id: Option<Uuid>) -> Result<Vec<Import>, sqlx::Error> {
    let rows = sqlx::query_as!(
        ImportRow,
        r#"
        SELECT id, connection_id, system, site, requested_by, config_id, state, failure, prepared, done_count,
               total_count, created_at, completed_at, version, previous_id, conflict_rule
        FROM data_import
        WHERE $1::uuid IS NULL OR id = $1
        ORDER BY created_at DESC, id DESC
        LIMIT 100
        "#,
        id
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(Import::from).collect())
}

pub async fn find(conn: &mut PgConnection, id: Uuid) -> Result<Option<Import>, sqlx::Error> {
    Ok(list(conn, Some(id)).await?.pop())
}

/// The projects of the imports `ids`, each with its import, in their order.
pub async fn projects_of(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> Result<Vec<(Uuid, ImportProject)>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT import_id, external_id, external_key, name, cursor, read_done, target_key, target_name, project_id,
               creates_project, since, keeps_numbers
        FROM data_import_project WHERE import_id = ANY($1)
        ORDER BY import_id, position
        "#,
        ids
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let project = ImportProject {
                external_id: row.external_id,
                external_key: row.external_key,
                name: row.name,
                cursor: row.cursor,
                read_done: row.read_done,
                target_key: row.target_key,
                target_name: row.target_name,
                project_id: row.project_id,
                creates_project: row.creates_project,
                since: row.since,
                keeps_numbers: row.keeps_numbers,
            };
            (row.import_id, project)
        })
        .collect())
}

/// What an import did, in figures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub created: i64,
    pub updated: i64,
    pub conflicts: i64,
    pub skipped: i64,
}

/// The figures of those of the imports `ids` that are completed.
pub async fn counts_of(conn: &mut PgConnection, ids: &[Uuid]) -> Result<BTreeMap<Uuid, Counts>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT id, coalesce((report ->> 'created')::bigint, 0) AS "created!",
               coalesce((report ->> 'updated')::bigint, 0) AS "updated!",
               coalesce((report ->> 'conflicts')::bigint, 0) AS "conflicts!",
               coalesce((report ->> 'skipped')::bigint, 0) AS "skipped!"
        FROM data_import WHERE id = ANY($1) AND state = 'completed'
        "#,
        ids
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let counts = Counts {
                created: row.created,
                updated: row.updated,
                conflicts: row.conflicts,
                skipped: row.skipped,
            };
            (row.id, counts)
        })
        .collect())
}

pub async fn projects(conn: &mut PgConnection, id: Uuid) -> Result<Vec<ImportProject>, sqlx::Error> {
    Ok(projects_of(conn, &[id])
        .await?
        .into_iter()
        .map(|(_, p)| p)
        .collect())
}

/// What an import read and decided.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Contents {
    pub catalog: CatalogDoc,
    /// None until an admin saved one.
    pub mapping: Option<MappingDoc>,
    pub report: Option<ReportDoc>,
}

pub async fn contents(conn: &mut PgConnection, id: Uuid) -> Result<Option<Contents>, sqlx::Error> {
    let row = sqlx::query!(
        r#"
        SELECT catalog AS "catalog: Json<CatalogDoc>", mapping AS "mapping: Json<MappingDoc>",
               report AS "report: Json<ReportDoc>"
        FROM data_import WHERE id = $1
        "#,
        id
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|row| Contents {
        catalog: row.catalog.0,
        mapping: row.mapping.map(|m| m.0),
        report: row.report.map(|r| r.0),
    }))
}

/// Where the tickets of a project of the source go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectTarget {
    New { key: String, name: String },
    Existing(Uuid),
}

/// Saves the mapping of an import nothing was written by yet, if its version
/// is expected; its report no longer holds.
pub async fn save_mapping(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    config: Uuid,
    mapping: &MappingDoc,
    rule: ConflictRule,
    targets: &[(String, ProjectTarget)],
) -> WriteResult<()> {
    let saved = sqlx::query!(
        r#"
        UPDATE data_import
        SET config_id = $3, mapping = $4, conflict_rule = $5, report = NULL, state = 'mapping', failure = NULL, version = version + 1
        WHERE id = $1 AND ($2::bigint[] IS NULL OR version = ANY($2)) AND NOT prepared
          AND (state IN ('mapping', 'checked') OR (failure IS NOT NULL AND state IN ('checking', 'writing')))
        "#,
        id,
        expected_versions,
        config,
        Json(mapping) as _,
        rule.as_str()
    )
    .execute(&mut *conn)
    .await?;
    if saved.rows_affected() == 0 {
        return Ok(Err(conflict(conn, id, expected_versions).await?));
    }
    for (external_id, target) in targets {
        let (key, name, project) = match target {
            ProjectTarget::New { key, name } => (Some(key.as_str()), Some(name.as_str()), None),
            ProjectTarget::Existing(project) => (None, None, Some(*project)),
        };
        sqlx::query!(
            r#"
            UPDATE data_import_project
            SET target_key = $3, target_name = $4, project_id = $5, creates_project = $6
            WHERE import_id = $1 AND external_id = $2
            "#,
            id,
            external_id,
            key,
            name,
            project,
            project.is_none()
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(Ok(()))
}

/// Hands the import over to the worker: from one of the states `from` to
/// `to`, if its version is expected.
pub async fn queue(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    from: &[State],
    to: State,
) -> WriteResult<()> {
    let from: Vec<&str> = from.iter().map(|s| s.as_str()).collect();
    let queued = sqlx::query!(
        r#"
        UPDATE data_import
        SET state = $4, failure = NULL, attempts = 0, run_at = now(), locked_by = NULL, locked_until = NULL,
            done_count = 0, version = version + 1
        WHERE id = $1 AND ($2::bigint[] IS NULL OR version = ANY($2)) AND state = ANY($3) AND mapping IS NOT NULL
        "#,
        id,
        expected_versions,
        &from as &[&str],
        to.as_str()
    )
    .execute(&mut *conn)
    .await?;
    if queued.rows_affected() == 1 {
        Ok(Ok(()))
    } else {
        Ok(Err(conflict(conn, id, expected_versions).await?))
    }
}

/// Runs again an import that stopped, from where it was.
pub async fn resume(conn: &mut PgConnection, id: Uuid, expected_versions: Option<&[i64]>) -> WriteResult<()> {
    let resumed = sqlx::query!(
        r#"
        UPDATE data_import
        SET failure = NULL, attempts = 0, run_at = now(), version = version + 1
        WHERE id = $1 AND ($2::bigint[] IS NULL OR version = ANY($2)) AND failure IS NOT NULL
        "#,
        id,
        expected_versions
    )
    .execute(&mut *conn)
    .await?;
    if resumed.rows_affected() == 1 {
        Ok(Ok(()))
    } else {
        Ok(Err(conflict(conn, id, expected_versions).await?))
    }
}

/// Forgets an import that is not writing, with what it read. The tickets
/// created by one that stopped stay, known as imported.
pub async fn delete(conn: &mut PgConnection, id: Uuid, expected_versions: Option<&[i64]>) -> WriteResult<()> {
    let deleted = sqlx::query!(
        r#"
        DELETE FROM data_import
        WHERE id = $1 AND ($2::bigint[] IS NULL OR version = ANY($2)) AND state <> 'completed'
          AND (state <> 'writing' OR failure IS NOT NULL)
        "#,
        id,
        expected_versions
    )
    .execute(&mut *conn)
    .await?;
    if deleted.rows_affected() == 1 {
        Ok(Ok(()))
    } else {
        Ok(Err(conflict(conn, id, expected_versions).await?))
    }
}

async fn conflict(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
) -> Result<WriteConflict, sqlx::Error> {
    Ok(match find(conn, id).await? {
        None => WriteConflict::NotFound,
        Some(import) if expected_versions.is_some_and(|v| !v.contains(&import.version)) => {
            WriteConflict::VersionMismatch
        }
        Some(_) => WriteConflict::WrongState,
    })
}

// --- Running, by the worker ------------------------------------------------

/// An import claimed by a worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Claimed {
    pub id: Uuid,
    pub tenant_id: Uuid,
    /// Number of this attempt in its state, from 1.
    pub attempt: i32,
}

/// Claims the next import of any organization for `worker`, for `lease`.
pub async fn claim(pool: &PgPool, worker: &str, lease: Duration) -> Result<Option<Claimed>, sqlx::Error> {
    sqlx::query_as!(
        Claimed,
        r#"
        SELECT id AS "id!", tenant_id AS "tenant_id!", attempts AS "attempt!"
        FROM app_claim_data_import($1, $2, $3)
        "#,
        worker,
        i32::try_from(lease.as_secs()).unwrap_or(i32::MAX),
        MAX_ATTEMPTS
    )
    .fetch_optional(pool)
    .await
}

/// Forgets the unfinished imports nobody touched for [`KEPT_DAYS`] days.
pub async fn forget_stale(pool: &PgPool) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT app_forget_stale_data_imports($1) AS "forgotten!""#,
        KEPT_DAYS
    )
    .fetch_one(pool)
    .await
}

/// Keeps the import `id` for `worker`, for `lease` more, and locks it until
/// the transaction ends: whoever writes for it starts there. `false` if the
/// worker lost it.
pub async fn hold(
    conn: &mut PgConnection,
    id: Uuid,
    worker: &str,
    lease: Duration,
) -> Result<bool, sqlx::Error> {
    let held = sqlx::query!(
        r#"
        UPDATE data_import SET locked_until = now() + make_interval(secs => $3)
        WHERE id = $1 AND locked_by = $2 AND failure IS NULL AND state IN ('reading', 'checking', 'writing')
          AND EXISTS (SELECT 1 FROM tenant t WHERE t.id = tenant_id AND t.status = 'active')
        "#,
        id,
        worker,
        lease.as_secs_f64()
    )
    .execute(conn)
    .await?;
    Ok(held.rows_affected() == 1)
}

/// Gives back the import held: to run again in `retry_in`, or stopped for
/// `failure` until an admin resumes it. Waiting for a source that asked to
/// (`free`) does not count as an attempt.
pub async fn give_back(
    conn: &mut PgConnection,
    id: Uuid,
    worker: &str,
    retry_in: Option<Duration>,
    free: bool,
    failure: &str,
) -> Result<bool, sqlx::Error> {
    let done = sqlx::query!(
        r#"
        UPDATE data_import
        SET failure = CASE WHEN $3::float8 IS NULL THEN $5 END,
            run_at = now() + make_interval(secs => coalesce($3, 0)),
            attempts = CASE WHEN $4 THEN greatest(attempts - 1, 0) ELSE attempts END,
            locked_by = NULL, locked_until = NULL, version = version + 1
        WHERE id = $1 AND locked_by = $2
        "#,
        id,
        worker,
        retry_in.map(|d| d.as_secs_f64()),
        free,
        failure
    )
    .execute(conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Sets about how many tickets there are to read.
pub async fn set_total(conn: &mut PgConnection, id: Uuid, total: i64) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE data_import SET total_count = $2 WHERE id = $1",
        id,
        i32::try_from(total).unwrap_or(i32::MAX)
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Stores a page of the project `project`, with the whole catalog read so
/// far. A ticket already stored is replaced: a page may be read twice.
pub async fn store_page(
    conn: &mut PgConnection,
    id: Uuid,
    project: &str,
    page: &Page,
    catalog: &Catalog,
) -> Result<(), sqlx::Error> {
    for ticket in &page.tickets {
        sqlx::query!(
            r#"
            INSERT INTO data_import_item (id, tenant_id, import_id, project_external_id, external_id, external_key,
                                          parent_external_id, type_external_id, number, payload)
            VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, $7, $8, $9)
            ON CONFLICT (tenant_id, import_id, external_id) DO UPDATE
            SET project_external_id = EXCLUDED.project_external_id, external_key = EXCLUDED.external_key,
                parent_external_id = EXCLUDED.parent_external_id, type_external_id = EXCLUDED.type_external_id,
                number = EXCLUDED.number, payload = EXCLUDED.payload
            "#,
            crate::id::new_id(),
            id,
            project,
            ticket.external_id,
            ticket.external_key,
            ticket.parent_external_id,
            ticket.type_external_id,
            ticket.number,
            Json(&ticket.doc) as _
        )
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query!(
        "UPDATE data_import_project SET cursor = $3, read_done = $3::text IS NULL WHERE import_id = $1 AND external_id = $2",
        id,
        project,
        page.next
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        r#"
        UPDATE data_import
        SET catalog = $2, attempts = 0,
            done_count = (SELECT count(*) FROM data_import_item WHERE import_id = $1)
        WHERE id = $1
        "#,
        id,
        Json(CatalogDoc::from(catalog)) as _
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Starts the project `project` again: its page no longer exists.
pub async fn restart_project(conn: &mut PgConnection, id: Uuid, project: &str) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE data_import_project SET cursor = NULL WHERE import_id = $1 AND external_id = $2",
        id,
        project
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Ends the reading: forgets the tickets an import run again has nothing new
/// of, orders the others, parents first, and waits for the mapping.
pub async fn finish_reading(conn: &mut PgConnection, id: Uuid) -> Result<(), sqlx::Error> {
    // Sources are read from a little before the last time.
    sqlx::query!(
        r#"
        DELETE FROM data_import_item i
        USING data_import d, external_ref r
        WHERE i.import_id = $1 AND d.id = $1 AND d.previous_id IS NOT NULL
          AND r.system = d.system AND r.site = d.site AND r.external_id = i.external_id
          AND r.behind_since IS NULL AND r.source_updated_at >= (i.payload ->> 'updated_at')::timestamptz
          AND NOT coalesce((i.payload ->> 'time_changed')::boolean, false)
        "#,
        id
    )
    .execute(&mut *conn)
    .await?;
    let rows = sqlx::query!(
        "SELECT id, external_id, parent_external_id FROM data_import_item WHERE import_id = $1",
        id
    )
    .fetch_all(&mut *conn)
    .await?;
    let places: std::collections::HashMap<&str, usize> = rows
        .iter()
        .enumerate()
        .map(|(at, row)| (row.external_id.as_str(), at))
        .collect();
    let parents: Vec<Option<usize>> = rows
        .iter()
        .map(|row| places.get(row.parent_external_id.as_deref()?).copied())
        .collect();
    let depths = domain::import::depths(&parents);
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    sqlx::query!(
        r#"
        UPDATE data_import_item i SET depth = d.depth
        FROM unnest($1::uuid[], $2::int[]) AS d (id, depth)
        WHERE i.id = d.id AND i.depth <> d.depth
        "#,
        &ids,
        &depths
    )
    .execute(&mut *conn)
    .await?;
    let total = i32::try_from(rows.len()).unwrap_or(i32::MAX);
    sqlx::query!(
        r#"
        UPDATE data_import
        SET state = 'mapping', done_count = $2, total_count = $2, locked_by = NULL, locked_until = NULL,
            version = version + 1
        WHERE id = $1
        "#,
        id,
        total
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// What is known here of a ticket imported earlier.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Known {
    pub issue_id: Uuid,
    /// The version of the source last brought: its date and its values.
    pub source_updated_at: Option<OffsetDateTime>,
    pub source_hash: Option<String>,
    /// The version of the ticket here that import left.
    pub issue_version: Option<i64>,
    /// What came with it: see [`part`].
    pub parts: BTreeSet<String>,
}

/// What an import brings with a ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Comment,
    Work,
    File,
    Link,
}

/// How a reference remembers that `id`, of the kind `kind`, was brought.
pub fn part(kind: Part, id: &str) -> String {
    let kind = match kind {
        Part::Comment => 'c',
        Part::Work => 'w',
        Part::File => 'f',
        Part::Link => 'l',
    };
    format!("{kind}:{id}")
}

/// A ticket read, with what is known here of it and of its parent.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: Uuid,
    pub external_id: String,
    pub external_key: String,
    pub project_external_id: String,
    pub type_external_id: String,
    pub number: i32,
    pub depth: i32,
    pub doc: TicketDoc,
    /// The ticket an earlier import created for it.
    pub existing: Option<Known>,
    pub parent_external_id: Option<String>,
    /// Its parent among the tickets read: its type and project.
    pub parent_read: Option<(String, String)>,
    /// Its parent among the tickets here: id, type and project.
    pub parent_here: Option<(Uuid, Uuid, Uuid)>,
}

/// The next tickets of the import, `limit` at most, parents first. All have
/// the same depth: none is the parent of another. Without `after`, those
/// not written yet; after it (depth, number, id), those that follow.
pub async fn items(
    conn: &mut PgConnection,
    import: &Import,
    unwritten: bool,
    after: Option<(i32, i32, Uuid)>,
    limit: i64,
) -> Result<Vec<Item>, sqlx::Error> {
    let (depth, number, id) = after.unwrap_or((-1, -1, Uuid::nil()));
    let rows = sqlx::query!(
        r#"
        WITH next AS (
            SELECT i.* FROM data_import_item i
            WHERE i.import_id = $1 AND NOT (i.written AND $4) AND (i.depth, i.number, i.id) > ($5, $6, $7)
            ORDER BY i.depth, i.number, i.id
            LIMIT $8
        )
        SELECT i.id AS "id!", i.external_id AS "external_id!", i.external_key AS "external_key!",
               i.project_external_id AS "project_external_id!", i.type_external_id AS "type_external_id!",
               i.number AS "number!", i.depth AS "depth!", i.payload AS "payload!: Json<TicketDoc>",
               i.parent_external_id, own.issue_id AS "existing?",
               own.source_updated_at AS "source_updated_at?", own.source_hash AS "source_hash?",
               own.issue_version AS "issue_version?", own.parts AS "parts?",
               p.type_external_id AS "parent_type?", p.project_external_id AS "parent_project?",
               h.id AS "here_id?", h.type_id AS "here_type?", h.project_id AS "here_project?"
        FROM next i
        LEFT JOIN external_ref own ON own.system = $2 AND own.site = $3 AND own.external_id = i.external_id
        LEFT JOIN data_import_item p ON p.import_id = $1 AND p.external_id = i.parent_external_id
        LEFT JOIN external_ref pr ON pr.system = $2 AND pr.site = $3 AND pr.external_id = i.parent_external_id
        LEFT JOIN issue h ON h.id = pr.issue_id
        WHERE i.depth = (SELECT min(depth) FROM next)
        ORDER BY i.number, i.id
        "#,
        import.id,
        import.system,
        import.site,
        unwritten,
        depth,
        number,
        id,
        limit
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Item {
            id: row.id,
            external_id: row.external_id,
            external_key: row.external_key,
            project_external_id: row.project_external_id,
            type_external_id: row.type_external_id,
            number: row.number,
            depth: row.depth,
            doc: row.payload.0,
            existing: row.existing.map(|issue_id| Known {
                issue_id,
                source_updated_at: row.source_updated_at,
                source_hash: row.source_hash,
                issue_version: row.issue_version,
                parts: row.parts.unwrap_or_default().into_iter().collect(),
            }),
            parent_external_id: row.parent_external_id,
            parent_read: row.parent_type.zip(row.parent_project),
            parent_here: match (row.here_id, row.here_type, row.here_project) {
                (Some(id), Some(type_id), Some(project)) => Some((id, type_id, project)),
                _ => None,
            },
        })
        .collect())
}

/// Counts `done` tickets handled in the current state.
pub async fn set_progress(
    conn: &mut PgConnection,
    id: Uuid,
    done: i32,
    report: &ReportDoc,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE data_import SET done_count = $2, report = $3, attempts = 0 WHERE id = $1",
        id,
        done,
        Json(report) as _
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Ends the dry run with its report.
pub async fn finish_check(conn: &mut PgConnection, id: Uuid, report: &ReportDoc) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        UPDATE data_import
        SET state = 'checked', report = $2, done_count = total_count, locked_by = NULL, locked_until = NULL,
            version = version + 1
        WHERE id = $1
        "#,
        id,
        Json(report) as _
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Records that the fields and projects of the import exist.
pub async fn mark_prepared(
    conn: &mut PgConnection,
    id: Uuid,
    mapping: &MappingDoc,
    report: &ReportDoc,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE data_import SET prepared = true, mapping = $2, report = $3, done_count = 0 WHERE id = $1",
        id,
        Json(mapping) as _,
        Json(report) as _
    )
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn set_project(
    conn: &mut PgConnection,
    id: Uuid,
    external_id: &str,
    project: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE data_import_project SET project_id = $3 WHERE import_id = $1 AND external_id = $2",
        id,
        external_id,
        project
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// The highest number among the tickets read of the project `project`.
pub async fn last_number(conn: &mut PgConnection, id: Uuid, project: &str) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar!(
        r#"
        SELECT coalesce(max(number), 0) AS "last!" FROM data_import_item
        WHERE import_id = $1 AND project_external_id = $2
        "#,
        id,
        project
    )
    .fetch_one(conn)
    .await
}

/// Records that the ticket read `item` was handled, and the ticket it is
/// here, if any.
pub async fn mark_written(
    conn: &mut PgConnection,
    item: Uuid,
    issue: Option<Uuid>,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE data_import_item SET written = true, issue_id = $2, linked = ($2::uuid IS NULL) WHERE id = $1",
        item,
        issue
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// A ticket here whose links are to create.
#[derive(Debug, Clone, PartialEq)]
pub struct ToLink {
    pub id: Uuid,
    pub external_key: String,
    pub issue_id: Uuid,
    pub doc: TicketDoc,
    /// What was brought of it: see [`part`].
    pub parts: BTreeSet<String>,
}

/// The next tickets of `import` to link, `limit` at most.
pub async fn to_link(
    conn: &mut PgConnection,
    import: &Import,
    limit: i64,
) -> Result<Vec<ToLink>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT i.id, i.external_key, i.issue_id AS "issue_id!", i.payload AS "payload: Json<TicketDoc>", r.parts
        FROM data_import_item i
        JOIN external_ref r ON r.system = $2 AND r.site = $3 AND r.external_id = i.external_id
        WHERE i.import_id = $1 AND NOT i.linked AND i.issue_id IS NOT NULL
        ORDER BY i.id
        LIMIT $4
        "#,
        import.id,
        import.system,
        import.site,
        limit
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| ToLink {
            id: row.id,
            external_key: row.external_key,
            issue_id: row.issue_id,
            doc: row.payload.0,
            parts: row.parts.into_iter().collect(),
        })
        .collect())
}

pub async fn mark_linked(conn: &mut PgConnection, items: &[Uuid]) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE data_import_item SET linked = true WHERE id = ANY($1)",
        items
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Ends the import: what it read goes, the tickets stay.
pub async fn complete(conn: &mut PgConnection, id: Uuid, report: &ReportDoc) -> Result<(), sqlx::Error> {
    sqlx::query!("DELETE FROM data_import_item WHERE import_id = $1", id)
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        r#"
        UPDATE data_import
        SET state = 'completed', completed_at = now(), report = $2, done_count = total_count, locked_by = NULL,
            locked_until = NULL, version = version + 1
        WHERE id = $1
        "#,
        id,
        Json(report) as _
    )
    .execute(conn)
    .await?;
    Ok(())
}

// --- External references ---------------------------------------------------

/// Where a ticket comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalRef {
    pub system: String,
    pub site: String,
    pub external_id: String,
    pub external_key: Option<String>,
}

/// The references of the ticket `issue`, oldest first.
pub async fn refs_of(conn: &mut PgConnection, issue: Uuid) -> Result<Vec<ExternalRef>, sqlx::Error> {
    sqlx::query_as!(
        ExternalRef,
        r#"
        SELECT system, site, external_id, external_key FROM external_ref
        WHERE issue_id = $1 ORDER BY created_at, id
        "#,
        issue
    )
    .fetch_all(conn)
    .await
}

/// The ticket here of the ticket `external_id` of the source.
pub async fn issue_of(
    conn: &mut PgConnection,
    import: &Import,
    external_id: &str,
) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar!(
        "SELECT issue_id FROM external_ref WHERE system = $1 AND site = $2 AND external_id = $3",
        import.system,
        import.site,
        external_id
    )
    .fetch_optional(conn)
    .await
}

/// Identifies the values of `item` at the source, apart from what people add
/// to it: a conflict is about them.
pub fn fingerprint(item: &Item) -> String {
    let doc = &item.doc;
    let fields: BTreeMap<&String, String> = doc
        .fields
        .iter()
        .map(|(id, value)| (id, format!("{value:?}")))
        .collect();
    let values = serde_json::json!([
        item.type_external_id,
        item.parent_external_id,
        doc.status_id,
        doc.summary,
        doc.description,
        doc.priority,
        doc.reporter,
        doc.assignee,
        doc.due_date,
        fields,
    ]);
    crate::attachments::hex(&Sha256::digest(values.to_string()))
}

/// Records that the ticket `issue` holds the version read of `item`, as it
/// is here now.
pub async fn mark_brought(conn: &mut PgConnection, item: &Item, issue: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        UPDATE external_ref
        SET source_updated_at = $3, source_hash = $4, behind_since = NULL, external_key = $5,
            issue_version = (SELECT version FROM issue WHERE id = $1)
        WHERE issue_id = $1 AND external_id = $2
        "#,
        issue,
        item.external_id,
        item.doc.updated_at,
        fingerprint(item),
        item.external_key
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Records that the version read of `item` was seen: what changed here stays
/// known as such.
pub async fn mark_seen(conn: &mut PgConnection, item: &Item, issue: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        UPDATE external_ref SET source_updated_at = $3, source_hash = $4, behind_since = NULL, external_key = $5
        WHERE issue_id = $1 AND external_id = $2
        "#,
        issue,
        item.external_id,
        item.doc.updated_at,
        fingerprint(item),
        item.external_key
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Records that the version read of `item` was not brought, if it is newer
/// than the last one: the next run reads it again.
pub async fn mark_behind(conn: &mut PgConnection, item: &Item, issue: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        UPDATE external_ref SET behind_since = least(behind_since, $3)
        WHERE issue_id = $1 AND external_id = $2 AND (source_updated_at IS NULL OR source_updated_at < $3)
        "#,
        issue,
        item.external_id,
        item.doc.updated_at
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Remembers that `parts` were brought with the ticket `issue` of the site
/// of `import`: see [`part`].
pub async fn remember_parts(
    conn: &mut PgConnection,
    import: Uuid,
    issue: Uuid,
    parts: &[String],
) -> Result<(), sqlx::Error> {
    if parts.is_empty() {
        return Ok(());
    }
    sqlx::query!(
        r#"
        UPDATE external_ref r SET parts = r.parts || $3
        FROM data_import d
        WHERE d.id = $1 AND r.issue_id = $2 AND r.system = d.system AND r.site = d.site
        "#,
        import,
        issue,
        parts
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Records where the ticket `issue` comes from; `false` if another ticket
/// already comes from there.
pub async fn insert_ref(
    conn: &mut PgConnection,
    import: &Import,
    item: &Item,
    issue: Uuid,
) -> Result<bool, sqlx::Error> {
    let inserted = sqlx::query!(
        r#"
        INSERT INTO external_ref (id, tenant_id, issue_id, system, site, external_id, external_key,
                                  source_updated_at, source_hash, issue_version)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, $7, $8, (SELECT version FROM issue WHERE id = $2))
        ON CONFLICT ON CONSTRAINT external_ref_unique DO NOTHING
        "#,
        crate::id::new_id(),
        issue,
        import.system,
        import.site,
        item.external_id,
        item.external_key,
        item.doc.updated_at,
        fingerprint(item)
    )
    .execute(conn)
    .await?;
    Ok(inserted.rows_affected() == 1)
}
