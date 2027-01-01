//! Requests on a portal (L13-US03): a signed-in requester submits a request
//! from the form of a request type, which creates a ticket in the portal's
//! project with them as its reporter; then follows the tickets they
//! reported there, with the public label of their status, their public
//! comments and their attachments, and comments and attaches files in turn.
//!
//! A requester reaches a ticket only through a portal whose project holds
//! it, and only if they reported it ([`domain::portals::reaches_request`]):
//! never through their permissions on projects. Internal comments never
//! leave the application. Requests without an account and their tracking
//! links are in [`crate::anonymous_requests`] (L13-US05).

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::audit::Origin;
use domain::comments::Visibility;
use domain::issues::Priority;
use domain::request_types::{Builtin, FieldRef, Submitted, check_submission, effective, public_status_label};
use domain::validation::FieldError;
use domain::workflows::Category;
use infra::attachments::Attachment;
use infra::comments::{Comment, Source};
use infra::issues::{self as issues_repo, Issue};
use infra::portals::Portal;
use infra::request_types as request_types_repo;
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use utoipa::ToSchema;

use crate::extract::{AcceptLanguage, ApiJson, ApiPath, ApiQuery};
use crate::idempotency::{self, Start};
use crate::issue_attachments::{
    NewAttachmentBody, StatusView as AttachmentStatusView, Uploader, announce, attachment_of, browser_host,
    complete, download_url, redirect, storage_of,
};
use crate::issues::{Creation, ListParams, PriorityView, insert};
use crate::pagination::{PageParams, encode_cursor};
use crate::portals::{TAG, open};
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::request_types::{Config, localized};
use crate::roles::Language;
use crate::tenant::{AppState, PortalTx};
use crate::workflows::CategoryView;

type Labels = BTreeMap<String, String>;

/// A request submitted on a portal.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    as = NewPortalRequestBody,
    example = json!({
        "requestTypeId": "01933b2e-7c4a-7b9e-8f3d-2a6c5e1f0b9a",
        "summary": "I cannot open my mailbox",
        "description": {"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "Since this morning."}]}]},
        "fields": {}
    })
)]
pub struct NewRequestBody {
    /// A request type of the portal.
    request_type_id: Uuid,
    /// 1 to 255 characters.
    summary: String,
    /// A rich text document (Tiptap JSON), if the form holds the description.
    #[serde(default)]
    description: Option<serde_json::Value>,
    /// If the form holds the priority; `medium` otherwise.
    #[serde(default)]
    priority: Option<PriorityView>,
    /// If the form holds the due date.
    #[serde(default)]
    due_date: Option<Date>,
    /// Values of the configuration fields the form holds, by field id, as
    /// the field takes them.
    #[serde(default)]
    fields: BTreeMap<Uuid, serde_json::Value>,
}

/// A comment of a requester.
#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = PortalCommentBody)]
pub struct CommentBody {
    /// A rich text document (Tiptap JSON), without mentions.
    pub(crate) content: serde_json::Value,
}

/// Where a request stands, as requesters see it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalRequestStatus)]
pub struct StatusView {
    /// The public label of its status, never its internal name.
    #[schema(example = "In progress")]
    label: String,
    category: CategoryView,
}

/// A request in the list of a requester's requests.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalRequestSummary)]
pub struct SummaryView {
    #[schema(example = "SUP-42")]
    key: String,
    summary: String,
    status: StatusView,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    updated_at: OffsetDateTime,
}

/// A page of a requester's requests, newest first.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalRequestPage)]
pub struct RequestPage {
    items: Vec<SummaryView>,
    /// None on the last page.
    #[schema(required = true)]
    next_cursor: Option<String>,
}

/// A public comment of a request.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalComment)]
pub struct CommentView {
    id: Uuid,
    /// None: an erased account.
    #[schema(required = true)]
    author: Option<String>,
    /// Written by the requester reading.
    mine: bool,
    /// Sanitized HTML.
    html: String,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
}

/// A file attached to a request.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalAttachment)]
pub struct AttachmentView {
    id: Uuid,
    name: String,
    /// In bytes.
    size: i64,
    media_type: String,
    status: AttachmentStatusView,
    /// Uploaded by the requester reading.
    mine: bool,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
}

/// A file announced, and where to upload it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalAttachmentUpload)]
pub struct UploadView {
    attachment: AttachmentView,
    /// `PUT` the file here, with its exact size, within 15 minutes.
    upload_url: String,
}

/// A request of the requester reading, with its public comments.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalRequest)]
pub struct RequestView {
    #[schema(example = "SUP-42")]
    key: String,
    summary: String,
    /// Sanitized HTML of the description.
    #[schema(required = true)]
    description_html: Option<String>,
    status: StatusView,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    updated_at: OffsetDateTime,
    /// Public comments only, oldest first.
    comments: Vec<CommentView>,
    /// Files uploaded, oldest first, with their scan status.
    attachments: Vec<AttachmentView>,
}

/// The requester signed in on the portal; `portal.sign_in_required`
/// without one (requests without an account come with L13-US05).
fn requester(tx: &PortalTx) -> Result<Uuid, Problem> {
    tx.member()
        .map(|m| m.account_id)
        .ok_or_else(|| Problem::new(ErrorCode::PortalSignInRequired))
}

/// The comment `content` of a requester: a rich text document, not empty,
/// without mentions (requesters do not see the team's names).
pub(crate) fn requester_doc(content: &serde_json::Value) -> Result<domain::rich_text::Doc, Problem> {
    let doc = infra::rich_text::parse(content)
        .map_err(|_| Problem::validation(vec![FieldError::new("content", "invalid")]))?;
    doc.validate()
        .map_err(|refusal| Problem::validation(vec![FieldError::new("content", refusal.code())]))?;
    if doc.is_empty() {
        return Err(Problem::validation(vec![FieldError::new("content", "required")]));
    }
    if !doc.mentions().is_empty() {
        return Err(Problem::validation(vec![FieldError::new(
            "content",
            "mentions_not_allowed",
        )]));
    }
    Ok(doc)
}

/// 409 `node.archived` when the portal's project takes no more changes.
pub(crate) fn ensure_open(portal: &Portal) -> Result<(), Problem> {
    if domain::hierarchy::accepts_changes(portal.project.archived) {
        Ok(())
    } else {
        Err(Problem::new(ErrorCode::NodeArchived))
    }
}

/// The request `key` (or former key) of `account` on `portal`; 404 for any
/// other ticket, as for one that does not exist.
async fn request_of(tx: &mut PortalTx, portal: &Portal, account: Uuid, key: &str) -> Result<Issue, Problem> {
    let not_found = || Problem::new(ErrorCode::NotFound).with_detail("no such request");
    let id = issues_repo::id_of_key(tx, key).await?.ok_or_else(not_found)?;
    let issue = issues_repo::find(tx, id).await?.ok_or_else(not_found)?;
    if domain::portals::reaches_request(
        issue.project_id.as_u128(),
        issue.reporter_id.map(|r| r.as_u128()),
        portal.project.id.as_u128(),
        account.as_u128(),
    ) {
        Ok(issue)
    } else {
        Err(not_found())
    }
}

/// Reads the public labels of the statuses of a portal.
pub(crate) struct Statuses {
    config: Config,
    portal_labels: BTreeMap<Uuid, Labels>,
}

impl Statuses {
    pub(crate) async fn of(tx: &mut infra::sqlx::PgConnection, portal: &Portal) -> Result<Self, Problem> {
        let config = Config::of(tx, portal).await?;
        let portal_labels = request_types_repo::status_labels(tx, portal.id).await?;
        Ok(Self {
            config,
            portal_labels,
        })
    }

    fn view(&self, language: &Language, status_id: Uuid) -> StatusView {
        let empty = Labels::new();
        let status = self
            .config
            .content
            .workflows
            .statuses
            .iter()
            .find(|s| s.item_id == status_id);
        let category = status
            .and_then(|s| Category::parse(&s.category))
            .unwrap_or(Category::Todo);
        let own = self.portal_labels.get(&status_id).unwrap_or(&empty);
        let configuration = status.map_or(&empty, |s| &s.portal_label_translations);
        StatusView {
            label: public_status_label(
                own,
                configuration,
                category,
                language.locale(),
                language.fallback(),
            )
            .to_owned(),
            category: CategoryView::of(category.as_str()),
        }
    }
}

/// The attachment `id` of `issue` the portal shows, a public one; 404
/// otherwise.
pub(crate) async fn shown_attachment_of(
    tx: &mut infra::sqlx::PgConnection,
    issue: &Issue,
    id: Uuid,
    lock: bool,
) -> Result<Attachment, Problem> {
    let attachment = attachment_of(tx, issue, id, lock).await?;
    if attachment.visibility.on_portal() {
        Ok(attachment)
    } else {
        Err(Problem::new(ErrorCode::NotFound).with_detail("no such attachment"))
    }
}

/// Who reads a request on the portal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Viewer {
    /// The requester signed in.
    Account(Uuid),
    /// A requester without an account, through a tracking link.
    Requester(Uuid),
}

impl Viewer {
    fn wrote(self, comment: &Comment) -> bool {
        match self {
            Self::Account(account) => comment.author_id == Some(account),
            // Written through the link, attached to an account since or not.
            Self::Requester(requester) => comment.anonymous_requester_id == Some(requester),
        }
    }

    fn uploaded(self, attachment: &Attachment) -> bool {
        match self {
            Self::Account(account) => attachment.uploaded_by == Some(account),
            // Files come from accounts only.
            Self::Requester(_) => false,
        }
    }
}

pub(crate) fn comment_view(comment: Comment, viewer: Viewer) -> CommentView {
    CommentView {
        id: comment.id,
        mine: viewer.wrote(&comment),
        // A requester without an account goes by their email, if not erased.
        author: comment
            .author_name
            .or(comment.external_author)
            .or(comment.anonymous_requester_email),
        html: comment.content_html.unwrap_or_default(),
        created_at: comment.created_at,
    }
}

fn attachment_view(attachment: Attachment, viewer: Viewer) -> AttachmentView {
    AttachmentView {
        id: attachment.id,
        mine: viewer.uploaded(&attachment),
        name: attachment.name,
        size: attachment.size,
        media_type: attachment.media_type,
        status: attachment.status.into(),
        created_at: attachment.created_at,
    }
}

pub(crate) async fn request_view(
    tx: &mut infra::sqlx::PgConnection,
    statuses: &Statuses,
    language: &Language,
    issue: Issue,
    viewer: Viewer,
) -> Result<RequestView, Problem> {
    let comments = infra::comments::of_issue(tx, issue.id, true).await?;
    let attachments = infra::attachments::of_issue(tx, issue.id).await?;
    let description_html = issue
        .description
        .as_ref()
        .and_then(|json| infra::rich_text::parse(json).ok())
        .filter(|doc| !doc.is_empty())
        .map(|doc| doc.to_html());
    Ok(RequestView {
        status: statuses.view(language, issue.status_id),
        key: issue.key,
        summary: issue.summary,
        description_html,
        created_at: issue.created_at,
        updated_at: issue.updated_at,
        comments: comments
            .into_iter()
            .filter(|c| c.deleted_at.is_none())
            .map(|c| comment_view(c, viewer))
            .collect(),
        // Public ones only: a member's files stay internal until made public.
        attachments: attachments
            .into_iter()
            .filter(|a| a.visibility.on_portal())
            .map(|a| attachment_view(a, viewer))
            .collect(),
    })
}

/// What `body` fills in, and the description it holds once read.
fn submitted(body: &NewRequestBody, errors: &mut Vec<FieldError>) -> (Submitted, Option<serde_json::Value>) {
    let mut given = BTreeSet::new();
    if !body.summary.trim().is_empty() {
        given.insert(FieldRef::Builtin(Builtin::Summary));
    }
    let description = match &body.description {
        None => None,
        Some(json) => infra::tickets::read_description(json).unwrap_or_else(|e| {
            errors.push(e);
            None
        }),
    };
    if description.is_some() {
        given.insert(FieldRef::Builtin(Builtin::Description));
    }
    if body.priority.is_some() {
        given.insert(FieldRef::Builtin(Builtin::Priority));
    }
    if body.due_date.is_some() {
        given.insert(FieldRef::Builtin(Builtin::DueDate));
    }
    for (id, json) in &body.fields {
        if infra::fields::value_of(json).is_some_and(|v| !v.is_empty()) {
            given.insert(FieldRef::Custom(id.as_u128()));
        }
    }
    (Submitted { given }, description)
}

/// The path of a field of the request body.
fn path_of(field: FieldRef) -> String {
    match field {
        FieldRef::Builtin(Builtin::Summary) => "summary".to_owned(),
        FieldRef::Builtin(Builtin::Description) => "description".to_owned(),
        FieldRef::Builtin(Builtin::Priority) => "priority".to_owned(),
        FieldRef::Builtin(Builtin::DueDate) => "dueDate".to_owned(),
        FieldRef::Custom(id) => format!("fields.{}", Uuid::from_u128(id)),
    }
}

/// Creates the ticket of the request `body` on `portal`, whose project still
/// takes changes, with `reporter` as its reporter (none: a request without
/// an account): the form of its request type, resolved against the project
/// configuration as it is now, says which fields it takes and which are
/// required; the ticket's own rules then apply.
pub(crate) async fn create(
    conn: &mut infra::sqlx::PgConnection,
    portal: &Portal,
    statuses: &Statuses,
    body: &NewRequestBody,
    reporter: Option<Uuid>,
) -> Result<Issue, Problem> {
    let unknown_type = || Problem::validation(vec![FieldError::new("requestTypeId", "not_found")]);
    let request_type = request_types_repo::find(conn, portal.id, body.request_type_id)
        .await?
        .ok_or_else(unknown_type)?;
    let fields = statuses.config.fields();
    let empty = Labels::new();
    let form = effective(
        &request_type.items,
        statuses.config.type_info(request_type.issue_type_id),
        &fields,
        &empty,
    )
    .map_err(|_| Problem::validation(vec![FieldError::new("requestTypeId", "unavailable")]))?;
    let mut errors = Vec::new();
    let (given, description) = submitted(body, &mut errors);
    errors.extend(
        check_submission(&form, &given)
            .into_iter()
            .map(|(field, code)| FieldError::new(path_of(field), code)),
    );
    let author = infra::audit::Author {
        actor_id: reporter,
        origin: Origin::Portal,
    };
    let issue = insert(
        conn,
        &statuses.config.content,
        author,
        &Creation {
            project_id: portal.project.id,
            project_key: &portal.project.key,
            type_id: request_type.issue_type_id,
            summary: &body.summary,
            description: description.as_ref(),
            priority: body.priority.map_or(Priority::default(), Priority::from),
            parent_id: None,
            parent: None,
            reporter_id: reporter,
            assignee_id: None,
            start_date: None,
            due_date: body.due_date,
            fields: &body.fields,
        },
        errors,
    )
    .await?;
    // Its requester hears of it through this portal (L13-US06).
    infra::portal_emails::set_portal(conn, issue.id, portal.id).await?;
    Ok(issue)
}

/// `POST /api/v1/portal/{slug}/requests`: idempotent with `Idempotency-Key`.
#[utoipa::path(
    post,
    path = "/portal/{slug}/requests",
    tag = TAG,
    operation_id = "submitPortalRequest",
    security(("session" = [])),
    summary = "Submit a request on a portal",
    description = "A requester signed in who gets into the portal (see `getPortalSite`). Creates a ticket \
                   of the request type's issue type in the portal's project, with the requester as its \
                   reporter: the form, resolved against the project configuration as it is now, says \
                   which fields it takes and which are required; the ticket's own rules then apply. \
                   Recorded in its history with the origin `portal`; writes `issue.created` to the event \
                   outbox.",
    params(
        ("slug" = String, Path, description = "Slug of the portal"),
        ("Idempotency-Key" = Option<String>, Header, description = "Unique key of this submission, 1 to 255 visible ASCII characters"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    request_body = NewRequestBody,
    responses(
        (status = 201, description = "Submitted", body = RequestView, headers(
            ("Location" = String, description = "URL of the request, by its key"),
        )),
        (status = 400, description = "`validation_failed`: `requestTypeId` (`not_found`, `unavailable`), `summary`, `description`, `priority`, `dueDate` or `fields.{id}` (`required`, `not_offered`, or a value code)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`portal.sign_in_required`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`portal.access_denied`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal, or not published", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`node.archived`, or `idempotency_key.in_flight`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 422, description = "`Idempotency-Key` already used for another request", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn submit(
    mut tx: PortalTx,
    accept: AcceptLanguage,
    headers: HeaderMap,
    ApiPath(slug): ApiPath<String>,
    ApiJson(body): ApiJson<NewRequestBody>,
) -> Result<Response, Problem> {
    let portal = open(&mut tx, &slug).await?;
    let account = requester(&tx)?;
    let operation = format!("POST /api/v1/portal/{slug}/requests");
    let idempotency_key = match idempotency::start(&mut tx, &headers, &operation, &body).await? {
        Start::Proceed(key) => key,
        Start::Replay(response) => return Ok(response),
    };
    ensure_open(&portal)?;
    let statuses = Statuses::of(&mut tx, &portal).await?;
    let issue = create(&mut tx, &portal, &statuses, &body, Some(account)).await?;
    tracing::info!(target: "audit", actor = %account, issue = %issue.id, portal = %portal.id, "request submitted");
    let language = Language::negotiated(tx.default_locale(), &accept);
    let location = format!("/api/v1/portal/{slug}/requests/{}", issue.key);
    let version = issue.version;
    let view = request_view(&mut tx, &statuses, &language, issue, Viewer::Account(account)).await?;
    let response =
        idempotency::created(&mut tx, idempotency_key.as_deref(), &view, location, version).await?;
    tx.commit().await?;
    Ok(localized(&language, response))
}

/// `GET /api/v1/portal/{slug}/requests`.
#[utoipa::path(
    get,
    path = "/portal/{slug}/requests",
    tag = TAG,
    operation_id = "listPortalRequests",
    security(("session" = [])),
    summary = "The requests of the requester signed in",
    description = "The tickets the requester reported in the portal's project, newest first, with the \
                   public label of their status.",
    params(
        ("slug" = String, Path, description = "Slug of the portal"),
        ListParams,
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    responses(
        (status = 200, description = "A page of requests", body = RequestPage),
        (status = 400, description = "Invalid `limit` or `cursor`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`portal.sign_in_required`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`portal.access_denied`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal, or not published", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list(
    mut tx: PortalTx,
    accept: AcceptLanguage,
    ApiPath(slug): ApiPath<String>,
    ApiQuery(params): ApiQuery<ListParams>,
) -> Result<Response, Problem> {
    let portal = open(&mut tx, &slug).await?;
    let account = requester(&tx)?;
    let (limit, after) = PageParams {
        limit: params.limit,
        cursor: params.cursor,
    }
    .resolve()?;
    let statuses = Statuses::of(&mut tx, &portal).await?;
    let page = issues_repo::reported_in(&mut tx, portal.project.id, account, after, limit).await?;
    let language = Language::negotiated(tx.default_locale(), &accept);
    tx.commit().await?;
    let items = page
        .items
        .into_iter()
        .map(|issue| SummaryView {
            status: statuses.view(&language, issue.status_id),
            key: issue.key,
            summary: issue.summary,
            created_at: issue.created_at,
            updated_at: issue.updated_at,
        })
        .collect();
    Ok(localized(
        &language,
        ApiJson(RequestPage {
            items,
            next_cursor: page.next.map(encode_cursor),
        }),
    ))
}

/// `GET /api/v1/portal/{slug}/requests/{key}`.
#[utoipa::path(
    get,
    path = "/portal/{slug}/requests/{key}",
    tag = TAG,
    operation_id = "getPortalRequest",
    security(("session" = [])),
    summary = "A request of the requester signed in",
    description = "One of the tickets the requester reported in the portal's project, by its key or a \
                   former key: the public label of its status, its public comments (never the internal \
                   ones) and its attachments.",
    params(
        ("slug" = String, Path, description = "Slug of the portal"),
        ("key" = String, Path, description = "Key of the ticket (`SUP-42`)"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    responses(
        (status = 200, description = "The request", body = RequestView),
        (status = 401, description = "`portal.sign_in_required`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`portal.access_denied`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal, or no such request of the requester", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn read(
    mut tx: PortalTx,
    accept: AcceptLanguage,
    ApiPath((slug, key)): ApiPath<(String, String)>,
) -> Result<Response, Problem> {
    let portal = open(&mut tx, &slug).await?;
    let account = requester(&tx)?;
    let issue = request_of(&mut tx, &portal, account, &key).await?;
    let statuses = Statuses::of(&mut tx, &portal).await?;
    let language = Language::negotiated(tx.default_locale(), &accept);
    let view = request_view(&mut tx, &statuses, &language, issue, Viewer::Account(account)).await?;
    tx.commit().await?;
    Ok(localized(&language, ApiJson(view)))
}

/// `POST /api/v1/portal/{slug}/requests/{key}/comments`.
#[utoipa::path(
    post,
    path = "/portal/{slug}/requests/{key}/comments",
    tag = TAG,
    operation_id = "commentPortalRequest",
    security(("session" = [])),
    summary = "Comment on a request",
    description = "The requester who reported it, whatever its status: a public comment, seen by the team \
                   and on the portal. Mentions are refused. Has the requester follow the ticket, records \
                   it in its history with the origin `portal` and writes `comment.created` to the event \
                   outbox.",
    params(
        ("slug" = String, Path, description = "Slug of the portal"),
        ("key" = String, Path, description = "Key of the ticket (`SUP-42`)"),
        ("Idempotency-Key" = Option<String>, Header, description = "Unique key of this creation, 1 to 255 visible ASCII characters"),
    ),
    request_body = CommentBody,
    responses(
        (status = 201, description = "The comment", body = CommentView),
        (status = 400, description = "`validation_failed`: `content` (`required`, `invalid`, `mentions_not_allowed`, or a rich text code); `idempotency_key.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`portal.sign_in_required`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`portal.access_denied`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal, or no such request of the requester", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`node.archived`, or `idempotency_key.in_flight`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 422, description = "`idempotency_key.reused`: the key came with another request", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn comment(
    mut tx: PortalTx,
    headers: HeaderMap,
    ApiPath((slug, key)): ApiPath<(String, String)>,
    ApiJson(body): ApiJson<CommentBody>,
) -> Result<Response, Problem> {
    let portal = open(&mut tx, &slug).await?;
    let account = requester(&tx)?;
    let issue = request_of(&mut tx, &portal, account, &key).await?;
    let operation = format!("POST /api/v1/portal/{}/requests/{}/comments", portal.id, issue.id);
    let idempotency_key = match idempotency::start(&mut tx, &headers, &operation, &body).await? {
        Start::Proceed(key) => key,
        Start::Replay(response) => return Ok(response),
    };
    ensure_open(&portal)?;
    let doc = requester_doc(&body.content)?;
    let author = infra::audit::Author {
        actor_id: Some(account),
        origin: Origin::Portal,
    };
    let comment = infra::tickets::comments::write(
        &mut tx,
        &author,
        account,
        &issue,
        Source::Member,
        Visibility::Public,
        &doc,
    )
    .await?;
    tracing::info!(target: "audit", actor = %account, issue = %issue.id, comment = %comment.id, "request commented");
    let view = comment_view(comment, Viewer::Account(account));
    let response = idempotency::created_as(&mut tx, idempotency_key.as_deref(), &view, None, None).await?;
    tx.commit().await?;
    Ok(response)
}

/// `POST /api/v1/portal/{slug}/requests/{key}/attachments`.
#[utoipa::path(
    post,
    path = "/portal/{slug}/requests/{key}/attachments",
    tag = TAG,
    operation_id = "createPortalRequestAttachment",
    security(("session" = [])),
    summary = "Announce a file to attach to a request",
    description = "The requester who reported it. As for a ticket (`createIssueAttachment`): checks the size \
                   against the maximum and the organization's quota, and the requester's volume (200 MiB in \
                   24 hours), then answers the URL to `PUT` the file to; call `…/uploaded` once it is.",
    params(
        ("slug" = String, Path, description = "Slug of the portal"),
        ("key" = String, Path, description = "Key of the ticket (`SUP-42`)"),
    ),
    request_body = NewAttachmentBody,
    responses(
        (status = 201, description = "The attachment, pending its upload", body = UploadView),
        (status = 400, description = "`validation_failed`: `name` `required`, `size` `empty`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`portal.sign_in_required`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`portal.access_denied`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal, or no such request of the requester", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`node.archived`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 413, description = "`attachment.too_large`, or `attachment.quota_exceeded`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`: 10 files announced and not uploaded yet, or 200 MiB attached in the last 24 hours", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 503, description = "`storage.unavailable`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn attach(
    State(state): State<AppState>,
    mut tx: PortalTx,
    headers: HeaderMap,
    ApiPath((slug, key)): ApiPath<(String, String)>,
    ApiJson(body): ApiJson<NewAttachmentBody>,
) -> Result<Response, Problem> {
    let storage = storage_of(&state)?;
    let portal = open(&mut tx, &slug).await?;
    let account = requester(&tx)?;
    let issue = request_of(&mut tx, &portal, account, &key).await?;
    ensure_open(&portal)?;
    let host = browser_host(&state, tx.slug(), &headers);
    let tenant = tx.tenant_id();
    let (attachment, upload_url) = announce(
        &mut tx,
        storage,
        tenant,
        &host,
        &issue,
        Uploader::requester(account),
        &body,
    )
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        ApiJson(UploadView {
            attachment: attachment_view(attachment, Viewer::Account(account)),
            upload_url,
        }),
    )
        .into_response())
}

/// `POST /api/v1/portal/{slug}/requests/{key}/attachments/{attachmentId}/uploaded`.
#[utoipa::path(
    post,
    path = "/portal/{slug}/requests/{key}/attachments/{attachmentId}/uploaded",
    tag = TAG,
    operation_id = "completePortalRequestAttachment",
    security(("session" = [])),
    summary = "Tell that a file attached to a request was uploaded",
    description = "Its uploader, the requester. As for a ticket (`completeIssueAttachment`), recorded in its \
                   history with the origin `portal`.",
    params(
        ("slug" = String, Path, description = "Slug of the portal"),
        ("key" = String, Path, description = "Key of the ticket (`SUP-42`)"),
        ("attachmentId" = Uuid, Path, description = "Id of the attachment"),
    ),
    responses(
        (status = 200, description = "The attachment", body = AttachmentView),
        (status = 401, description = "`portal.sign_in_required`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`portal.access_denied`, `permission.denied` (not its uploader), or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal, request of the requester, or attachment of it", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`attachment.not_uploaded`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 503, description = "`storage.unavailable`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn uploaded(
    State(state): State<AppState>,
    mut tx: PortalTx,
    ApiPath((slug, key, attachment_id)): ApiPath<(String, String, Uuid)>,
) -> Result<ApiJson<AttachmentView>, Problem> {
    let storage = storage_of(&state)?;
    let portal = open(&mut tx, &slug).await?;
    let account = requester(&tx)?;
    let issue = request_of(&mut tx, &portal, account, &key).await?;
    let attachment = shown_attachment_of(&mut tx, &issue, attachment_id, true).await?;
    if attachment.uploaded_by != Some(account) {
        return Err(
            Problem::new(ErrorCode::PermissionDenied).with_detail("only its uploader completes an upload")
        );
    }
    let author = infra::audit::Author {
        actor_id: Some(account),
        origin: Origin::Portal,
    };
    let updated = complete(&mut tx, storage, &issue, attachment, author).await?;
    tx.commit().await?;
    Ok(ApiJson(attachment_view(updated, Viewer::Account(account))))
}

/// `GET /api/v1/portal/{slug}/requests/{key}/attachments/{attachmentId}/content`.
#[utoipa::path(
    get,
    path = "/portal/{slug}/requests/{key}/attachments/{attachmentId}/content",
    tag = TAG,
    operation_id = "downloadPortalRequestAttachment",
    security(("session" = [])),
    summary = "Download a file attached to a request",
    description = "The requester who reported it, once the antivirus found the file clean: redirects (303) \
                   to it in the storage, served as a download, for 15 minutes.",
    params(
        ("slug" = String, Path, description = "Slug of the portal"),
        ("key" = String, Path, description = "Key of the ticket (`SUP-42`)"),
        ("attachmentId" = Uuid, Path, description = "Id of the attachment"),
    ),
    responses(
        (status = 303, description = "To the file", headers(("Location" = String, description = "A presigned URL of the file"))),
        (status = 401, description = "`portal.sign_in_required`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`portal.access_denied`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal, request of the requester, or attachment of it", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`attachment.not_scanned`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 503, description = "`storage.unavailable`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn download(
    State(state): State<AppState>,
    mut tx: PortalTx,
    headers: HeaderMap,
    ApiPath((slug, key, attachment_id)): ApiPath<(String, String, Uuid)>,
) -> Result<Response, Problem> {
    let storage = storage_of(&state)?;
    let portal = open(&mut tx, &slug).await?;
    let account = requester(&tx)?;
    let issue = request_of(&mut tx, &portal, account, &key).await?;
    let attachment = shown_attachment_of(&mut tx, &issue, attachment_id, false).await?;
    let url = download_url(storage, &browser_host(&state, tx.slug(), &headers), &attachment)?;
    tx.commit().await?;
    redirect(&url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(value: serde_json::Value) -> NewRequestBody {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn what_a_request_fills_in() {
        let field = Uuid::from_u128(7);
        let blank = Uuid::from_u128(8);
        let mut errors = Vec::new();
        let (given, description) = submitted(
            &body(serde_json::json!({
                "requestTypeId": Uuid::from_u128(1),
                "summary": "  Mailbox  ",
                "description": {"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "Since today."}]}]},
                "priority": "high",
                "dueDate": "2026-12-24",
                "fields": {field.to_string(): "Outlook", blank.to_string(): ""}
            })),
            &mut errors,
        );
        assert!(errors.is_empty());
        assert!(description.is_some());
        assert_eq!(
            given.given,
            BTreeSet::from([
                FieldRef::Builtin(Builtin::Summary),
                FieldRef::Builtin(Builtin::Description),
                FieldRef::Builtin(Builtin::Priority),
                FieldRef::Builtin(Builtin::DueDate),
                FieldRef::Custom(7),
            ])
        );
    }

    #[test]
    fn blanks_and_empty_documents_fill_nothing() {
        let mut errors = Vec::new();
        let (given, description) = submitted(
            &body(serde_json::json!({
                "requestTypeId": Uuid::from_u128(1),
                "summary": "   ",
                "description": {"type": "doc", "content": [{"type": "paragraph"}]},
            })),
            &mut errors,
        );
        assert!(errors.is_empty());
        assert_eq!(description, None);
        assert!(given.given.is_empty());
        let (_, _) = submitted(
            &body(
                serde_json::json!({"requestTypeId": Uuid::from_u128(1), "summary": "x", "description": {"type": "nope"}}),
            ),
            &mut errors,
        );
        assert_eq!(errors, vec![FieldError::new("description", "invalid")]);
    }

    #[test]
    fn fields_are_named_as_the_body_names_them() {
        assert_eq!(path_of(FieldRef::Builtin(Builtin::Summary)), "summary");
        assert_eq!(path_of(FieldRef::Builtin(Builtin::DueDate)), "dueDate");
        assert_eq!(
            path_of(FieldRef::Custom(1)),
            "fields.00000000-0000-0000-0000-000000000001"
        );
    }
}
