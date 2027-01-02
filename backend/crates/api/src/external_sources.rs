//! Sources that feed list fields from another system (specification §5,
//! P02-US05), for the whole organization: a CSV file an admin sends, or an
//! address that answers JSON, read by the worker at the pace chosen.
//!
//! Tenant admins manage them; configuration admins see them, to pick the one
//! a field takes its values from. The `Authorization` value of an address is
//! stored encrypted and never sent back.

use std::collections::BTreeSet;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use domain::external_sources::{
    Frequency, Kind, MAX_CSV_BYTES, MAX_SOURCES, PREVIEWED, Read, SourceInput, origin, read_csv,
};
use domain::validation::FieldError;
use infra::accounts::TenantRole;
use infra::external_sources::{
    self as repo, ExternalSource, Location, Offered, SecretChange, SourceFields, SyncError, WriteConflict,
};
use infra::imports::Encrypted;
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};

use crate::configs::require_config_admin;
use crate::etag::{etag, require_if_match};
use crate::extract::{ApiJson, ApiPath, ApiQuery};
use crate::idempotency::{self, Start};
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::tenant::{AppState, TenantTx};

pub const TAG: &str = "external-sources";

const SOURCES: &str = "/api/v1/external-sources";
/// Most values a search answers.
const FOUND: i64 = 50;
/// Most values named at once.
const NAMED: usize = 200;

fn is_tenant_admin(tx: &TenantTx) -> bool {
    tx.member().tenant_role == TenantRole::TenantAdmin
}

fn require_tenant_admin(tx: &TenantTx) -> Result<(), Problem> {
    if is_tenant_admin(tx) {
        Ok(())
    } else {
        Err(Problem::new(ErrorCode::Forbidden))
    }
}

fn conflict_problem(conflict: WriteConflict) -> Problem {
    match conflict {
        WriteConflict::NotFound => Problem::new(ErrorCode::NotFound).with_detail("no such source"),
        WriteConflict::VersionMismatch => Problem::new(ErrorCode::PreconditionFailed),
        WriteConflict::NameTaken => Problem::new(ErrorCode::ExternalSourceNameTaken)
            .with_errors(vec![FieldError::new("name", "taken")]),
    }
}

/// What a source is read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ExternalSourceKind)]
pub enum KindView {
    /// A CSV file an admin sends.
    Csv,
    /// An address that answers JSON.
    Json,
}

impl From<KindView> for Kind {
    fn from(kind: KindView) -> Self {
        match kind {
            KindView::Csv => Self::Csv,
            KindView::Json => Self::Json,
        }
    }
}

impl From<Kind> for KindView {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Csv => Self::Csv,
            Kind::Json => Self::Json,
        }
    }
}

/// How often an address is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ExternalSourceFrequency)]
pub enum FrequencyView {
    Hourly,
    Daily,
    Weekly,
}

impl From<FrequencyView> for Frequency {
    fn from(frequency: FrequencyView) -> Self {
        match frequency {
            FrequencyView::Hourly => Self::Hourly,
            FrequencyView::Daily => Self::Daily,
            FrequencyView::Weekly => Self::Weekly,
        }
    }
}

impl From<Frequency> for FrequencyView {
    fn from(frequency: Frequency) -> Self {
        match frequency {
            Frequency::Hourly => Self::Hourly,
            Frequency::Daily => Self::Daily,
            Frequency::Weekly => Self::Weekly,
        }
    }
}

/// A source as the admin writes it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    as = ExternalSourceInput,
    example = json!({
        "name": "Customers",
        "kind": "json",
        "url": "https://erp.example.org/api/customers",
        "itemsPath": "data.items",
        "keyField": "id",
        "labelField": "name",
        "frequency": "daily",
        "authorization": "Bearer <token>"
    })
)]
pub struct SourceBody {
    /// 1 to 100 characters, unique in the organization.
    name: String,
    /// Set when it is added.
    kind: KindView,
    /// `json`: the address (HTTPS), required.
    #[serde(default)]
    url: Option<String>,
    /// `json`: where the list is in the answer, names separated by dots;
    /// empty, the answer itself is the list.
    #[serde(default)]
    items_path: String,
    /// Column or property that identifies a value: a value keeps its
    /// tickets as long as this stays the same.
    key_field: String,
    /// Column or property that names a value.
    label_field: String,
    /// `json`: how often it is read, required.
    #[serde(default)]
    frequency: Option<FrequencyView>,
    /// `json`: the `Authorization` header sent. Absent, the stored one is
    /// kept if the address stays on the same site; empty, it is forgotten.
    /// Never returned.
    #[serde(default)]
    authorization: Option<String>,
}

fn given(text: Option<&String>) -> Option<&str> {
    text.map(|t| t.trim()).filter(|t| !t.is_empty())
}

impl SourceBody {
    fn input(&self) -> SourceInput<'_> {
        SourceInput {
            name: self.name.trim(),
            kind: self.kind.into(),
            url: given(self.url.as_ref()),
            items_path: self.items_path.trim(),
            key_field: self.key_field.trim(),
            label_field: self.label_field.trim(),
            frequency: self.frequency.map(Frequency::from),
            authorization: given(self.authorization.as_ref()),
        }
    }
}

const fn fields<'a>(input: &SourceInput<'a>) -> SourceFields<'a> {
    SourceFields {
        name: input.name,
        kind: input.kind,
        url: input.url,
        items_path: input.items_path,
        key_field: input.key_field,
        label_field: input.label_field,
        frequency: input.frequency,
    }
}

/// A source of list values.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ExternalSource)]
pub struct SourceView {
    id: Uuid,
    #[schema(example = "Customers")]
    name: String,
    kind: KindView,
    /// For tenant admins only: it may hold a secret.
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    items_path: String,
    key_field: String,
    label_field: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    frequency: Option<FrequencyView>,
    /// An `Authorization` value is stored.
    has_authorization: bool,
    /// Its address is about to be read, or is being read.
    pending: bool,
    /// When its values were last read.
    #[schema(required = true)]
    #[serde(with = "time::serde::rfc3339::option")]
    synced_at: Option<OffsetDateTime>,
    /// Why the last reading failed, the values of the one before kept:
    /// `unauthorized`, `not_found`, `address_refused`, `busy`,
    /// `unavailable`, `unexpected_answer`, `secret_unreadable`,
    /// `not_a_list`, `no_key`, `no_label`, `empty`, `too_many` or
    /// `too_many_kept`.
    #[serde(skip_serializing_if = "Option::is_none")]
    failure: Option<String>,
    /// Since when it fails.
    #[serde(
        with = "time::serde::rfc3339::option",
        skip_serializing_if = "Option::is_none"
    )]
    failing_since: Option<OffsetDateTime>,
    /// Lines of the last reading left out: without key or label, too long,
    /// or with a key seen before.
    skipped_count: i32,
    /// Values offered.
    value_count: i64,
    /// Values gone from the source, still shown on the tickets that hold them.
    obsolete_count: i64,
    version: i64,
}

fn view(source: ExternalSource, for_admin: bool) -> SourceView {
    SourceView {
        kind: source.kind().into(),
        frequency: source.frequency().map(FrequencyView::from),
        has_authorization: source.secret_ciphertext.is_some(),
        id: source.id,
        name: source.name,
        url: source.url.filter(|_| for_admin),
        items_path: source.items_path,
        key_field: source.key_field,
        label_field: source.label_field,
        pending: source.pending,
        synced_at: source.synced_at,
        failure: source.failure,
        failing_since: source.failing_since,
        skipped_count: source.skipped_count,
        value_count: source.value_count,
        obsolete_count: source.obsolete_count,
        version: source.version,
    }
}

/// The sources of the organization.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = ExternalSourceList)]
pub struct SourceList {
    /// By name.
    items: Vec<SourceView>,
}

fn with_etag(body: impl IntoResponse, version: i64) -> Response {
    let mut response = body.into_response();
    response.headers_mut().insert(header::ETAG, etag(version));
    response
}

async fn source_of(tx: &mut TenantTx, id: Uuid) -> Result<ExternalSource, Problem> {
    repo::find(tx, id)
        .await?
        .ok_or_else(|| conflict_problem(WriteConflict::NotFound))
}

/// `GET /api/v1/external-sources`.
#[utoipa::path(
    get,
    path = "/external-sources",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "listExternalSources",
    summary = "The sources that feed list fields",
    description = "Tenant admins and configuration admins; only the first see the addresses. By name; 50 at most.",
    responses(
        (status = 200, description = "The sources", body = SourceList),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list(mut tx: TenantTx) -> Result<ApiJson<SourceList>, Problem> {
    require_config_admin(&tx)?;
    let sources = repo::list(&mut tx).await?;
    let for_admin = is_tenant_admin(&tx);
    tx.commit().await?;
    Ok(ApiJson(SourceList {
        items: sources.into_iter().map(|s| view(s, for_admin)).collect(),
    }))
}

/// `GET /api/v1/external-sources/{id}`.
#[utoipa::path(
    get,
    path = "/external-sources/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "getExternalSource",
    summary = "A source that feeds list fields",
    description = "Tenant admins and configuration admins; only the first see its address. Its ETag is that of \
                   its settings: how the last reading went does not change it.",
    params(("id" = Uuid, Path, description = "Id of the source")),
    responses(
        (status = 200, description = "The source", body = SourceView, headers(
            ("ETag" = String, description = "Version of its settings"),
        )),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such source in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn read(mut tx: TenantTx, ApiPath(id): ApiPath<Uuid>) -> Result<Response, Problem> {
    require_config_admin(&tx)?;
    let source = source_of(&mut tx, id).await?;
    let for_admin = is_tenant_admin(&tx);
    tx.commit().await?;
    let version = source.version;
    Ok(with_etag(ApiJson(view(source, for_admin)), version))
}

/// A ciphertext and its nonce.
type Sealed = (Vec<u8>, Vec<u8>);

/// The value to store, encrypted for the source `id`.
fn encrypted(state: &AppState, id: Uuid, secret: Option<&str>) -> Result<Option<Sealed>, Problem> {
    secret
        .map(|secret| {
            state
                .auth
                .cipher
                .encrypt(id.as_bytes(), secret.as_bytes())
                .map_err(|e| Problem::internal(&e))
        })
        .transpose()
}

/// `POST /api/v1/external-sources`: idempotent with `Idempotency-Key`.
#[utoipa::path(
    post,
    path = "/external-sources",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "createExternalSource",
    summary = "Add a source that feeds list fields",
    description = "Tenant admins only. An address is read within seconds, then at the frequency chosen; a CSV \
                   source waits for its file.",
    params(("Idempotency-Key" = Option<String>, Header, description = "Unique key of this creation, 1 to 255 visible ASCII characters")),
    request_body = SourceBody,
    responses(
        (status = 201, description = "Created", body = SourceView, headers(
            ("ETag" = String, description = "Version of its settings"),
            ("Location" = String, description = "URL of the source"),
        )),
        (status = 400, description = "`validation_failed` or invalid JSON", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`external_source.name_taken`, `external_source.limit_reached`, or `idempotency_key.in_flight`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 422, description = "`Idempotency-Key` already used for another request", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiJson(body): ApiJson<SourceBody>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let key = match idempotency::start(&mut tx, &headers, &format!("POST {SOURCES}"), &body).await? {
        Start::Proceed(key) => key,
        Start::Replay(response) => return Ok(response),
    };
    let input = body.input();
    input
        .validate(state.imports.allow_http)
        .map_err(Problem::validation)?;
    if repo::list(&mut tx).await?.len() >= MAX_SOURCES {
        return Err(Problem::new(ErrorCode::ExternalSourceLimitReached));
    }
    let id = infra::id::new_id();
    let secret = encrypted(&state, id, input.authorization)?;
    let secret = secret
        .as_ref()
        .map(|(ciphertext, nonce)| Encrypted { ciphertext, nonce });
    repo::create(&mut tx, id, &fields(&input), secret)
        .await?
        .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %tx.account_id(), source = %id, site = input.url.map(origin), "source of lists added");
    let created = source_of(&mut tx, id).await?;
    let version = created.version;
    let location = format!("{SOURCES}/{id}");
    let response =
        idempotency::created(&mut tx, key.as_deref(), &view(created, true), location, version).await?;
    tx.commit().await?;
    Ok(response)
}

/// `PUT /api/v1/external-sources/{id}`: requires `If-Match`.
#[utoipa::path(
    put,
    path = "/external-sources/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "updateExternalSource",
    summary = "Change a source that feeds list fields",
    description = "Tenant admins only. Its `kind` stays. An address is read again within seconds; new columns of \
                   a CSV source apply to its next file. The stored `Authorization` value is never sent to \
                   another site than the one it was given for: it must be given again when the site changes.",
    params(
        ("id" = Uuid, Path, description = "Id of the source"),
        ("If-Match" = String, Header, description = "ETag of the version being replaced, or `*`"),
    ),
    request_body = SourceBody,
    responses(
        (status = 200, description = "The updated source", body = SourceView, headers(
            ("ETag" = String, description = "New version of its settings"),
        )),
        (status = 400, description = "`validation_failed` (`authorization`: `required` when the site changes) or invalid JSON", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such source in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`external_source.name_taken`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The source changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<SourceBody>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let if_match = require_if_match(&headers)?;
    let current = source_of(&mut tx, id).await?;
    let input = body.input();
    if current.kind() != input.kind {
        return Err(Problem::validation(vec![FieldError::new("kind", "immutable")]));
    }
    input
        .validate(state.imports.allow_http)
        .map_err(Problem::validation)?;
    let new_secret = encrypted(&state, id, input.authorization)?;
    let secret = match &new_secret {
        Some((ciphertext, nonce)) => SecretChange::Set(Encrypted { ciphertext, nonce }),
        None if body.authorization.is_some() => SecretChange::Remove,
        None if current.secret_ciphertext.is_some() && !same_site(&current, input.url) => {
            return Err(Problem::validation(vec![FieldError::new(
                "authorization",
                "required",
            )]));
        }
        None => SecretChange::Keep,
    };
    // Of the version read: its secret is the one kept.
    let expected = [current.version];
    if if_match
        .versions()
        .is_some_and(|versions| !versions.contains(&current.version))
    {
        return Err(Problem::new(ErrorCode::PreconditionFailed));
    }
    repo::update(&mut tx, id, Some(&expected), &fields(&input), secret)
        .await?
        .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %tx.account_id(), source = %id, site = input.url.map(origin), "source of lists changed");
    let updated = source_of(&mut tx, id).await?;
    tx.commit().await?;
    let version = updated.version;
    Ok(with_etag(ApiJson(view(updated, true)), version))
}

/// Whether `url` is on the site the secret of `source` was given for.
fn same_site(source: &ExternalSource, url: Option<&str>) -> bool {
    source.url.as_deref().map(origin) == url.map(origin)
}

/// `DELETE /api/v1/external-sources/{id}`: requires `If-Match`.
#[utoipa::path(
    delete,
    path = "/external-sources/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "deleteExternalSource",
    summary = "Remove a source that feeds list fields",
    description = "Tenant admins only. With its values. Refused while a field of a configuration takes its \
                   values from it, in its published version or its draft.",
    params(
        ("id" = Uuid, Path, description = "Id of the source"),
        ("If-Match" = String, Header, description = "ETag of the version being deleted, or `*`"),
    ),
    responses(
        (status = 204, description = "Removed"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such source in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`external_source.in_use`, with the identifiers of the fields as `errors`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The source changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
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
    // No field takes it meanwhile.
    repo::lock(&mut tx, id).await?;
    let used = repo::fields_of(&mut tx, id).await?;
    if !used.is_empty() {
        return Err(Problem::new(ErrorCode::ExternalSourceInUse).with_errors(
            used.into_iter()
                .map(|key| FieldError::new(key, "in_use"))
                .collect(),
        ));
    }
    repo::delete(&mut tx, id, if_match.versions())
        .await?
        .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %tx.account_id(), source = %id, "source of lists removed");
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// --- Reading ---------------------------------------------------------------

/// A source to try, saved or not.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    as = ExternalSourceTest,
    example = json!({
        "kind": "json",
        "url": "https://erp.example.org/api/customers",
        "itemsPath": "data.items",
        "keyField": "id",
        "labelField": "name"
    })
)]
pub struct TestBody {
    /// The source it is for, if it exists: its stored `Authorization` value
    /// is used without another, on the same site.
    #[serde(default)]
    source_id: Option<Uuid>,
    kind: KindView,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    items_path: String,
    key_field: String,
    label_field: String,
    #[serde(default)]
    authorization: Option<String>,
    /// `csv`: the file, 1 MiB at most.
    #[serde(default)]
    content: Option<String>,
}

/// What a source gives.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ExternalSourceTestResult)]
pub struct TestView {
    /// Values read.
    #[schema(example = 128)]
    count: usize,
    /// Lines left out: without key or label, too long, or with a key seen
    /// before.
    skipped: usize,
    /// The first ten.
    values: Vec<TestedValue>,
}

/// A value read from a source.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = ExternalSourceTestedValue)]
pub struct TestedValue {
    #[schema(example = "C-1024")]
    key: String,
    #[schema(example = "Acme")]
    label: String,
}

fn csv_of<'c>(content: Option<&'c String>, key_field: &str, label_field: &str) -> Result<Read, Problem> {
    let refused = |code| Problem::validation(vec![FieldError::new("content", code)]);
    let content: &'c str = content.ok_or_else(|| refused("required"))?;
    if content.len() > MAX_CSV_BYTES {
        return Err(refused("too_long"));
    }
    read_csv(content, key_field, label_field).map_err(|err| refused(err.code()))
}

/// A source that did not give a list: why, as a code. What it said stays in
/// the logs.
fn unreadable(error: &SyncError) -> Problem {
    tracing::warn!(%error, "source of lists not readable");
    Problem::new(ErrorCode::ExternalSourceUnreadable).with_errors(vec![FieldError::new("url", error.code())])
}

/// `POST /api/v1/external-sources/test`.
#[utoipa::path(
    post,
    path = "/external-sources/test",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "testExternalSource",
    summary = "Try a source, saved or not",
    description = "Tenant admins only. Reads the address, or the file sent, and answers the first values; \
                   changes nothing.",
    request_body = TestBody,
    responses(
        (status = 200, description = "What it gives", body = TestView),
        (status = 400, description = "`validation_failed` (`content`: `not_a_list`, `no_key`, `no_label`, `empty`, `too_many`, `too_long`) or invalid JSON", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such source in this tenant (`sourceId`)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 502, description = "`external_source.unreadable`, with the reason as the code of the error on \
                                      `url` (see `failure` of a source)", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn test(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiJson(body): ApiJson<TestBody>,
) -> Result<ApiJson<TestView>, Problem> {
    require_tenant_admin(&tx)?;
    let input = SourceInput {
        name: "",
        kind: body.kind.into(),
        url: given(body.url.as_ref()),
        items_path: body.items_path.trim(),
        key_field: body.key_field.trim(),
        label_field: body.label_field.trim(),
        frequency: None,
        authorization: given(body.authorization.as_ref()),
    };
    let stored = match body.source_id {
        Some(id) => Some(source_of(&mut tx, id).await?),
        None => None,
    };
    // No transaction is held while the source answers.
    tx.commit().await?;
    input
        .validate_reading(state.imports.allow_http)
        .map_err(Problem::validation)?;
    let read = match input.url {
        None => csv_of(body.content.as_ref(), input.key_field, input.label_field)?,
        Some(url) => {
            let kept = match &stored {
                Some(source) if body.authorization.is_none() && same_site(source, Some(url)) => {
                    secret_of(&state, source)?
                }
                _ => None,
            };
            let http = infra::http_client::HttpClient::new(state.imports.outbound())
                .map_err(|e| Problem::internal(&e))?;
            let location = Location {
                items_path: input.items_path,
                key_field: input.key_field,
                label_field: input.label_field,
            };
            repo::fetch(&http, url, input.authorization.or(kept.as_deref()), location)
                .await
                .map_err(|err| unreadable(&err))?
        }
    };
    Ok(ApiJson(TestView {
        count: read.values.len(),
        skipped: read.skipped,
        values: read
            .values
            .into_iter()
            .take(PREVIEWED)
            .map(|v| TestedValue {
                key: v.key,
                label: v.label,
            })
            .collect(),
    }))
}

fn secret_of(state: &AppState, source: &ExternalSource) -> Result<Option<String>, Problem> {
    let (Some(ciphertext), Some(nonce)) = (&source.secret_ciphertext, &source.secret_nonce) else {
        return Ok(None);
    };
    let secret = state
        .auth
        .cipher
        .decrypt(source.id.as_bytes(), ciphertext, nonce)
        .map_err(|e| Problem::internal(&e))?;
    String::from_utf8(secret)
        .map(Some)
        .map_err(|e| Problem::internal(&e))
}

/// A CSV file.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ExternalSourceFile, example = json!({"content": "code;name\nC-1024;Acme\n"}))]
pub struct FileBody {
    /// Its text, 1 MiB at most: the first line names the columns, separated
    /// by commas, semicolons or tabs.
    content: String,
}

/// `PUT /api/v1/external-sources/{id}/file`.
#[utoipa::path(
    put,
    path = "/external-sources/{id}/file",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "sendExternalSourceFile",
    summary = "Send the file of a CSV source",
    description = "Tenant admins only. Its lines become the values of the source: those it has, by key, are \
                   renamed, the new ones added, and the ones left out made obsolete. A file refused changes \
                   nothing.",
    params(("id" = Uuid, Path, description = "Id of the source")),
    request_body = FileBody,
    responses(
        (status = 200, description = "The source", body = SourceView, headers(
            ("ETag" = String, description = "Version of its settings"),
        )),
        (status = 400, description = "`validation_failed` (`content`: `not_a_list`, `no_key`, `no_label`, `empty`, `too_many`, `too_many_kept`, `too_long`, or `not_applicable` to an address) or invalid JSON", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such source in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn send_file(
    mut tx: TenantTx,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<FileBody>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let refused = |code| Problem::validation(vec![FieldError::new("content", code)]);
    // One file after another.
    repo::lock(&mut tx, id).await?;
    let source = source_of(&mut tx, id).await?;
    if source.kind() != Kind::Csv {
        return Err(refused("not_applicable"));
    }
    let read = csv_of(Some(&body.content), &source.key_field, &source.label_field)?;
    repo::store(&mut tx, id, &read)
        .await?
        .map_err(|err| refused(err.code()))?;
    tracing::info!(target: "audit", actor = %tx.account_id(), source = %id, values = read.values.len(), "file of a source of lists sent");
    let source = source_of(&mut tx, id).await?;
    tx.commit().await?;
    let version = source.version;
    Ok(with_etag(ApiJson(view(source, true)), version))
}

/// `POST /api/v1/external-sources/{id}/sync`.
#[utoipa::path(
    post,
    path = "/external-sources/{id}/sync",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "syncExternalSource",
    summary = "Read the address of a source now",
    description = "Tenant admins only. A worker reads it within seconds: `pending` until then.",
    params(("id" = Uuid, Path, description = "Id of the source")),
    responses(
        (status = 202, description = "Asked", body = SourceView),
        (status = 400, description = "`validation_failed`: `kind` is `not_applicable`, a CSV source has no address", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such source in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn sync(mut tx: TenantTx, ApiPath(id): ApiPath<Uuid>) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    source_of(&mut tx, id).await?;
    if !repo::ask_sync(&mut tx, id).await? {
        return Err(Problem::validation(vec![FieldError::new(
            "kind",
            "not_applicable",
        )]));
    }
    let source = source_of(&mut tx, id).await?;
    tx.commit().await?;
    Ok((StatusCode::ACCEPTED, ApiJson(view(source, true))).into_response())
}

// --- The values ------------------------------------------------------------

/// `?search=` among the values of a source.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SearchParams {
    /// Part of the label or of the key, any case; absent: the first values.
    pub search: Option<String>,
}

/// `?search=&ids=` among the values of a source.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ValuesParams {
    /// Part of the label or of the key, any case; absent: the first values.
    pub search: Option<String>,
    /// Instead: the values with these ids, separated by commas (200 at
    /// most), the obsolete ones included.
    pub ids: Option<String>,
}

/// A value of a source, as fields offer it.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = ExternalValue)]
pub struct ValueView {
    /// What tickets hold.
    id: Uuid,
    #[schema(example = "Acme")]
    label: String,
    /// Gone from the source: no longer offered.
    obsolete: bool,
}

impl From<Offered> for ValueView {
    fn from(value: Offered) -> Self {
        Self {
            id: value.id,
            label: value.label,
            obsolete: value.obsolete,
        }
    }
}

/// The values of the source `id` offered that hold `search`.
pub(crate) async fn found(
    conn: &mut infra::sqlx::PgConnection,
    id: Uuid,
    search: Option<&str>,
) -> Result<Vec<ValueView>, Problem> {
    let search = search.map(str::trim).unwrap_or_default();
    Ok(repo::search(conn, id, search, FOUND)
        .await?
        .into_iter()
        .map(ValueView::from)
        .collect())
}

/// `GET /api/v1/external-sources/{id}/values`.
#[utoipa::path(
    get,
    path = "/external-sources/{id}/values",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "listExternalSourceValues",
    summary = "Search the values of a source",
    description = "Tenant admins and configuration admins. Those offered whose label or key holds `search`, 50 \
                   at most: the labels that start with it first, then in the order of the source.",
    params(("id" = Uuid, Path, description = "Id of the source"), ValuesParams),
    responses(
        (status = 200, description = "The values", body = Vec<ValueView>),
        (status = 400, description = "`invalid_query`: more than 200 `ids`, or one that is no id", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such source in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn values(
    mut tx: TenantTx,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(params): ApiQuery<ValuesParams>,
) -> Result<ApiJson<Vec<ValueView>>, Problem> {
    require_config_admin(&tx)?;
    source_of(&mut tx, id).await?;
    let values = match params.ids.as_deref().filter(|ids| !ids.is_empty()) {
        Some(ids) => {
            let ids: BTreeSet<Uuid> = ids
                .split(',')
                .map(Uuid::parse_str)
                .collect::<Result<_, _>>()
                .map_err(|_| {
                    Problem::new(ErrorCode::InvalidQuery).with_detail("`ids` holds something else")
                })?;
            if ids.len() > NAMED {
                return Err(Problem::new(ErrorCode::InvalidQuery).with_detail("200 `ids` at most"));
            }
            let ids: Vec<Uuid> = ids.into_iter().collect();
            repo::named(&mut tx, id, &ids)
                .await?
                .into_iter()
                .map(ValueView::from)
                .collect()
        }
        None => found(&mut tx, id, params.search.as_deref()).await?,
    };
    tx.commit().await?;
    Ok(ApiJson(values))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(value: serde_json::Value) -> SourceBody {
        serde_json::from_value(value).expect("body")
    }

    #[test]
    fn a_source_is_read_trimmed_with_blanks_as_absent() {
        let body = body(serde_json::json!({
            "name": " Customers ", "kind": "csv", "url": " ", "keyField": " id ", "labelField": "name",
            "authorization": ""
        }));
        let input = body.input();
        assert_eq!((input.name, input.key_field), ("Customers", "id"));
        assert_eq!((input.url, input.authorization), (None, None));
        assert_eq!(input.validate(false), Ok(()));
    }

    #[test]
    fn kinds_and_frequencies_map_both_ways() {
        for kind in [Kind::Csv, Kind::Json] {
            let view = KindView::from(kind);
            assert_eq!(serde_json::to_value(view).unwrap(), kind.as_str());
            assert_eq!(Kind::from(view), kind);
        }
        for frequency in Frequency::ALL {
            let view = FrequencyView::from(frequency);
            assert_eq!(serde_json::to_value(view).unwrap(), frequency.as_str());
            assert_eq!(Frequency::from(view), frequency);
        }
    }
}
