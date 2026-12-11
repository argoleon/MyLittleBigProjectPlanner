//! Versions and releases of a project (specification §6, L09-US06).
//!
//! Members who see a project read its versions, their progress by status
//! category and their release notes; those with `manage_versions` there
//! create, change, release, archive and delete them. Setting the versions a
//! ticket is to be delivered in takes `edit` on its project, like its other
//! fields, and is kept in its history.

use std::collections::HashMap;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use domain::permissions::Permission;
use domain::validation::FieldError;
use domain::versions::{
    self as rules, NoteTicket, NoteType, Progress, ReleaseRefusal, Status, Target, VersionFields,
};
use domain::workflows::Category;
use infra::nodes::Node;
use infra::uuid::Uuid;
use infra::versions::{self as repo, Version, VersionInput, WriteConflict};
use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use utoipa::{IntoParams, ToSchema};

use crate::etag::{etag, require_if_match};
use crate::extract::{AcceptLanguage, ApiJson, ApiPath, ApiQuery};
use crate::issue_changes::{locked, present, require_edit};
use crate::issues::{Content, TypeView, visible_issue};
use crate::nodes::{ensure_changeable, is_tenant_admin, visible_node};
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::roles::Language;
use crate::tenant::{AppState, TenantTx};

pub const TAG: &str = "versions";

/// Where a version stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = VersionStatus)]
pub enum StatusView {
    Unreleased,
    Released,
    Archived,
}

impl From<Status> for StatusView {
    fn from(status: Status) -> Self {
        match status {
            Status::Unreleased => Self::Unreleased,
            Status::Released => Self::Released,
            Status::Archived => Self::Archived,
        }
    }
}

fn status_of(version: &Version) -> Status {
    Status::parse(&version.status).unwrap_or_default()
}

/// How many of a version's tickets are in each status category.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = VersionProgress)]
pub struct ProgressView {
    #[schema(example = 4)]
    todo: u32,
    #[schema(example = 5)]
    in_progress: u32,
    #[schema(example = 18)]
    done: u32,
    #[schema(example = 27)]
    total: u32,
}

impl From<Progress> for ProgressView {
    fn from(p: Progress) -> Self {
        Self {
            todo: p.todo,
            in_progress: p.in_progress,
            done: p.done,
            total: p.total(),
        }
    }
}

/// A version of a project.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = Version)]
pub struct VersionView {
    id: Uuid,
    project_id: Uuid,
    #[schema(example = "2.1")]
    name: String,
    #[schema(required = true)]
    description: Option<String>,
    /// Planned while unreleased, actual once released; a local date.
    #[schema(required = true, value_type = Option<String>, format = Date, example = "2026-12-11")]
    release_date: Option<Date>,
    status: StatusView,
    /// When it was released; kept while archived.
    #[schema(required = true)]
    #[serde(with = "time::serde::rfc3339::option")]
    released_at: Option<OffsetDateTime>,
    progress: ProgressView,
    #[schema(example = 1)]
    version: i64,
}

fn version_view(version: Version, progress: Progress) -> VersionView {
    VersionView {
        status: status_of(&version).into(),
        progress: progress.into(),
        id: version.id,
        project_id: version.project_id,
        name: version.name,
        description: version.description,
        release_date: version.release_date,
        released_at: version.released_at,
        version: version.version,
    }
}

/// The versions of a project.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = VersionList)]
pub struct VersionListView {
    items: Vec<VersionView>,
    /// The member has `manage_versions` on the project.
    can_manage: bool,
}

/// A version a ticket is to be delivered in.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = VersionRef)]
pub struct VersionRefView {
    id: Uuid,
    #[schema(example = "2.1")]
    name: String,
    status: StatusView,
    #[schema(required = true, value_type = Option<String>, format = Date)]
    release_date: Option<Date>,
}

/// `?archived=` of a project's versions.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(rename_all = "camelCase")]
pub struct VersionListParams {
    /// The archived versions too (left out by default).
    pub archived: Option<bool>,
}

/// A new version.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = NewVersion, example = json!({"name": "2.1", "releaseDate": "2026-12-11"}))]
pub struct NewVersionBody {
    /// 1 to 100 characters, unique in the project whatever the case.
    name: String,
    /// 2,000 characters at most.
    #[serde(default)]
    description: Option<String>,
    /// The planned release date.
    #[serde(default)]
    #[schema(value_type = Option<String>, format = Date)]
    release_date: Option<Date>,
}

/// Changes to a version: only what is given changes.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = VersionChanges, example = json!({"releaseDate": "2027-01-15"}))]
pub struct VersionChangesBody {
    #[serde(default)]
    name: Option<String>,
    /// `null` removes it.
    #[serde(default, deserialize_with = "present")]
    #[schema(value_type = Option<String>)]
    description: Option<Option<String>>,
    /// `null` removes it (not on a released version).
    #[serde(default, deserialize_with = "present")]
    #[schema(value_type = Option<String>, format = Date)]
    release_date: Option<Option<Date>>,
    /// `true` archives it, `false` brings it back to what it was.
    #[serde(default)]
    archived: Option<bool>,
}

/// How a version is released.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = VersionRelease, example = json!({"releaseDate": "2026-12-11", "moveTo": "01933b2e-7c4a-7b9e-8f3d-2a6c5e1f0b9a"}))]
pub struct ReleaseBody {
    /// Today (in the tenant's time zone) when left out.
    #[serde(default)]
    #[schema(value_type = Option<String>, format = Date)]
    release_date: Option<Date>,
    /// Another unreleased version of the project, for its open tickets; left
    /// out, they stay in this one.
    #[serde(default)]
    move_to: Option<Uuid>,
}

/// The versions a ticket is to be delivered in.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = FixVersions, example = json!({"versionIds": ["01933b2e-7c4a-7b9e-8f3d-2a6c5e1f0b9a"]}))]
pub struct FixVersionsBody {
    /// Versions of the ticket's project, not archived unless it holds them
    /// already; none clears them.
    version_ids: Vec<Uuid>,
}

/// The fix versions of a ticket.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = FixVersionList)]
pub struct FixVersionsView {
    items: Vec<VersionRefView>,
}

/// A ticket of the release notes.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ReleaseNoteItem)]
pub struct NoteItemView {
    id: Uuid,
    #[schema(example = "PLAT-142")]
    key: String,
    summary: String,
}

/// The done tickets of one type.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ReleaseNoteGroup)]
pub struct NoteGroupView {
    #[serde(rename = "type")]
    issue_type: TypeView,
    items: Vec<NoteItemView>,
}

/// What a version delivers.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ReleaseNotes)]
pub struct NotesView {
    version: VersionView,
    /// The language of the type labels: `fr` or `en`.
    #[schema(example = "fr")]
    language: String,
    /// Its done tickets by type, in the order of the project's types.
    groups: Vec<NoteGroupView>,
    /// Its tickets not done.
    not_done: Vec<NoteItemView>,
    /// The groups as Markdown, to paste.
    markdown: String,
}

/// `?language=` of the release notes.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct NotesParams {
    /// `fr` or `en`; the reader's language when left out.
    pub language: Option<String>,
}

fn conflict_problem(conflict: WriteConflict) -> Problem {
    match conflict {
        WriteConflict::NotFound => Problem::new(ErrorCode::NotFound),
        WriteConflict::VersionMismatch => Problem::new(ErrorCode::PreconditionFailed),
        WriteConflict::NameTaken => {
            Problem::new(ErrorCode::VersionNameTaken).with_errors(vec![FieldError::new("name", "taken")])
        }
    }
}

fn with_etag(mut response: Response, version: i64) -> Response {
    response.headers_mut().insert(header::ETAG, etag(version));
    response
}

/// The project `id` if the member sees it; 404 for another node.
async fn project(state: &AppState, tx: &mut TenantTx, id: Uuid) -> Result<Node, Problem> {
    let node = visible_node(state, tx, id, "no such project").await?;
    if node.node_type == domain::hierarchy::NodeType::Project {
        Ok(node)
    } else {
        Err(Problem::new(ErrorCode::NotFound).with_detail("only projects have versions"))
    }
}

/// The version `id` and its project, if the member sees the project.
async fn visible_version(state: &AppState, tx: &mut TenantTx, id: Uuid) -> Result<(Version, Node), Problem> {
    let not_found = || Problem::new(ErrorCode::NotFound).with_detail("no such version");
    let version = repo::find(tx, id).await?.ok_or_else(not_found)?;
    let node = project(state, tx, version.project_id)
        .await
        .map_err(|_| not_found())?;
    Ok((version, node))
}

/// Whether the member has `manage_versions` on `project`.
pub(crate) async fn manages(state: &AppState, tx: &mut TenantTx, project: Uuid) -> Result<bool, Problem> {
    if is_tenant_admin(tx) {
        return Ok(true);
    }
    Ok(crate::permissions::effective(state, tx, Some(project))
        .await?
        .contains(Permission::ManageVersions))
}

async fn require_manage(state: &AppState, tx: &mut TenantTx, project: &Node) -> Result<(), Problem> {
    if !manages(state, tx, project.id).await? {
        return Err(
            Problem::new(ErrorCode::PermissionDenied).with_detail("missing permission: manage_versions")
        );
    }
    ensure_changeable(project)
}

/// The category of each status of `content`.
fn categories(content: &Content) -> HashMap<Uuid, Category> {
    content
        .workflows
        .statuses
        .iter()
        .map(|s| (s.item_id, Category::parse(&s.category).unwrap_or(Category::Todo)))
        .collect()
}

/// The progress of each of `versions`, from their tickets.
async fn progress_of(
    tx: &mut TenantTx,
    project: Uuid,
    versions: &[Uuid],
) -> Result<HashMap<Uuid, Progress>, Problem> {
    let tickets = repo::tickets_of(tx, versions).await?;
    if tickets.is_empty() {
        return Ok(HashMap::new());
    }
    let content = Content::of(tx, project).await?;
    let categories = categories(&content);
    let mut progress: HashMap<Uuid, Vec<Category>> = HashMap::new();
    for t in tickets {
        progress
            .entry(t.version_id)
            .or_default()
            .push(categories.get(&t.status_id).copied().unwrap_or(Category::Todo));
    }
    Ok(progress
        .into_iter()
        .map(|(id, c)| (id, Progress::of(c)))
        .collect())
}

async fn view_of(tx: &mut TenantTx, version: Version) -> Result<VersionView, Problem> {
    let progress = progress_of(tx, version.project_id, &[version.id]).await?;
    let p = progress.get(&version.id).copied().unwrap_or_default();
    Ok(version_view(version, p))
}

fn validate(name: &str, description: Option<&str>) -> Result<(), Problem> {
    rules::validate(&VersionFields { name, description }).map_err(Problem::validation)
}

/// `GET /api/v1/nodes/{id}/versions`.
#[utoipa::path(
    get,
    path = "/nodes/{id}/versions",
    tag = TAG,
    security(("session" = []), ("bearer" = ["tickets:read"])),
    operation_id = "listVersions",
    summary = "The versions of a project",
    description = "Members who see the project: its versions by release date (those without one \
                   last), the archived ones only if asked for, after the others; each with its \
                   tickets counted by status category.",
    params(("id" = Uuid, Path, description = "Id of the project"), VersionListParams),
    responses(
        (status = 200, description = "The versions", body = VersionListView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such project visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(params): ApiQuery<VersionListParams>,
) -> Result<ApiJson<VersionListView>, Problem> {
    let node = project(&state, &mut tx, id).await?;
    let versions = repo::of_project(&mut tx, node.id, params.archived.unwrap_or(false)).await?;
    let ids: Vec<Uuid> = versions.iter().map(|v| v.id).collect();
    let progress = progress_of(&mut tx, node.id, &ids).await?;
    let can_manage = manages(&state, &mut tx, node.id).await? && !node.archived;
    tx.commit().await?;
    Ok(ApiJson(VersionListView {
        items: versions
            .into_iter()
            .map(|v| {
                let p = progress.get(&v.id).copied().unwrap_or_default();
                version_view(v, p)
            })
            .collect(),
        can_manage,
    }))
}

/// `POST /api/v1/nodes/{id}/versions`.
#[utoipa::path(
    post,
    path = "/nodes/{id}/versions",
    tag = TAG,
    security(("session" = []), ("bearer" = ["tickets:write"])),
    operation_id = "createVersion",
    summary = "Create a version of a project",
    description = "Members with `manage_versions` on the project. It starts unreleased.",
    params(("id" = Uuid, Path, description = "Id of the project")),
    request_body = NewVersionBody,
    responses(
        (status = 201, description = "The version", body = VersionView),
        (status = 400, description = "`validation_failed`: `name` `required` or `too_long`, `description` `too_long`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`permission.denied`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such project visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`version.name_taken`, or `node.archived`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<NewVersionBody>,
) -> Result<Response, Problem> {
    let node = project(&state, &mut tx, id).await?;
    require_manage(&state, &mut tx, &node).await?;
    validate(&body.name, body.description.as_deref())?;
    let author = tx.account_id();
    let version = repo::insert(
        &mut tx,
        infra::id::new_id(),
        node.id,
        author,
        &VersionInput {
            name: &body.name,
            description: body.description.as_deref(),
            release_date: body.release_date,
        },
    )
    .await?
    .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %author, version = %version.id, project = %node.id, "version created");
    tx.commit().await?;
    let (version_id, etag_version) = (version.id, version.version);
    let mut response = (
        StatusCode::CREATED,
        ApiJson(version_view(version, Progress::default())),
    )
        .into_response();
    if let Ok(location) = format!("/api/v1/versions/{version_id}").parse() {
        response.headers_mut().insert(header::LOCATION, location);
    }
    Ok(with_etag(response, etag_version))
}

/// `GET /api/v1/versions/{id}`.
#[utoipa::path(
    get,
    path = "/versions/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["tickets:read"])),
    operation_id = "getVersion",
    summary = "Read a version",
    description = "Members who see its project.",
    params(("id" = Uuid, Path, description = "Id of the version")),
    responses(
        (status = 200, description = "The version", body = VersionView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such version visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn read(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Response, Problem> {
    let (version, _) = visible_version(&state, &mut tx, id).await?;
    let view = view_of(&mut tx, version).await?;
    tx.commit().await?;
    let v = view.version;
    Ok(with_etag(ApiJson(view).into_response(), v))
}

/// `PATCH /api/v1/versions/{id}`: requires `If-Match`.
#[utoipa::path(
    patch,
    path = "/versions/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["tickets:write"])),
    operation_id = "updateVersion",
    summary = "Change a version",
    description = "Members with `manage_versions` on its project: its name, description and release \
                   date; `archived` archives it (hidden from the pickers) or brings it back to \
                   released or unreleased, as it was.",
    params(
        ("id" = Uuid, Path, description = "Id of the version"),
        ("If-Match" = String, Header, description = "ETag of the version, or `*`"),
    ),
    request_body = VersionChangesBody,
    responses(
        (status = 200, description = "The version", body = VersionView),
        (status = 400, description = "`validation_failed`: `name`, `description`, or `releaseDate` `required` (released)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`permission.denied`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such version visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`version.name_taken`, or `node.archived`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "`precondition_failed`: the version changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`precondition_required`: `If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<VersionChangesBody>,
) -> Result<Response, Problem> {
    let (current, node) = visible_version(&state, &mut tx, id).await?;
    require_manage(&state, &mut tx, &node).await?;
    let if_match = require_if_match(&headers)?;
    let name = body.name.clone().unwrap_or_else(|| current.name.clone());
    let description = match &body.description {
        Some(d) => d.clone(),
        None => current.description.clone(),
    };
    validate(&name, description.as_deref())?;
    let release_date = body.release_date.unwrap_or(current.release_date);
    let status = status_of(&current);
    if release_date.is_none() && (status == Status::Released || current.released_at.is_some()) {
        return Err(Problem::validation(vec![FieldError::new(
            "releaseDate",
            "required",
        )]));
    }
    let new_status = match body.archived {
        Some(true) if status != Status::Archived => Some(Status::Archived),
        Some(false) if status == Status::Archived => Some(Status::unarchived(current.released_at.is_some())),
        _ => None,
    };
    let version = repo::update(
        &mut tx,
        id,
        if_match.versions(),
        &VersionInput {
            name: &name,
            description: description.as_deref(),
            release_date,
        },
        new_status.map(Status::as_str),
    )
    .await?
    .map_err(conflict_problem)?;
    let actor = tx.account_id();
    tracing::info!(target: "audit", actor = %actor, version = %id, "version changed");
    let view = view_of(&mut tx, version).await?;
    tx.commit().await?;
    let v = view.version;
    Ok(with_etag(ApiJson(view).into_response(), v))
}

/// `DELETE /api/v1/versions/{id}`: requires `If-Match`.
#[utoipa::path(
    delete,
    path = "/versions/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["tickets:write"])),
    operation_id = "deleteVersion",
    summary = "Delete a version",
    description = "Members with `manage_versions` on its project. Its tickets no longer have it.",
    params(
        ("id" = Uuid, Path, description = "Id of the version"),
        ("If-Match" = String, Header, description = "ETag of the version, or `*`"),
    ),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`permission.denied`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such version visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`node.archived`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "`precondition_failed`: the version changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`precondition_required`: `If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<StatusCode, Problem> {
    let (_, node) = visible_version(&state, &mut tx, id).await?;
    require_manage(&state, &mut tx, &node).await?;
    let if_match = require_if_match(&headers)?;
    repo::delete(&mut tx, id, if_match.versions())
        .await?
        .map_err(conflict_problem)?;
    let actor = tx.account_id();
    tracing::info!(target: "audit", actor = %actor, version = %id, "version deleted");
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Records on each ticket of `issues` that its fix versions went from
/// `old` to `new` (names), with its `issue.updated` event.
async fn record_fix_versions(
    tx: &mut TenantTx,
    issue: Uuid,
    key: &str,
    project: Uuid,
    old: &[(Uuid, String)],
    new: &[(Uuid, String)],
) -> Result<(), Problem> {
    let names = |list: &[(Uuid, String)]| list.iter().map(|(_, n)| n.clone()).collect::<Vec<_>>();
    let ids = |list: &[(Uuid, String)]| list.iter().map(|(id, _)| *id).collect::<Vec<_>>();
    crate::issue_history::record(
        tx,
        issue,
        &[infra::tickets::history::fix_versions(&names(old), &names(new))],
    )
    .await?;
    let actor = tx.account_id();
    infra::outbox::record(
        tx,
        &infra::outbox::Event {
            kind: "issue.updated",
            aggregate_type: "issue",
            aggregate_id: issue,
            payload: serde_json::json!({
                "key": key,
                "projectId": project,
                "changes": [{"field": "fixVersionIds", "old": ids(old), "new": ids(new)}],
            }),
            actor_id: Some(actor),
        },
    )
    .await?;
    Ok(())
}

/// `POST /api/v1/versions/{id}/release`: requires `If-Match`.
#[utoipa::path(
    post,
    path = "/versions/{id}/release",
    tag = TAG,
    security(("session" = []), ("bearer" = ["tickets:write"])),
    operation_id = "releaseVersion",
    summary = "Release a version",
    description = "Members with `manage_versions` on its project, while it is unreleased. Its open \
                   tickets (status not of the `done` category) go to `moveTo`, another unreleased \
                   version of the project, each change kept in their history; without `moveTo` they \
                   stay in it.",
    params(
        ("id" = Uuid, Path, description = "Id of the version"),
        ("If-Match" = String, Header, description = "ETag of the version, or `*`"),
    ),
    request_body = ReleaseBody,
    responses(
        (status = 200, description = "The version, released", body = VersionView),
        (status = 400, description = "`validation_failed`: `moveTo` `invalid` (not another unreleased version of the project)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`permission.denied`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such version visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`version.not_unreleased`, or `node.archived`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "`precondition_failed`: the version changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`precondition_required`: `If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn release(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<ReleaseBody>,
) -> Result<Response, Problem> {
    let (current, node) = visible_version(&state, &mut tx, id).await?;
    require_manage(&state, &mut tx, &node).await?;
    let if_match = require_if_match(&headers)?;
    let target = match body.move_to {
        Some(target) => Some(
            repo::find(&mut tx, target)
                .await?
                .ok_or_else(|| Problem::validation(vec![FieldError::new("moveTo", "invalid")]))?,
        ),
        None => None,
    };
    rules::check_release(
        current.id,
        current.project_id,
        status_of(&current),
        target.as_ref().map(|t| Target {
            id: t.id,
            project: t.project_id,
            status: status_of(t),
        }),
    )
    .map_err(|refusal| match refusal {
        ReleaseRefusal::NotUnreleased => Problem::new(ErrorCode::VersionNotUnreleased),
        ReleaseRefusal::BadTarget => Problem::validation(vec![FieldError::new("moveTo", "invalid")]),
    })?;
    let release_date = match body.release_date {
        Some(date) => date,
        None => infra::sprints::local_day(&mut tx, None).await?,
    };
    let released = repo::release(&mut tx, id, if_match.versions(), release_date)
        .await?
        .map_err(conflict_problem)?;
    let mut moved = 0;
    if let Some(target) = &target {
        let content = Content::of(&mut tx, node.id).await?;
        let categories = categories(&content);
        let open: Vec<_> = repo::tickets_of(&mut tx, &[id])
            .await?
            .into_iter()
            .filter(|t| categories.get(&t.status_id).copied() != Some(Category::Done))
            .collect();
        let issues: Vec<Uuid> = open.iter().map(|t| t.issue_id).collect();
        let before = held_by(&mut tx, &issues).await?;
        repo::move_tickets(&mut tx, &issues, id, target.id).await?;
        let after = held_by(&mut tx, &issues).await?;
        for ticket in &open {
            let none = Vec::new();
            record_fix_versions(
                &mut tx,
                ticket.issue_id,
                &ticket.key,
                ticket.project_id,
                before.get(&ticket.issue_id).unwrap_or(&none),
                after.get(&ticket.issue_id).unwrap_or(&none),
            )
            .await?;
        }
        moved = open.len();
    }
    let actor = tx.account_id();
    tracing::info!(target: "audit", actor = %actor, version = %id, moved, "version released");
    let view = view_of(&mut tx, released).await?;
    tx.commit().await?;
    let v = view.version;
    Ok(with_etag(ApiJson(view).into_response(), v))
}

/// The fix versions, ids and names, of each of `issues`.
async fn held_by(tx: &mut TenantTx, issues: &[Uuid]) -> Result<HashMap<Uuid, Vec<(Uuid, String)>>, Problem> {
    let mut held: HashMap<Uuid, Vec<(Uuid, String)>> = HashMap::new();
    for fv in repo::fix_versions_of(tx, issues).await? {
        held.entry(fv.issue_id)
            .or_default()
            .push((fv.version_id, fv.name));
    }
    Ok(held)
}

/// `POST /api/v1/versions/{id}/unrelease`: requires `If-Match`.
#[utoipa::path(
    post,
    path = "/versions/{id}/unrelease",
    tag = TAG,
    security(("session" = []), ("bearer" = ["tickets:write"])),
    operation_id = "unreleaseVersion",
    summary = "Bring a released version back to unreleased",
    description = "Members with `manage_versions` on its project, while it is released. Its release \
                   date stays, as planned.",
    params(
        ("id" = Uuid, Path, description = "Id of the version"),
        ("If-Match" = String, Header, description = "ETag of the version, or `*`"),
    ),
    responses(
        (status = 200, description = "The version, unreleased", body = VersionView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`permission.denied`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such version visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`version.not_released`, or `node.archived`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "`precondition_failed`: the version changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`precondition_required`: `If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn unrelease(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Response, Problem> {
    let (current, node) = visible_version(&state, &mut tx, id).await?;
    require_manage(&state, &mut tx, &node).await?;
    let if_match = require_if_match(&headers)?;
    if !rules::can_unrelease(status_of(&current)) {
        return Err(Problem::new(ErrorCode::VersionNotReleased));
    }
    let version = repo::unrelease(&mut tx, id, if_match.versions())
        .await?
        .map_err(conflict_problem)?;
    let actor = tx.account_id();
    tracing::info!(target: "audit", actor = %actor, version = %id, "version unreleased");
    let view = view_of(&mut tx, version).await?;
    tx.commit().await?;
    let v = view.version;
    Ok(with_etag(ApiJson(view).into_response(), v))
}

/// `GET /api/v1/versions/{id}/release-notes`.
#[utoipa::path(
    get,
    path = "/versions/{id}/release-notes",
    tag = TAG,
    security(("session" = []), ("bearer" = ["tickets:read"])),
    operation_id = "getReleaseNotes",
    summary = "The release notes of a version",
    description = "Members who see its project: its done tickets grouped by type (in the order of \
                   the project's types, labels in the language asked for), the tickets not done \
                   apart, and the groups as Markdown.",
    params(
        ("id" = Uuid, Path, description = "Id of the version"),
        NotesParams,
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels when `language` is left out"),
    ),
    responses(
        (status = 200, description = "The release notes", body = NotesView),
        (status = 400, description = "`validation_failed`: `language` `invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such version visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn release_notes(
    State(state): State<AppState>,
    mut tx: TenantTx,
    accept: AcceptLanguage,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(params): ApiQuery<NotesParams>,
) -> Result<ApiJson<NotesView>, Problem> {
    let language = match params.language.as_deref() {
        None => Language::of(&tx, &accept),
        Some(code) => Language::chosen(&tx, code)
            .ok_or_else(|| Problem::validation(vec![FieldError::new("language", "invalid")]))?,
    };
    let (version, node) = visible_version(&state, &mut tx, id).await?;
    let content = Content::of(&mut tx, node.id).await?;
    let categories = categories(&content);
    let tickets = repo::tickets_of(&mut tx, &[id]).await?;
    let progress = Progress::of(
        tickets
            .iter()
            .map(|t| categories.get(&t.status_id).copied().unwrap_or(Category::Todo)),
    );
    tx.commit().await?;
    let types: Vec<NoteType> = content
        .types
        .iter()
        .map(|t| NoteType {
            id: t.item_id.as_u128(),
            label: language
                .label(&t.label_translations)
                .unwrap_or_else(|| t.key.clone()),
        })
        .collect();
    let notes = rules::release_notes(
        tickets
            .into_iter()
            .map(|t| NoteTicket {
                done: categories.get(&t.status_id).copied() == Some(Category::Done),
                id: t.issue_id,
                key: t.key,
                number: t.key_number,
                summary: t.summary,
                type_id: t.type_id.as_u128(),
            })
            .collect(),
        &types,
        "—",
    );
    let markdown = rules::markdown(&version.name, &notes);
    let item = |t: NoteTicket<Uuid>| NoteItemView {
        id: t.id,
        key: t.key,
        summary: t.summary,
    };
    Ok(ApiJson(NotesView {
        language: language.locale().to_owned(),
        markdown,
        groups: notes
            .groups
            .into_iter()
            .map(|g| NoteGroupView {
                issue_type: language.type_of(&content, Uuid::from_u128(g.type_id)),
                items: g.tickets.into_iter().map(item).collect(),
            })
            .collect(),
        not_done: notes.not_done.into_iter().map(item).collect(),
        version: version_view(version, progress),
    }))
}

/// The fix versions of each of `issues`, as the ticket views show them.
pub(crate) async fn refs_of(
    tx: &mut TenantTx,
    issues: &[Uuid],
) -> Result<HashMap<Uuid, Vec<VersionRefView>>, Problem> {
    let mut refs: HashMap<Uuid, Vec<VersionRefView>> = HashMap::new();
    for fv in repo::fix_versions_of(tx, issues).await? {
        refs.entry(fv.issue_id).or_default().push(VersionRefView {
            id: fv.version_id,
            name: fv.name,
            status: Status::parse(&fv.status).unwrap_or_default().into(),
            release_date: fv.release_date,
        });
    }
    Ok(refs)
}

/// `PUT /api/v1/issues/{idOrKey}/fix-versions`.
#[utoipa::path(
    put,
    path = "/issues/{idOrKey}/fix-versions",
    tag = TAG,
    security(("session" = []), ("bearer" = ["tickets:write"])),
    operation_id = "setFixVersions",
    summary = "Set the versions a ticket is to be delivered in",
    description = "Members with `edit` on its project. Versions of its project only, several at once \
                   (a fix and its backport); an archived one only if the ticket holds it already. \
                   The change is kept in its history.",
    params(("idOrKey" = String, Path, description = "Id, key or former key of the ticket")),
    request_body = FixVersionsBody,
    responses(
        (status = 200, description = "Its fix versions", body = FixVersionsView),
        (status = 400, description = "`validation_failed`: `versionIds` `not_found` or `archived`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`permission.denied`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such ticket visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`node.archived`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn set_fix_versions(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiPath(id_or_key): ApiPath<String>,
    ApiJson(body): ApiJson<FixVersionsBody>,
) -> Result<ApiJson<FixVersionsView>, Problem> {
    let (issue, project) = visible_issue(&state, &mut tx, &id_or_key).await?;
    require_edit(&state, &mut tx, project.id).await?;
    ensure_changeable(&project)?;
    // Serializes the changes of the ticket.
    let issue = locked(&mut tx, issue.id, None).await?;
    let mut wanted = body.version_ids.clone();
    wanted.sort_unstable();
    wanted.dedup();
    let found = repo::find_many(&mut tx, &wanted).await?;
    if found.len() != wanted.len() {
        return Err(Problem::validation(vec![FieldError::new(
            "versionIds",
            "not_found",
        )]));
    }
    let before = held_by(&mut tx, &[issue.id])
        .await?
        .remove(&issue.id)
        .unwrap_or_default();
    let held: Vec<Uuid> = before.iter().map(|(id, _)| *id).collect();
    let checked: Vec<(Uuid, Uuid, Status)> =
        found.iter().map(|v| (v.id, v.project_id, status_of(v))).collect();
    rules::check_fix_versions(project.id, &checked, &held).map_err(|e| Problem::validation(vec![e]))?;
    repo::set_fix_versions(&mut tx, issue.id, &wanted).await?;
    let after = held_by(&mut tx, &[issue.id])
        .await?
        .remove(&issue.id)
        .unwrap_or_default();
    let mut old_ids = held.clone();
    old_ids.sort_unstable();
    if old_ids != wanted {
        record_fix_versions(&mut tx, issue.id, &issue.key, project.id, &before, &after).await?;
        let actor = tx.account_id();
        tracing::info!(target: "audit", actor = %actor, issue = %issue.id, versions = wanted.len(), "fix versions set");
    }
    let items = refs_of(&mut tx, &[issue.id])
        .await?
        .remove(&issue.id)
        .unwrap_or_default();
    tx.commit().await?;
    Ok(ApiJson(FixVersionsView { items }))
}
