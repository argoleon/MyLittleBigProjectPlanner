//! Imports of projects from another tool (specification §21, P01-US01), by
//! tenant admins: the connections to sources (`/import-connections`), and
//! the imports (`/imports`).
//!
//! An import is read by the worker first; an admin then maps what it found
//! to a configuration, has the worker check what it would create (the dry
//! run), and starts it. It can be resumed wherever it stopped, and creates
//! no ticket twice. Once completed, it can be run again for what changed at
//! the source since (P01-US04): a new import, linked to it.
//!
//! Sessions only: no API token brings a whole project in.

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use domain::import::{ConflictRule, ConnectionInput, State as Stage, TargetField};
use domain::validation::FieldError;
use infra::imports::docs::{CatalogDoc, MappingDoc, ReportDoc};
use infra::imports::source::{Source, SourceError, SourceProject, System};
use infra::imports::{self as repo, Connection, ConnectionFields, Encrypted, Import, WriteConflict};
use infra::tickets::content::{Content, ContentError};
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;

use crate::etag::{etag, if_none_match, require_if_match};
use crate::extract::{ApiJson, ApiPath};
use crate::idempotency::{self, Start};
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::tenant::{AppState, TenantTx};

pub const TAG: &str = "imports";

const CONNECTIONS: &str = "/api/v1/import-connections";
const IMPORTS: &str = "/api/v1/imports";

fn require_tenant_admin(tx: &TenantTx) -> Result<(), Problem> {
    if tx.member().tenant_role == infra::accounts::TenantRole::TenantAdmin {
        Ok(())
    } else {
        Err(Problem::new(ErrorCode::Forbidden))
    }
}

fn conflict_problem(conflict: WriteConflict) -> Problem {
    Problem::new(match conflict {
        WriteConflict::NotFound => ErrorCode::NotFound,
        WriteConflict::VersionMismatch => ErrorCode::PreconditionFailed,
        WriteConflict::WrongState => ErrorCode::ImportWrongState,
    })
}

/// A source that did not answer as expected: why, as a code. What it said
/// stays in the logs.
fn source_problem(error: &SourceError) -> Problem {
    tracing::warn!(%error, "source of imports not readable");
    Problem::new(ErrorCode::ImportSourceUnreachable)
        .with_errors(vec![FieldError::new("connection", error.code())])
}

// --- Connections -----------------------------------------------------------

/// A tool projects are imported from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ImportSystem)]
pub enum SystemView {
    /// Jira Cloud.
    Jira,
    /// OpenProject, hosted or not.
    #[serde(rename = "openproject")]
    OpenProject,
}

impl From<SystemView> for System {
    fn from(system: SystemView) -> Self {
        match system {
            SystemView::Jira => Self::Jira,
            SystemView::OpenProject => Self::OpenProject,
        }
    }
}

/// The view of a stored system, which the database checks.
fn system_view(stored: &str) -> SystemView {
    match System::parse(stored) {
        Some(System::OpenProject) => SystemView::OpenProject,
        Some(System::Jira) | None => SystemView::Jira,
    }
}

/// What OpenProject takes for a login, before an API token.
const OPENPROJECT_LOGIN: &str = "apikey";

/// A connection as the admin writes it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    as = ImportConnectionInput,
    example = json!({
        "system": "jira",
        "name": "Jira of the support team",
        "site": "https://example.atlassian.net",
        "login": "ana@example.org",
        "token": "<API token>"
    })
)]
pub struct ConnectionBody {
    system: SystemView,
    /// 1 to 100 characters.
    name: String,
    /// Address of the site (HTTPS).
    site: String,
    /// Email of the account the API token belongs to: the import reads what
    /// this account sees. Required for Jira; ignored for OpenProject, whose
    /// token is enough.
    login: Option<String>,
    /// API token. Required on creation, and when the site or the login
    /// changes; otherwise, absent keeps the stored one. Never returned.
    token: Option<String>,
}

impl ConnectionBody {
    fn input(&self) -> ConnectionInput {
        ConnectionInput {
            name: self.name.trim().to_owned(),
            site: self.site.trim().trim_end_matches('/').to_owned(),
            login: match self.system {
                SystemView::Jira => self.login.as_deref().unwrap_or_default().trim().to_owned(),
                SystemView::OpenProject => OPENPROJECT_LOGIN.to_owned(),
            },
            token: self.token.as_ref().map(|t| t.trim().to_owned()),
        }
    }
}

fn fields(input: &ConnectionInput) -> ConnectionFields<'_> {
    ConnectionFields {
        name: &input.name,
        site: &input.site,
        login: &input.login,
    }
}

/// A connection to a source; its token is never sent back.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportConnection)]
pub struct ConnectionView {
    id: Uuid,
    system: SystemView,
    name: String,
    #[schema(example = "https://example.atlassian.net")]
    site: String,
    /// None for OpenProject.
    #[schema(required = true)]
    login: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    version: i64,
}

impl From<Connection> for ConnectionView {
    fn from(connection: Connection) -> Self {
        let system = system_view(&connection.system);
        Self {
            id: connection.id,
            system,
            name: connection.name,
            site: connection.site,
            login: (system == SystemView::Jira).then_some(connection.login),
            created_at: connection.created_at,
            version: connection.version,
        }
    }
}

/// The connections of the organization.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = ImportConnectionList)]
pub struct ConnectionList {
    /// Oldest first.
    items: Vec<ConnectionView>,
}

/// A project of a source.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ImportSourceProject, example = json!({"id": "10000", "key": "SUP", "name": "Support"}))]
pub struct SourceProjectView {
    /// Its id at the source.
    id: String,
    key: String,
    name: String,
}

/// What a connection reads.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportSourceProjects)]
pub struct SourceProjectList {
    /// Name of the account it signs in as.
    account: String,
    /// The projects this account sees, by key.
    items: Vec<SourceProjectView>,
}

fn with_etag(body: impl IntoResponse, version: i64) -> Response {
    let mut response = body.into_response();
    response.headers_mut().insert(header::ETAG, etag(version));
    response
}

/// `GET /api/v1/import-connections`.
#[utoipa::path(
    get,
    path = "/import-connections",
    tag = TAG,
    security(("session" = [])),
    operation_id = "listImportConnections",
    summary = "The connections to the sources of imports",
    description = "Tenant admins only. In creation order; a tenant has few.",
    responses(
        (status = 200, description = "The connections", body = ConnectionList),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list_connections(mut tx: TenantTx) -> Result<ApiJson<ConnectionList>, Problem> {
    require_tenant_admin(&tx)?;
    let connections = repo::connections(&mut tx).await?;
    tx.commit().await?;
    Ok(ApiJson(ConnectionList {
        items: connections.into_iter().map(ConnectionView::from).collect(),
    }))
}

/// `POST /api/v1/import-connections`: idempotent with `Idempotency-Key`.
#[utoipa::path(
    post,
    path = "/import-connections",
    tag = TAG,
    security(("session" = [])),
    operation_id = "createImportConnection",
    summary = "Add a connection to a source of imports",
    description = "Tenant admins only. The token is stored encrypted. Nothing is asked to the source yet: \
                   read its projects to test the connection.",
    params(("Idempotency-Key" = Option<String>, Header, description = "Unique key of this creation, 1 to 255 visible ASCII characters")),
    request_body = ConnectionBody,
    responses(
        (status = 201, description = "Created", body = ConnectionView, headers(
            ("ETag" = String, description = "Version of the connection"),
            ("Location" = String, description = "URL of the connection"),
        )),
        (status = 400, description = "`validation_failed` (`system`, `name`, `site`, `login`, `token`) or invalid JSON", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`idempotency_key.in_flight`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 422, description = "`Idempotency-Key` already used for another request", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create_connection(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiJson(body): ApiJson<ConnectionBody>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let key = match idempotency::start(&mut tx, &headers, &format!("POST {CONNECTIONS}"), &body).await? {
        Start::Proceed(key) => key,
        Start::Replay(response) => return Ok(response),
    };
    let input = body.input();
    input
        .validate(true, state.imports.allow_http)
        .map_err(Problem::validation)?;
    let id = infra::id::new_id();
    let token = input.token.as_deref().unwrap_or_default();
    let (ciphertext, nonce) = state
        .auth
        .cipher
        .encrypt(id.as_bytes(), token.as_bytes())
        .map_err(|e| Problem::internal(&e))?;
    let secret = Encrypted {
        ciphertext: &ciphertext,
        nonce: &nonce,
    };
    let created = repo::create_connection(&mut tx, id, body.system.into(), &fields(&input), secret).await?;
    let version = created.version;
    tracing::info!(target: "audit", actor = %tx.account_id(), connection = %id, site = %created.site, "import connection added");
    let view = ConnectionView::from(created);
    let location = format!("{CONNECTIONS}/{id}");
    let response = idempotency::created(&mut tx, key.as_deref(), &view, location, version).await?;
    tx.commit().await?;
    Ok(response)
}

async fn connection_of(tx: &mut TenantTx, id: Uuid) -> Result<Connection, Problem> {
    repo::connection(tx, id)
        .await?
        .ok_or_else(|| Problem::new(ErrorCode::NotFound).with_detail("no such connection"))
}

/// `GET /api/v1/import-connections/{id}`.
#[utoipa::path(
    get,
    path = "/import-connections/{id}",
    tag = TAG,
    security(("session" = [])),
    operation_id = "getImportConnection",
    summary = "A connection to a source of imports",
    description = "Tenant admins only.",
    params(
        ("id" = Uuid, Path, description = "Id of the connection"),
        ("If-None-Match" = Option<String>, Header, description = "ETag already held: 304 if still current"),
    ),
    responses(
        (status = 200, description = "The connection", body = ConnectionView, headers(
            ("ETag" = String, description = "Version of the connection"),
        )),
        (status = 304, description = "Not modified since the `If-None-Match` ETag"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such connection in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn read_connection(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let connection = connection_of(&mut tx, id).await?;
    tx.commit().await?;
    let version = connection.version;
    if if_none_match(&headers, version) {
        return Ok(with_etag(StatusCode::NOT_MODIFIED, version));
    }
    Ok(with_etag(ApiJson(ConnectionView::from(connection)), version))
}

/// `PUT /api/v1/import-connections/{id}`: requires `If-Match`.
#[utoipa::path(
    put,
    path = "/import-connections/{id}",
    tag = TAG,
    security(("session" = [])),
    operation_id = "updateImportConnection",
    summary = "Change a connection to a source of imports",
    description = "Tenant admins only. The stored token is kept without `token`, unless the site or the \
                   login changes: it is never sent to another site than the one it was given for.",
    params(
        ("id" = Uuid, Path, description = "Id of the connection"),
        ("If-Match" = String, Header, description = "ETag of the version being replaced, or `*`"),
    ),
    request_body = ConnectionBody,
    responses(
        (status = 200, description = "The updated connection", body = ConnectionView, headers(
            ("ETag" = String, description = "New version of the connection"),
        )),
        (status = 400, description = "`validation_failed` (`system`, `name`, `site`, `login`, `token`) or invalid JSON", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such connection in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The connection changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn update_connection(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<ConnectionBody>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let if_match = require_if_match(&headers)?;
    let input = body.input();
    let current = connection_of(&mut tx, id).await?;
    if if_match
        .versions()
        .is_some_and(|versions| !versions.contains(&current.version))
    {
        return Err(Problem::new(ErrorCode::PreconditionFailed));
    }
    if system_view(&current.system) != body.system {
        return Err(Problem::validation(vec![FieldError::new("system", "immutable")]));
    }
    let moved = current.site != input.site || current.login != input.login;
    input
        .validate(moved, state.imports.allow_http)
        .map_err(Problem::validation)?;
    let encrypted = match &input.token {
        Some(token) => Some(
            state
                .auth
                .cipher
                .encrypt(id.as_bytes(), token.as_bytes())
                .map_err(|e| Problem::internal(&e))?,
        ),
        None => None,
    };
    let secret = encrypted
        .as_ref()
        .map(|(ciphertext, nonce)| Encrypted { ciphertext, nonce });
    // Of the version read: its token is the one kept.
    let updated = repo::update_connection(&mut tx, id, Some(&[current.version]), &fields(&input), secret)
        .await?
        .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %tx.account_id(), connection = %id, site = %updated.site, "import connection changed");
    tx.commit().await?;
    let version = updated.version;
    Ok(with_etag(ApiJson(ConnectionView::from(updated)), version))
}

/// `DELETE /api/v1/import-connections/{id}`: requires `If-Match`.
#[utoipa::path(
    delete,
    path = "/import-connections/{id}",
    tag = TAG,
    security(("session" = [])),
    operation_id = "deleteImportConnection",
    summary = "Remove a connection to a source of imports",
    description = "Tenant admins only. Its token is forgotten; the imports made with it stay, and one still \
                   reading stops.",
    params(
        ("id" = Uuid, Path, description = "Id of the connection"),
        ("If-Match" = String, Header, description = "ETag of the version being deleted, or `*`"),
    ),
    responses(
        (status = 204, description = "Removed"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such connection in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The connection changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn delete_connection(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<StatusCode, Problem> {
    require_tenant_admin(&tx)?;
    let if_match = require_if_match(&headers)?;
    repo::delete_connection(&mut tx, id, if_match.versions())
        .await?
        .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %tx.account_id(), connection = %id, "import connection removed");
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/v1/import-connections/{id}/projects`.
#[utoipa::path(
    get,
    path = "/import-connections/{id}/projects",
    tag = TAG,
    security(("session" = [])),
    operation_id = "listImportSourceProjects",
    summary = "Test a connection: the projects it reads",
    description = "Tenant admins only. Asks the source, with the stored token.",
    params(("id" = Uuid, Path, description = "Id of the connection")),
    responses(
        (status = 200, description = "The source answers", body = SourceProjectList),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such connection in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 502, description = "`import.source_unreachable`, with the reason as the code of the \
                                      error on `connection`: `unauthorized`, `not_found`, `address_refused`, \
                                      `busy`, `unavailable` or `unexpected_answer`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn source_projects(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<ApiJson<SourceProjectList>, Problem> {
    require_tenant_admin(&tx)?;
    let connection = connection_of(&mut tx, id).await?;
    // No transaction is held while the source answers.
    tx.commit().await?;
    let token = state
        .auth
        .cipher
        .decrypt(
            connection.id.as_bytes(),
            &connection.secret_ciphertext,
            &connection.secret_nonce,
        )
        .map_err(|e| Problem::internal(&e))?;
    let token = String::from_utf8(token).map_err(|e| Problem::internal(&e))?;
    let http =
        infra::http_client::HttpClient::new(state.imports.outbound()).map_err(|e| Problem::internal(&e))?;
    let system = system_view(&connection.system).into();
    let source = Source::new(system, http, &connection.site, &connection.login, &token);
    let account = source.account().await.map_err(|e| source_problem(&e))?;
    let projects = source.projects().await.map_err(|e| source_problem(&e))?;
    Ok(ApiJson(SourceProjectList {
        account,
        items: projects
            .into_iter()
            .map(|p| SourceProjectView {
                id: p.id,
                key: p.key,
                name: p.name,
            })
            .collect(),
    }))
}

// --- Imports ---------------------------------------------------------------

/// Where an import stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ImportState)]
pub enum StateView {
    /// The worker reads the source.
    Reading,
    /// Waits for its mapping.
    Mapping,
    /// The worker foresees what it would create: the dry run.
    Checking,
    /// The report of the dry run is ready: waits for the start.
    Checked,
    /// The worker creates the projects, the tickets and their links.
    Writing,
    Completed,
}

impl From<Stage> for StateView {
    fn from(state: Stage) -> Self {
        match state {
            Stage::Reading => Self::Reading,
            Stage::Mapping => Self::Mapping,
            Stage::Checking => Self::Checking,
            Stage::Checked => Self::Checked,
            Stage::Writing => Self::Writing,
            Stage::Completed => Self::Completed,
        }
    }
}

/// What an import run again does of a ticket changed on both sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ImportConflictRule)]
pub enum RuleView {
    /// Keeps the values here, until the source changes again.
    Keep,
    /// Replaces them by those of the source.
    Overwrite,
    /// Keeps the values here, and reports the ticket again the next time.
    Report,
}

impl From<ConflictRule> for RuleView {
    fn from(rule: ConflictRule) -> Self {
        match rule {
            ConflictRule::Keep => Self::Keep,
            ConflictRule::Overwrite => Self::Overwrite,
            ConflictRule::Report => Self::Report,
        }
    }
}

impl From<RuleView> for ConflictRule {
    fn from(rule: RuleView) -> Self {
        match rule {
            RuleView::Keep => Self::Keep,
            RuleView::Overwrite => Self::Overwrite,
            RuleView::Report => Self::Report,
        }
    }
}

/// What an import did, in figures.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportCounts)]
pub struct CountsView {
    created: i64,
    updated: i64,
    conflicts: i64,
    skipped: i64,
}

/// Where the tickets of a project of the source go: the project to create
/// (`key` and `name`) or the existing one (`projectId`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
#[schema(as = ImportProjectTarget, example = json!({"key": "SUP", "name": "Support"}))]
pub struct TargetBody {
    /// Of the project to create: its tickets keep their numbers.
    key: Option<String>,
    name: Option<String>,
    /// An existing project, which already uses the configuration of the
    /// import: the tickets are numbered after its own.
    project_id: Option<Uuid>,
}

/// A project an import reads.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportProject)]
pub struct ProjectView {
    /// Its id at the source.
    id: String,
    key: String,
    name: String,
    /// `null` until it is mapped.
    #[schema(required = true)]
    target: Option<TargetBody>,
    /// The project here its tickets go to, once it exists.
    #[schema(required = true)]
    project_id: Option<Uuid>,
    /// Only what changed at the source since is read, into the same project;
    /// `null` for the whole project.
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(required = true)]
    since: Option<OffsetDateTime>,
}

/// An import.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = Import)]
pub struct ImportView {
    id: Uuid,
    system: SystemView,
    site: String,
    /// `null` once the connection is removed.
    #[schema(required = true)]
    connection_id: Option<Uuid>,
    /// Name of who asked for it; `null` for someone no longer a member.
    #[schema(required = true)]
    requested_by: Option<String>,
    state: StateView,
    /// Why it stopped in its state, until resumed: a code such as
    /// `unauthorized`, `unavailable`, `config_draft`, `mapping_outdated`.
    #[schema(required = true, example = "unauthorized")]
    failure: Option<String>,
    /// The mapping can be changed: nothing was created yet.
    can_map: bool,
    /// Tickets handled in this state.
    done_count: i32,
    /// Tickets of the import; about, while it reads them.
    total_count: i32,
    projects: Vec<ProjectView>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(required = true)]
    completed_at: Option<OffsetDateTime>,
    /// The import this one runs again.
    #[schema(required = true)]
    previous_id: Option<Uuid>,
    conflict_rule: RuleView,
    /// Once completed.
    #[schema(required = true)]
    counts: Option<CountsView>,
    version: i64,
}

/// The imports of the organization.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = ImportList)]
pub struct ImportList {
    /// The last 100, newest first.
    items: Vec<ImportView>,
}

/// An import, with what it read, its mapping and its report.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportDetail)]
pub struct DetailView {
    import: ImportView,
    /// The configuration its projects use, once mapped.
    #[schema(required = true)]
    config_id: Option<Uuid>,
    /// What the tickets read use: complete once they all are.
    catalog: CatalogDoc,
    #[schema(required = true)]
    mapping: Option<MappingDoc>,
    /// Of the dry run, then of what was created.
    #[schema(required = true)]
    report: Option<ReportDoc>,
}

fn target_of(project: &repo::ImportProject) -> Option<TargetBody> {
    if project.creates_project {
        project.target_key.as_ref()?;
        Some(TargetBody {
            key: project.target_key.clone(),
            name: project.target_name.clone(),
            project_id: None,
        })
    } else {
        Some(TargetBody {
            project_id: Some(project.project_id?),
            ..TargetBody::default()
        })
    }
}

/// The views of `imports`, with their projects and who asked.
async fn views(tx: &mut TenantTx, imports: Vec<Import>) -> Result<Vec<ImportView>, Problem> {
    let ids: Vec<Uuid> = imports.iter().map(|i| i.id).collect();
    let people: Vec<Uuid> = imports.iter().filter_map(|i| i.requested_by).collect();
    let names = infra::audit::names(tx, &people).await?;
    let mut counts = repo::counts_of(tx, &ids).await?;
    let mut projects: BTreeMap<Uuid, Vec<ProjectView>> = BTreeMap::new();
    for (import, project) in repo::projects_of(tx, &ids).await? {
        projects.entry(import).or_default().push(ProjectView {
            target: target_of(&project),
            id: project.external_id,
            key: project.external_key,
            name: project.name,
            project_id: project.project_id,
            since: project.since,
        });
    }
    Ok(imports
        .into_iter()
        .map(|import| ImportView {
            id: import.id,
            system: system_view(&import.system),
            connection_id: import.connection_id,
            requested_by: import.requested_by.and_then(|id| names.get(&id).cloned()),
            state: import.state.into(),
            can_map: import.can_map(),
            failure: import.failure,
            done_count: import.done_count,
            total_count: import.total_count,
            projects: projects.remove(&import.id).unwrap_or_default(),
            site: import.site,
            created_at: import.created_at,
            completed_at: import.completed_at,
            previous_id: import.previous_id,
            conflict_rule: import.conflict_rule.into(),
            counts: counts.remove(&import.id).map(|c| CountsView {
                created: c.created,
                updated: c.updated,
                conflicts: c.conflicts,
                skipped: c.skipped,
            }),
            version: import.version,
        })
        .collect())
}

fn no_such_import() -> Problem {
    Problem::new(ErrorCode::NotFound).with_detail("no such import")
}

async fn import_of(tx: &mut TenantTx, id: Uuid) -> Result<Import, Problem> {
    repo::find(tx, id).await?.ok_or_else(no_such_import)
}

async fn detail(tx: &mut TenantTx, id: Uuid) -> Result<DetailView, Problem> {
    let import = import_of(tx, id).await?;
    let config_id = import.config_id;
    let contents = repo::contents(tx, id).await?.ok_or_else(no_such_import)?;
    let import = views(tx, vec![import]).await?.pop().ok_or_else(no_such_import)?;
    Ok(DetailView {
        import,
        config_id,
        catalog: contents.catalog,
        mapping: contents.mapping,
        report: contents.report,
    })
}

/// The import `id` as it is now, answered once the transaction is over.
async fn answer(mut tx: TenantTx, id: Uuid) -> Result<Response, Problem> {
    let view = detail(&mut tx, id).await?;
    tx.commit().await?;
    let version = view.import.version;
    Ok(with_etag(ApiJson(view), version))
}

/// An import to ask for.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    as = ImportInput,
    example = json!({
        "connectionId": "01933b2e-7c4a-7b9e-8f3d-2a6c5e1f0b9a",
        "projects": [{"id": "10000", "key": "SUP", "name": "Support"}]
    })
)]
pub struct ImportBody {
    connection_id: Uuid,
    /// 1 to 20 projects, as the connection lists them.
    projects: Vec<SourceProjectView>,
}

fn checked_projects(projects: &[SourceProjectView]) -> Result<Vec<SourceProject>, Problem> {
    let mut errors = Vec::new();
    if projects.is_empty() {
        errors.push(FieldError::new("projects", "required"));
    } else if projects.len() > domain::import::MAX_PROJECTS {
        errors.push(FieldError::new("projects", "too_many"));
    }
    let mut seen = BTreeSet::new();
    for (i, project) in projects.iter().enumerate() {
        let sized = |text: &str| (1..=255).contains(&text.chars().count());
        if !sized(&project.id) || !sized(&project.key) || !sized(&project.name) {
            errors.push(FieldError::new(format!("projects.{i}"), "length"));
        } else if !seen.insert(&project.id) {
            errors.push(FieldError::new(format!("projects.{i}"), "duplicate"));
        }
    }
    if !errors.is_empty() {
        return Err(Problem::validation(errors));
    }
    Ok(projects
        .iter()
        .map(|p| SourceProject {
            id: p.id.clone(),
            key: p.key.clone(),
            name: p.name.clone(),
        })
        .collect())
}

/// `GET /api/v1/imports`.
#[utoipa::path(
    get,
    path = "/imports",
    tag = TAG,
    security(("session" = [])),
    operation_id = "listImports",
    summary = "The imports of the organization",
    description = "Tenant admins only: the last 100, newest first. One left unfinished and untouched for 30 \
                   days is forgotten.",
    responses(
        (status = 200, description = "The imports", body = ImportList),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list(mut tx: TenantTx) -> Result<ApiJson<ImportList>, Problem> {
    require_tenant_admin(&tx)?;
    let imports = repo::list(&mut tx, None).await?;
    let items = views(&mut tx, imports).await?;
    tx.commit().await?;
    Ok(ApiJson(ImportList { items }))
}

/// `POST /api/v1/imports`: idempotent with `Idempotency-Key`.
#[utoipa::path(
    post,
    path = "/imports",
    tag = TAG,
    security(("session" = [])),
    operation_id = "createImport",
    summary = "Start reading projects of a source",
    description = "Tenant admins only. The worker reads the tickets of the projects; nothing is created in \
                   the organization before the import is mapped, checked and started.",
    params(("Idempotency-Key" = Option<String>, Header, description = "Unique key of this creation, 1 to 255 visible ASCII characters")),
    request_body = ImportBody,
    responses(
        (status = 201, description = "Reading", body = DetailView, headers(
            ("ETag" = String, description = "Version of the import"),
            ("Location" = String, description = "URL of the import"),
        )),
        (status = 400, description = "`validation_failed`: `connectionId` `not_found`, `projects` `required` or \
                                      `too_many`, `projects.{i}` `length` or `duplicate`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`idempotency_key.in_flight`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 422, description = "`Idempotency-Key` already used for another request", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiJson(body): ApiJson<ImportBody>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let account = tx.person()?;
    let key = match idempotency::start(&mut tx, &headers, &format!("POST {IMPORTS}"), &body).await? {
        Start::Proceed(key) => key,
        Start::Replay(response) => return Ok(response),
    };
    let projects = checked_projects(&body.projects)?;
    let connection = repo::connection(&mut tx, body.connection_id)
        .await?
        .ok_or_else(|| Problem::validation(vec![FieldError::new("connectionId", "not_found")]))?;
    let id = infra::id::new_id();
    repo::create(&mut tx, id, &connection, account, &projects).await?;
    tracing::info!(target: "audit", actor = %account, import = %id, site = %connection.site, projects = projects.len(), "import asked");
    let view = detail(&mut tx, id).await?;
    let version = view.import.version;
    let location = format!("{IMPORTS}/{id}");
    let response = idempotency::created(&mut tx, key.as_deref(), &view, location, version).await?;
    tx.commit().await?;
    Ok(response)
}

/// `GET /api/v1/imports/{id}`.
#[utoipa::path(
    get,
    path = "/imports/{id}",
    tag = TAG,
    security(("session" = [])),
    operation_id = "getImport",
    summary = "An import, with its mapping and its report",
    description = "Tenant admins only.",
    params(("id" = Uuid, Path, description = "Id of the import")),
    responses(
        (status = 200, description = "The import", body = DetailView, headers(
            ("ETag" = String, description = "Version of the import: progress does not change it"),
        )),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such import in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn read(tx: TenantTx, ApiPath(id): ApiPath<Uuid>) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    answer(tx, id).await
}

/// `DELETE /api/v1/imports/{id}`: requires `If-Match`.
#[utoipa::path(
    delete,
    path = "/imports/{id}",
    tag = TAG,
    security(("session" = [])),
    operation_id = "deleteImport",
    summary = "Give up an import",
    description = "Tenant admins only. Forgets what it read. The tickets created by one that stopped while \
                   writing stay, and another import skips them.",
    params(
        ("id" = Uuid, Path, description = "Id of the import"),
        ("If-Match" = String, Header, description = "ETag of the version being deleted, or `*`"),
    ),
    responses(
        (status = 204, description = "Forgotten"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such import in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`import.wrong_state`: writing, or completed", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The import changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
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
    repo::delete(&mut tx, id, if_match.versions())
        .await?
        .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %tx.account_id(), import = %id, "import given up");
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// --- Mapping ---------------------------------------------------------------

/// A configuration to propose a mapping to.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ImportProposalInput, example = json!({"configId": "01933b2e-7c4a-7b9e-8f3d-2a6c5e1f0b9a"}))]
pub struct ProposalBody {
    config_id: Uuid,
}

/// A status tickets can be mapped to.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportTargetStatus)]
pub struct TargetStatusView {
    id: Uuid,
    label_translations: BTreeMap<String, String>,
}

/// A type of ticket of the configuration, with the statuses of its workflow.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportTargetType)]
pub struct TargetTypeView {
    id: Uuid,
    label_translations: BTreeMap<String, String>,
    is_subtask: bool,
    statuses: Vec<TargetStatusView>,
}

/// A field of the configuration.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportTargetField)]
pub struct TargetFieldView {
    id: Uuid,
    label_translations: BTreeMap<String, String>,
    /// Ids of the fields of the source whose values it can hold.
    accepts: Vec<String>,
}

/// A mapping proposed, not saved, and what can be chosen instead.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportProposal)]
pub struct ProposalView {
    mapping: MappingDoc,
    /// Ids of the fields of the source that can be the start date.
    start_date_fields: Vec<String>,
    types: Vec<TargetTypeView>,
    fields: Vec<TargetFieldView>,
}

async fn content_of(tx: &mut TenantTx, config: Uuid) -> Result<Content, Problem> {
    Content::of_config(tx, config).await.map_err(|err| match err {
        ContentError::NotFound => Problem::validation(vec![FieldError::new("configId", "not_found")]),
        ContentError::Database(err) => err.into(),
    })
}

/// `POST /api/v1/imports/{id}/proposal`.
#[utoipa::path(
    post,
    path = "/imports/{id}/proposal",
    tag = TAG,
    security(("session" = [])),
    operation_id = "proposeImportMapping",
    summary = "Propose the mapping of an import to a configuration",
    description = "Tenant admins only. By names and categories for the types, statuses and fields, by email \
                   then name for people; for an import run again, what was chosen the last time first. Saves \
                   nothing.",
    params(("id" = Uuid, Path, description = "Id of the import")),
    request_body = ProposalBody,
    responses(
        (status = 200, description = "The proposal", body = ProposalView),
        (status = 400, description = "`validation_failed`: `configId` `not_found`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such import in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`import.wrong_state`: still reading, or started", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn propose(
    mut tx: TenantTx,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<ProposalBody>,
) -> Result<ApiJson<ProposalView>, Problem> {
    require_tenant_admin(&tx)?;
    let import = import_of(&mut tx, id).await?;
    if !import.can_map() {
        return Err(Problem::new(ErrorCode::ImportWrongState));
    }
    let content = content_of(&mut tx, body.config_id).await?;
    let contents = repo::contents(&mut tx, id).await?.ok_or_else(no_such_import)?;
    let catalog = domain::import::Catalog::from(contents.catalog);
    let mut mapping = repo::plan::propose(&mut tx, &catalog, &content).await?;
    if let (Some(saved), Some(_)) = (&contents.mapping, import.previous_id) {
        mapping = repo::plan::carry_over(&mut tx, mapping, &saved.into(), &content).await?;
    }
    tx.commit().await?;
    let accepts = |field: &TargetField<'_>| {
        catalog
            .fields
            .iter()
            .filter(|s| {
                s.kind
                    .is_some_and(|k| domain::import::is_compatible(k, field.kind))
            })
            .map(|s| s.id.clone())
            .collect()
    };
    Ok(ApiJson(ProposalView {
        mapping: MappingDoc::from(&mapping),
        start_date_fields: catalog
            .fields
            .iter()
            .filter(|s| {
                matches!(
                    s.kind,
                    Some(domain::fields::Kind::Date | domain::fields::Kind::DateTime)
                )
            })
            .map(|s| s.id.clone())
            .collect(),
        types: repo::plan::target_types(&content)
            .into_iter()
            .map(|t| TargetTypeView {
                id: Uuid::from_u128(t.id),
                label_translations: t.labels.clone(),
                is_subtask: t.is_subtask,
                statuses: t
                    .statuses
                    .into_iter()
                    .map(|s| TargetStatusView {
                        id: Uuid::from_u128(s.id),
                        label_translations: s.labels.clone(),
                    })
                    .collect(),
            })
            .collect(),
        fields: repo::plan::target_fields(&content)
            .iter()
            .map(|f| TargetFieldView {
                id: Uuid::from_u128(f.id),
                label_translations: f.labels.clone(),
                accepts: accepts(f),
            })
            .collect(),
    }))
}

/// The mapping of an import.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ImportMappingInput)]
pub struct MappingBody {
    /// The configuration of its projects.
    config_id: Uuid,
    /// Where each project goes, by its id at the source.
    projects: BTreeMap<String, TargetBody>,
    mapping: MappingDoc,
    /// For an import run again; absent keeps the current one.
    conflict_rule: Option<RuleView>,
}

fn checked_target(id: &str, target: TargetBody, errors: &mut Vec<FieldError>) -> Option<repo::ProjectTarget> {
    match (target.project_id, target.key, target.name) {
        (Some(project), None, None) => Some(repo::ProjectTarget::Existing(project)),
        (None, Some(key), Some(name)) => Some(repo::ProjectTarget::New {
            key: key.trim().to_owned(),
            name: name.trim().to_owned(),
        }),
        _ => {
            errors.push(FieldError::new(format!("projects.{id}"), "invalid"));
            None
        }
    }
}

/// `PUT /api/v1/imports/{id}/mapping`: requires `If-Match`.
#[utoipa::path(
    put,
    path = "/imports/{id}/mapping",
    tag = TAG,
    security(("session" = [])),
    operation_id = "saveImportMapping",
    summary = "Save the mapping of an import",
    description = "Tenant admins only, before the import creates anything. Every type and status must have a \
                   target; a field without one is left out, and the report says so. \
                   The dry run is to do again.",
    params(
        ("id" = Uuid, Path, description = "Id of the import"),
        ("If-Match" = String, Header, description = "ETag of the version being replaced, or `*`"),
    ),
    request_body = MappingBody,
    responses(
        (status = 200, description = "The import", body = DetailView, headers(
            ("ETag" = String, description = "New version of the import"),
        )),
        (status = 400, description = "`validation_failed`: `configId`, `projects.{id}`, `projects.{id}.key` \
                                      (`format`, `taken`, `duplicate`), `projects.{id}.name`, \
                                      `projects.{id}.projectId` (`not_found`, `archived`, \
                                      `other_configuration`, `duplicate`, `immutable`: \
                                      read again into the same project), `types.{id}`, \
                                      `types.{id}.statuses.{id}`, `fields.{id}`, `people.{id}`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such import in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`import.wrong_state`: still reading, or started", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The import changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn save_mapping(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<MappingBody>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let if_match = require_if_match(&headers)?;
    let import = import_of(&mut tx, id).await?;
    if !import.can_map() {
        return Err(Problem::new(ErrorCode::ImportWrongState));
    }
    let content = content_of(&mut tx, body.config_id).await?;
    let contents = repo::contents(&mut tx, id).await?.ok_or_else(no_such_import)?;
    let catalog = domain::import::Catalog::from(contents.catalog);
    let mapping = domain::import::Mapping::from(&body.mapping);
    let mut errors = repo::plan::validate(&mut tx, &mapping, &catalog, &content).await?;
    let mut targets = Vec::new();
    for (project, target) in body.projects {
        if let Some(target) = checked_target(&project, target, &mut errors) {
            targets.push((project, target));
        }
    }
    let projects = repo::projects(&mut tx, id).await?;
    let known: Vec<String> = errors.iter().map(|e| e.field.clone()).collect();
    errors.extend(
        repo::plan::validate_targets(&mut tx, body.config_id, &projects, &targets)
            .await?
            .into_iter()
            .filter(|e| !known.contains(&e.field)),
    );
    if !errors.is_empty() {
        return Err(Problem::validation(errors));
    }
    // As understood: an unknown priority is left out.
    let mapping = MappingDoc::from(&mapping);
    repo::save_mapping(
        &mut tx,
        id,
        if_match.versions(),
        body.config_id,
        &mapping,
        body.conflict_rule.map_or(import.conflict_rule, Into::into),
        &targets,
    )
    .await?
    .map_err(conflict_problem)?;
    answer(tx, id).await
}

// --- Running ---------------------------------------------------------------

/// `POST /api/v1/imports/{id}/check`: requires `If-Match`.
#[utoipa::path(
    post,
    path = "/imports/{id}/check",
    tag = TAG,
    security(("session" = [])),
    operation_id = "checkImport",
    summary = "Check what an import would create",
    description = "Tenant admins only. The dry run: the worker reports the tickets to create, those it would \
                   refuse and what each loses, and creates nothing.",
    params(
        ("id" = Uuid, Path, description = "Id of the import"),
        ("If-Match" = String, Header, description = "ETag of the version to check, or `*`"),
    ),
    responses(
        (status = 200, description = "Checking", body = DetailView, headers(
            ("ETag" = String, description = "New version of the import"),
        )),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such import in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`import.wrong_state`: not mapped yet, or started", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The import changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn check(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let if_match = require_if_match(&headers)?;
    repo::queue(
        &mut tx,
        id,
        if_match.versions(),
        &[Stage::Mapping, Stage::Checked],
        Stage::Checking,
    )
    .await?
    .map_err(conflict_problem)?;
    answer(tx, id).await
}

/// `POST /api/v1/imports/{id}/start`: requires `If-Match`.
#[utoipa::path(
    post,
    path = "/imports/{id}/start",
    tag = TAG,
    security(("session" = [])),
    operation_id = "startImport",
    summary = "Start an import that was checked",
    description = "Tenant admins only. The worker adds the missing fields to the configuration and publishes \
                   it, creates the projects, then the tickets and their links. Nobody is notified.",
    params(
        ("id" = Uuid, Path, description = "Id of the import"),
        ("If-Match" = String, Header, description = "ETag of the version to start, or `*`"),
    ),
    responses(
        (status = 200, description = "Writing", body = DetailView, headers(
            ("ETag" = String, description = "New version of the import"),
        )),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such import in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`import.wrong_state`: not checked", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The import changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn start(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let if_match = require_if_match(&headers)?;
    repo::queue(
        &mut tx,
        id,
        if_match.versions(),
        &[Stage::Checked],
        Stage::Writing,
    )
    .await?
    .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %tx.account_id(), import = %id, "import started");
    answer(tx, id).await
}

/// `POST /api/v1/imports/{id}/resume`: requires `If-Match`.
#[utoipa::path(
    post,
    path = "/imports/{id}/resume",
    tag = TAG,
    security(("session" = [])),
    operation_id = "resumeImport",
    summary = "Resume an import that stopped",
    description = "Tenant admins only. Goes on from where it stopped: nothing is created twice.",
    params(
        ("id" = Uuid, Path, description = "Id of the import"),
        ("If-Match" = String, Header, description = "ETag of the version to resume, or `*`"),
    ),
    responses(
        (status = 200, description = "Running again", body = DetailView, headers(
            ("ETag" = String, description = "New version of the import"),
        )),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such import in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`import.wrong_state`: it did not stop", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The import changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn resume(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let if_match = require_if_match(&headers)?;
    repo::resume(&mut tx, id, if_match.versions())
        .await?
        .map_err(conflict_problem)?;
    answer(tx, id).await
}

/// `POST /api/v1/imports/{id}/again`: idempotent with `Idempotency-Key`.
#[utoipa::path(
    post,
    path = "/imports/{id}/again",
    tag = TAG,
    security(("session" = [])),
    operation_id = "runImportAgain",
    summary = "Run a completed import again",
    description = "Tenant admins only. A new import of the same projects, with the same mapping: the worker \
                   reads the tickets created or changed at the source since the first one started. Those \
                   already here are updated; one changed here as well follows `conflictRule`. What was added \
                   to them comes whatever the rule, and nothing is deleted. It is then mapped, checked and \
                   started as any other.",
    params(
        ("id" = Uuid, Path, description = "Id of the completed import"),
        ("Idempotency-Key" = Option<String>, Header, description = "Unique key of this creation, 1 to 255 visible ASCII characters"),
    ),
    responses(
        (status = 201, description = "The new import, reading", body = DetailView, headers(
            ("ETag" = String, description = "Version of the import"),
            ("Location" = String, description = "URL of the import"),
        )),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such import in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`import.wrong_state`: not completed; `import.already_running`: another one \
                                      of this site is not over; `import.source_unreachable`, with an error on \
                                      `connection`: `connection_missing`, no connection leads to this site \
                                      any more; `idempotency.key_reused`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn again(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let account = tx.person()?;
    let asked = format!("POST {IMPORTS}/{id}/again");
    let replay = match idempotency::start(&mut tx, &headers, &asked, &id).await? {
        Start::Proceed(replay) => replay,
        Start::Replay(response) => return Ok(response),
    };
    let previous = import_of(&mut tx, id).await?;
    if previous.state != Stage::Completed {
        return Err(Problem::new(ErrorCode::ImportWrongState));
    }
    let connection = repo::connection_to(&mut tx, &previous).await?.ok_or_else(|| {
        Problem::new(ErrorCode::ImportSourceUnreachable)
            .with_errors(vec![FieldError::new("connection", "connection_missing")])
    })?;
    let new = infra::id::new_id();
    if !repo::create_again(&mut tx, new, &previous, &connection, account).await? {
        return Err(Problem::new(ErrorCode::ImportAlreadyRunning));
    }
    tracing::info!(target: "audit", actor = %account, import = %new, previous = %id, "import run again");
    let view = detail(&mut tx, new).await?;
    let version = view.import.version;
    let location = format!("{IMPORTS}/{new}");
    let response = idempotency::created(&mut tx, replay.as_deref(), &view, location, version).await?;
    tx.commit().await?;
    Ok(response)
}
