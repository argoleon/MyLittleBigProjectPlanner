//! Dashboards (specification §13, L14-US01): a member's pages of gadgets.
//! Every internal member creates their own, adds gadgets from the catalog,
//! moves and resizes them in a grid of four columns, and opens again the
//! dashboard they viewed last. A dashboard is personal: anyone else gets
//! 404 (sharing comes with L14-US04).
//!
//! The dashboard's version covers its gadgets: every write takes its ETag
//! in `If-Match` and answers the whole dashboard with the new one, so a
//! stale tab is told instead of overwriting a newer layout.

use std::collections::HashMap;

use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::dashboards::{
    self as rules, CHART_DEFAULT_VALUES, ChartType, Column, DEFAULT_COLUMNS, DEFAULT_PAGE_SIZE, GadgetFields,
    GadgetKind, GadgetSettings, MAX_GADGETS, MAX_OWNED, Source, can_delete, can_edit, opening,
};
use domain::validation::FieldError;
use infra::dashboards::{
    self as repo, Dashboard, DashboardSummary, Gadget, GadgetInput, Placement, WriteConflict,
};
use infra::saved_filters::SavedFilter;
use infra::search::Context;
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::etag::{etag, if_none_match, require_if_match};
use crate::extract::{ApiJson, ApiPath};
use crate::idempotency::{self, Start};
use crate::nodes::Sight;
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::search::{GroupByBody, query_problem, search_problem};
use crate::tenant::TenantTx;

pub const TAG: &str = "dashboards";

const PATH: &str = "/api/v1/dashboards";

/// Who owns a dashboard.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DashboardOwner)]
pub struct OwnerView {
    account_id: Uuid,
    /// Their name, or "Deleted user #N" once erased.
    #[schema(example = "Lucas Bernard")]
    display_name: String,
}

/// A dashboard in the list.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DashboardSummaryView {
    id: Uuid,
    #[schema(example = "Platform steering")]
    name: String,
    /// `null`: the account no longer exists.
    #[schema(required = true)]
    owner: Option<OwnerView>,
    /// Owned by the member reading it.
    mine: bool,
    #[schema(example = 3)]
    version: i64,
}

impl DashboardSummaryView {
    fn of(summary: DashboardSummary, reader: Uuid) -> Self {
        Self {
            id: summary.id,
            mine: summary.owner_id == Some(reader),
            owner: summary.owner_id.map(|account_id| OwnerView {
                account_id,
                display_name: summary.owner_name.unwrap_or_default(),
            }),
            name: summary.name,
            version: summary.version,
        }
    }
}

/// The dashboards a member sees.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DashboardList {
    /// Theirs, by name.
    items: Vec<DashboardSummaryView>,
    /// The one to open first: the one they viewed last if they still see
    /// it, else the first; `null` when they have none.
    #[schema(required = true)]
    opening_id: Option<Uuid>,
}

/// The saved filter a gadget follows.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = GadgetFilter)]
pub struct GadgetFilterView {
    id: Uuid,
    #[schema(example = "Open incidents")]
    name: String,
}

/// A gadget, in its dashboard's order.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = Gadget)]
pub struct GadgetView {
    id: Uuid,
    /// `my_tickets`: unresolved tickets assigned to the reader;
    /// `filter_results`: the tickets of a query in columns; `counter`: how
    /// many; `chart`: counted per value of a field.
    #[schema(example = "my_tickets")]
    kind: String,
    /// `null`: the kind's own title, in the reader's language.
    #[schema(required = true)]
    title: Option<String>,
    /// Columns it spans, 1 to 4.
    #[schema(example = 2)]
    width: i16,
    /// Rows it spans, 1 to 3.
    #[schema(example = 2)]
    height: i16,
    /// The settings of its kind, as written (see `NewGadget`).
    #[schema(value_type = Object)]
    settings: serde_json::Value,
    /// The query of the language it shows, to run with `POST /search` or
    /// `POST /search/aggregate`: the kind's own (`my_tickets`), its
    /// settings', or that of the saved filter it follows; `null` when that
    /// filter is unavailable.
    #[schema(
        required = true,
        example = "assignee = currentUser() AND statusCategory != done ORDER BY priority DESC, updated DESC"
    )]
    query: Option<String>,
    /// The saved filter it follows, when the reader sees it.
    #[schema(required = true)]
    filter: Option<GadgetFilterView>,
    /// It follows a saved filter that is gone, or no longer shared with the
    /// reader.
    filter_unavailable: bool,
}

/// The id of the saved filter stored settings follow, if any.
fn filter_id_of(settings: &serde_json::Value) -> Option<Uuid> {
    settings
        .get("filterId")
        .and_then(serde_json::Value::as_str)
        .and_then(|id| Uuid::parse_str(id).ok())
}

impl GadgetView {
    /// `gadget`, the saved filters the reader sees by id.
    fn of(gadget: Gadget, filters: &HashMap<Uuid, SavedFilter>) -> Self {
        let followed = filter_id_of(&gadget.settings);
        let filter = followed.and_then(|id| filters.get(&id));
        let query = match GadgetKind::parse(&gadget.kind) {
            Some(GadgetKind::MyTickets) => GadgetKind::MyTickets.query().map(str::to_owned),
            Some(_) if followed.is_some() => filter.map(|f| f.query.clone()),
            Some(_) => gadget
                .settings
                .get("query")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned),
            None => None,
        };
        Self {
            query,
            filter: filter.map(|f| GadgetFilterView {
                id: f.id,
                name: f.name.clone(),
            }),
            filter_unavailable: followed.is_some() && filter.is_none(),
            id: gadget.id,
            kind: gadget.kind,
            title: gadget.title,
            width: gadget.width,
            height: gadget.height,
            settings: gadget.settings,
        }
    }
}

/// A dashboard with its gadgets.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = Dashboard)]
pub struct DashboardView {
    id: Uuid,
    #[schema(example = "Platform steering")]
    name: String,
    /// `null`: the account no longer exists.
    #[schema(required = true)]
    owner: Option<OwnerView>,
    /// Owned by the member reading it.
    mine: bool,
    /// The member reading it may change its name, layout and gadgets.
    can_edit: bool,
    /// The member reading it may delete it.
    can_delete: bool,
    /// Its gadgets in order: they flow in a grid of 4 columns.
    gadgets: Vec<GadgetView>,
    #[schema(example = 3)]
    version: i64,
}

impl DashboardView {
    fn of(dashboard: Dashboard, reader: Uuid, filters: &HashMap<Uuid, SavedFilter>) -> Self {
        let summary = DashboardSummaryView::of(dashboard.summary, reader);
        Self {
            can_edit: can_edit(summary.mine),
            can_delete: can_delete(summary.mine),
            id: summary.id,
            name: summary.name,
            owner: summary.owner,
            mine: summary.mine,
            gadgets: dashboard
                .gadgets
                .into_iter()
                .map(|g| GadgetView::of(g, filters))
                .collect(),
            version: summary.version,
        }
    }
}

/// A dashboard to create.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = DashboardFields, example = json!({"name": "Platform steering"}))]
pub struct NewDashboardBody {
    /// 1 to 100 characters.
    name: String,
}

/// One gadget of a layout, in its new place.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = GadgetPlacement)]
pub struct PlacementBody {
    id: Uuid,
    /// Columns, 1 to 4.
    width: i64,
    /// Rows, 1 to 3.
    height: i64,
}

/// A dashboard's name and layout.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = DashboardLayout, example = json!({
    "name": "Platform steering",
    "gadgets": [{"id": "0193a3c0-0000-7000-8000-000000000001", "width": 4, "height": 1}]
}))]
pub struct LayoutBody {
    /// 1 to 100 characters.
    name: String,
    /// Every gadget of the dashboard, once each, in their new order.
    gadgets: Vec<PlacementBody>,
}

/// A gadget to add.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = NewGadget, example = json!({"kind": "my_tickets"}))]
pub struct NewGadgetBody {
    /// `my_tickets`, `filter_results`, `counter` or `chart`.
    kind: String,
    /// Up to 100 characters; the kind's own title when left out or empty.
    #[serde(default)]
    title: Option<String>,
    /// Columns, 1 to 4; the kind's default when left out.
    #[serde(default)]
    width: Option<i64>,
    /// Rows, 1 to 3; the kind's default when left out.
    #[serde(default)]
    height: Option<i64>,
    /// The settings of the kind: `{}` for `my_tickets`. The others take
    /// their tickets from `query` (a query of the language) or `filterId`
    /// (a saved filter the member sees, followed as it changes), then:
    /// `filter_results` `columns` (1 to 8 of `key`, `summary`, `type`,
    /// `status`, `priority`, `assignee`, `reporter`, `project`, `dueDate`,
    /// `startDate`, `createdAt`, `updatedAt`; key, summary, status and
    /// assignee by default) and `pageSize` (5, 10 or 20; 10 by default);
    /// `chart` `chart` (`bar` by default, or `pie`), `groupBy` (as for
    /// `POST /search/aggregate`) and `limit` (values shown before "Others",
    /// 5 to 20; 10 by default).
    #[serde(default = "empty_object")]
    #[schema(value_type = Object, example = json!({"query": "project = PLAT", "chart": "bar", "groupBy": {"field": "status"}, "limit": 10}))]
    settings: serde_json::Value,
}

/// A gadget's new title, size and settings (its kind stays).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = GadgetFields, example = json!({"title": "Mine", "width": 2, "height": 2, "settings": {}}))]
pub struct GadgetBody {
    /// Up to 100 characters; the kind's own title when left out or empty.
    #[serde(default)]
    title: Option<String>,
    /// Columns, 1 to 4.
    width: i64,
    /// Rows, 1 to 3.
    height: i64,
    /// The settings of the kind: `{}` for `my_tickets`.
    #[serde(default = "empty_object")]
    #[schema(value_type = Object)]
    settings: serde_json::Value,
}

/// The dashboard the member viewed last.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LastViewedBody {
    dashboard_id: Uuid,
}

fn empty_object() -> serde_json::Value {
    serde_json::Value::Object(serde_json::Map::new())
}

/// The settings of the kinds fed by a query, as written.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct QuerySettingsDoc {
    #[serde(default)]
    query: Option<String>,
    #[serde(default)]
    filter_id: Option<Uuid>,
    /// `filter_results`.
    #[serde(default)]
    columns: Option<Vec<String>>,
    #[serde(default)]
    page_size: Option<i64>,
    /// `chart`.
    #[serde(default)]
    chart: Option<String>,
    #[serde(default)]
    group_by: Option<GroupByBody>,
    #[serde(default)]
    limit: Option<i64>,
}

/// The settings of `kind` read from `raw`, checked against what the
/// member sees (the query runs, the filter is theirs to see, the field
/// groups), and as they are stored.
async fn settings_of(
    tx: &mut TenantTx,
    kind: GadgetKind,
    raw: &serde_json::Value,
) -> Result<(GadgetSettings, serde_json::Value), Problem> {
    let invalid = || Problem::validation(vec![FieldError::new("settings", "invalid")]);
    let not_allowed =
        |field: &str| Problem::validation(vec![FieldError::new(format!("settings.{field}"), "not_allowed")]);
    if kind == GadgetKind::MyTickets {
        // Nothing to set: an empty object only.
        if raw.as_object().is_none_or(|object| !object.is_empty()) {
            return Err(invalid());
        }
        return Ok((GadgetSettings::MyTickets, empty_object()));
    }
    let doc: QuerySettingsDoc = serde_json::from_value(raw.clone()).map_err(|_| invalid())?;
    // Fields of another kind.
    let list_only = doc.columns.is_some() || doc.page_size.is_some();
    let chart_only = doc.chart.is_some() || doc.group_by.is_some() || doc.limit.is_some();
    if (kind != GadgetKind::FilterResults && list_only) || (kind != GadgetKind::Chart && chart_only) {
        return Err(invalid());
    }

    let mut stored = serde_json::Map::new();
    let source = match (doc.query, doc.filter_id) {
        (Some(_), Some(_)) => return Err(not_allowed("filterId")),
        (None, None) => {
            return Err(Problem::validation(vec![FieldError::new(
                "settings.query",
                "required",
            )]));
        }
        (Some(text), None) => {
            let query = domain::query::parse(&text).map_err(|e| query_problem(&e))?;
            let account = tx.account_id();
            let sight = Sight::of(tx).await?;
            let visible = sight.visible();
            let time_zone = infra::search::time_zone_of(tx, account).await?;
            let context = Context {
                account_id: account,
                time_zone: &time_zone,
                visible_projects: visible.as_deref(),
                audience: infra::full_text::Audience::Members,
            };
            infra::search::check(tx, &query, &context)
                .await
                .map_err(search_problem)?;
            stored.insert("query".to_owned(), serde_json::Value::String(text.clone()));
            Source::Query(text)
        }
        (None, Some(id)) => {
            let reader = tx.account_id();
            if infra::saved_filters::find(tx, reader, id).await?.is_none() {
                return Err(Problem::validation(vec![FieldError::new(
                    "settings.filterId",
                    "not_found",
                )]));
            }
            stored.insert("filterId".to_owned(), serde_json::Value::String(id.to_string()));
            Source::Filter(id.as_u128())
        }
    };
    let settings = match kind {
        GadgetKind::FilterResults => {
            let columns = match doc.columns {
                None => DEFAULT_COLUMNS.to_vec(),
                Some(names) => {
                    let mut columns = Vec::with_capacity(names.len());
                    for (i, name) in names.iter().enumerate() {
                        columns
                            .push(Column::parse(name).ok_or_else(|| not_allowed(&format!("columns[{i}]")))?);
                    }
                    columns
                }
            };
            let page_size = doc.page_size.unwrap_or(DEFAULT_PAGE_SIZE);
            stored.insert(
                "columns".to_owned(),
                columns
                    .iter()
                    .map(|c| serde_json::Value::from(c.as_str()))
                    .collect(),
            );
            stored.insert("pageSize".to_owned(), serde_json::Value::from(page_size));
            GadgetSettings::FilterResults {
                source,
                columns,
                page_size,
            }
        }
        GadgetKind::Counter => GadgetSettings::Counter { source },
        GadgetKind::Chart => {
            let chart = match doc.chart.as_deref() {
                None => ChartType::Bar,
                Some(raw) => ChartType::parse(raw).ok_or_else(|| not_allowed("chart"))?,
            };
            let body = doc
                .group_by
                .ok_or_else(|| Problem::validation(vec![FieldError::new("settings.groupBy", "required")]))?;
            let group_by = body.parse("settings.groupBy.")?;
            infra::search::counts::check(tx, "settings.groupBy.", &group_by)
                .await?
                .map_err(Problem::validation)?;
            let limit = doc.limit.unwrap_or(CHART_DEFAULT_VALUES);
            let mut group = serde_json::Map::new();
            group.insert("field".to_owned(), serde_json::Value::from(group_by.field.name()));
            if let Some(period) = group_by.period {
                group.insert("period".to_owned(), serde_json::Value::from(period.as_str()));
            }
            if let Some(width) = group_by.width {
                group.insert("width".to_owned(), serde_json::Value::from(width));
            }
            stored.insert("chart".to_owned(), serde_json::Value::from(chart.as_str()));
            stored.insert("groupBy".to_owned(), serde_json::Value::Object(group));
            stored.insert("limit".to_owned(), serde_json::Value::from(limit));
            GadgetSettings::Chart {
                source,
                chart,
                group_by,
                limit,
            }
        }
        GadgetKind::MyTickets => GadgetSettings::MyTickets,
    };
    Ok((settings, serde_json::Value::Object(stored)))
}

/// The saved filters the reader sees, by id, when a gadget of `dashboard`
/// follows one.
async fn filters_of(tx: &mut TenantTx, dashboard: &Dashboard) -> Result<HashMap<Uuid, SavedFilter>, Problem> {
    if !dashboard
        .gadgets
        .iter()
        .any(|g| filter_id_of(&g.settings).is_some())
    {
        return Ok(HashMap::new());
    }
    let reader = tx.account_id();
    Ok(infra::saved_filters::list(tx, reader)
        .await?
        .into_iter()
        .map(|f| (f.id, f))
        .collect())
}

fn kind_of(raw: &str) -> Result<GadgetKind, Problem> {
    GadgetKind::parse(raw).ok_or_else(|| Problem::validation(vec![FieldError::new("kind", "not_allowed")]))
}

/// A checked span, as stored.
fn span(value: i64) -> i16 {
    i16::try_from(value).unwrap_or(i16::MAX)
}

fn conflict_problem(conflict: WriteConflict) -> Problem {
    match conflict {
        WriteConflict::NotFound => Problem::new(ErrorCode::NotFound),
        WriteConflict::VersionMismatch => Problem::new(ErrorCode::PreconditionFailed),
    }
}

fn with_etag(mut response: Response, version: i64) -> Response {
    response
        .headers_mut()
        .insert(axum::http::header::ETAG, etag(version));
    response
}

/// The dashboard `id`, if the member sees it.
async fn visible(tx: &mut TenantTx, id: Uuid) -> Result<Dashboard, Problem> {
    let reader = tx.account_id();
    repo::find(tx, reader, id)
        .await?
        .ok_or_else(|| Problem::new(ErrorCode::NotFound))
}

/// The dashboard `id`, if the member may change it.
async fn editable(tx: &mut TenantTx, id: Uuid) -> Result<Dashboard, Problem> {
    let dashboard = visible(tx, id).await?;
    if !can_edit(dashboard.summary.owner_id == Some(tx.account_id())) {
        return Err(Problem::new(ErrorCode::Forbidden).with_detail("only its owner changes a dashboard"));
    }
    Ok(dashboard)
}

/// The dashboard `id` as it now stands, with its ETag; commits.
async fn answer(mut tx: TenantTx, id: Uuid, status: StatusCode) -> Result<Response, Problem> {
    let dashboard = visible(&mut tx, id).await?;
    let version = dashboard.summary.version;
    let filters = filters_of(&mut tx, &dashboard).await?;
    let view = DashboardView::of(dashboard, tx.account_id(), &filters);
    tx.commit().await?;
    Ok(with_etag((status, ApiJson(view)).into_response(), version))
}

/// `GET /api/v1/dashboards`.
#[utoipa::path(
    get,
    path = "/dashboards",
    tag = TAG,
    operation_id = "listDashboards",
    summary = "List the member's dashboards",
    description = "Theirs, by name (50 at most: no pages), with the one to open first.",
    responses(
        (status = 200, description = "The dashboards", body = DashboardList),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list(mut tx: TenantTx) -> Result<ApiJson<DashboardList>, Problem> {
    let reader = tx.account_id();
    let dashboards = repo::list(&mut tx, reader).await?;
    let last = repo::last_viewed(&mut tx, reader).await?;
    tx.commit().await?;
    let ids: Vec<u128> = dashboards.iter().map(|d| d.id.as_u128()).collect();
    let opening_id = opening(last.map(|id| id.as_u128()), &ids).map(Uuid::from_u128);
    Ok(ApiJson(DashboardList {
        items: dashboards
            .into_iter()
            .map(|d| DashboardSummaryView::of(d, reader))
            .collect(),
        opening_id,
    }))
}

/// `POST /api/v1/dashboards`: idempotent with `Idempotency-Key`.
#[utoipa::path(
    post,
    path = "/dashboards",
    tag = TAG,
    operation_id = "createDashboard",
    summary = "Create a dashboard",
    description = "An empty personal dashboard of the member, who owns 50 at most.",
    params(
        ("Idempotency-Key" = Option<String>, Header, description = "Unique key of this creation, 1 to 255 visible ASCII characters"),
    ),
    request_body = NewDashboardBody,
    responses(
        (status = 201, description = "Created", body = DashboardView, headers(
            ("ETag" = String, description = "Version of the dashboard"),
            ("Location" = String, description = "URL of the dashboard"),
        )),
        (status = 400, description = "`validation_failed`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`dashboard.limit`, or `idempotency_key.in_flight`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 422, description = "`Idempotency-Key` already used for another request", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiJson(body): ApiJson<NewDashboardBody>,
) -> Result<Response, Problem> {
    let key = match idempotency::start(&mut tx, &headers, &format!("POST {PATH}"), &body).await? {
        Start::Proceed(key) => key,
        Start::Replay(response) => return Ok(response),
    };
    rules::validate_name(&body.name).map_err(Problem::validation)?;
    let owner = tx.account_id();
    if usize::try_from(repo::count_owned(&mut tx, owner).await?).unwrap_or(usize::MAX) >= MAX_OWNED {
        return Err(Problem::new(ErrorCode::DashboardLimit));
    }
    let id = infra::id::new_id();
    repo::insert(&mut tx, id, owner, &body.name).await?;
    tracing::info!(target: "audit", actor = %owner, dashboard = %id, "dashboard created");
    let dashboard = visible(&mut tx, id).await?;
    let version = dashboard.summary.version;
    let view = DashboardView::of(dashboard, owner, &HashMap::new());
    let response =
        idempotency::created(&mut tx, key.as_deref(), &view, format!("{PATH}/{id}"), version).await?;
    tx.commit().await?;
    Ok(response)
}

/// `GET /api/v1/dashboards/{id}`.
#[utoipa::path(
    get,
    path = "/dashboards/{id}",
    tag = TAG,
    operation_id = "getDashboard",
    summary = "Read a dashboard",
    description = "One of the member's, with its gadgets in order.",
    params(
        ("id" = Uuid, Path, description = "Id of the dashboard"),
        ("If-None-Match" = Option<String>, Header, description = "ETag already held: 304 if still current"),
    ),
    responses(
        (status = 200, description = "The dashboard", body = DashboardView, headers(
            ("ETag" = String, description = "Version of the dashboard"),
        )),
        (status = 304, description = "Not modified since the `If-None-Match` ETag"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such dashboard in this tenant, or not the member's", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn read(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Response, Problem> {
    let dashboard = visible(&mut tx, id).await?;
    let version = dashboard.summary.version;
    let filters = filters_of(&mut tx, &dashboard).await?;
    let view = DashboardView::of(dashboard, tx.account_id(), &filters);
    tx.commit().await?;
    if if_none_match(&headers, version) {
        return Ok(with_etag(StatusCode::NOT_MODIFIED.into_response(), version));
    }
    Ok(with_etag(ApiJson(view).into_response(), version))
}

/// `PUT /api/v1/dashboards/{id}`: requires `If-Match`.
#[utoipa::path(
    put,
    path = "/dashboards/{id}",
    tag = TAG,
    operation_id = "updateDashboard",
    summary = "Rename a dashboard and lay its gadgets out",
    description = "Its owner only: its name, and every gadget in its new order with its size.",
    params(
        ("id" = Uuid, Path, description = "Id of the dashboard"),
        ("If-Match" = String, Header, description = "ETag of the version being replaced, or `*`"),
    ),
    request_body = LayoutBody,
    responses(
        (status = 200, description = "The dashboard", body = DashboardView, headers(
            ("ETag" = String, description = "New version of the dashboard"),
        )),
        (status = 400, description = "`validation_failed` (`gadgets`: `mismatch` when not every gadget once)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not its owner; or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such dashboard in this tenant, or not the member's", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The dashboard changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn update(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<LayoutBody>,
) -> Result<Response, Problem> {
    let dashboard = editable(&mut tx, id).await?;
    let if_match = require_if_match(&headers)?;
    let current: Vec<u128> = dashboard.gadgets.iter().map(|g| g.id.as_u128()).collect();
    let layout: Vec<rules::Placement> = body
        .gadgets
        .iter()
        .map(|p| rules::Placement {
            gadget: p.id.as_u128(),
            width: p.width,
            height: p.height,
        })
        .collect();
    let mut errors = rules::validate_name(&body.name).err().unwrap_or_default();
    errors.extend(
        rules::validate_layout(&current, &layout)
            .err()
            .unwrap_or_default(),
    );
    if !errors.is_empty() {
        return Err(Problem::validation(errors));
    }
    let placements: Vec<Placement> = body
        .gadgets
        .iter()
        .map(|p| Placement {
            gadget: p.id,
            width: span(p.width),
            height: span(p.height),
        })
        .collect();
    repo::update(&mut tx, id, if_match.versions(), &body.name, &placements)
        .await?
        .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %tx.account_id(), dashboard = %id, "dashboard laid out");
    answer(tx, id, StatusCode::OK).await
}

/// `DELETE /api/v1/dashboards/{id}`: requires `If-Match`.
#[utoipa::path(
    delete,
    path = "/dashboards/{id}",
    tag = TAG,
    operation_id = "deleteDashboard",
    summary = "Delete a dashboard",
    description = "Its owner only, with its gadgets.",
    params(
        ("id" = Uuid, Path, description = "Id of the dashboard"),
        ("If-Match" = String, Header, description = "ETag of the dashboard, or `*`"),
    ),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not its owner; or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such dashboard in this tenant, or not the member's", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The dashboard changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn delete(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<StatusCode, Problem> {
    let dashboard = visible(&mut tx, id).await?;
    let actor = tx.account_id();
    if !can_delete(dashboard.summary.owner_id == Some(actor)) {
        return Err(Problem::new(ErrorCode::Forbidden).with_detail("only its owner deletes a dashboard"));
    }
    let if_match = require_if_match(&headers)?;
    repo::delete(&mut tx, id, if_match.versions())
        .await?
        .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %actor, dashboard = %id, "dashboard deleted");
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/v1/dashboards/{id}/gadgets`: requires `If-Match`.
#[utoipa::path(
    post,
    path = "/dashboards/{id}/gadgets",
    tag = TAG,
    operation_id = "addGadget",
    summary = "Add a gadget to a dashboard",
    description = "Its owner only: the gadget goes last, 30 per dashboard at most. Answers the whole \
                   dashboard, whose ETag the `If-Match` names (a repeated request gets 412).",
    params(
        ("id" = Uuid, Path, description = "Id of the dashboard"),
        ("If-Match" = String, Header, description = "ETag of the dashboard, or `*`"),
    ),
    request_body = NewGadgetBody,
    responses(
        (status = 201, description = "Added: the dashboard, the new gadget last", body = DashboardView, headers(
            ("ETag" = String, description = "New version of the dashboard"),
        )),
        (status = 400, description = "`validation_failed` (`kind`: `not_allowed`; `settings`: `invalid`; \
                                      `settings.query`: `required`, `too_long`; `settings.filterId`: `not_found`, \
                                      `not_allowed`; `settings.columns[i]`, `settings.chart`, `settings.pageSize`: \
                                      `not_allowed`; `settings.limit`: `out_of_range`; `settings.groupBy.*` as for \
                                      counts), or `query.invalid` for the settings' query", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not its owner; or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such dashboard in this tenant, or not the member's", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`dashboard.gadget_limit`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The dashboard changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn add_gadget(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<NewGadgetBody>,
) -> Result<Response, Problem> {
    let dashboard = editable(&mut tx, id).await?;
    let if_match = require_if_match(&headers)?;
    let kind = kind_of(&body.kind)?;
    let (settings, stored) = settings_of(&mut tx, kind, &body.settings).await?;
    let (width, height) = kind.default_size();
    let fields = GadgetFields {
        title: body.title.as_deref(),
        width: body.width.unwrap_or(i64::from(width)),
        height: body.height.unwrap_or(i64::from(height)),
        settings: &settings,
    };
    rules::validate_gadget(&fields).map_err(Problem::validation)?;
    if dashboard.gadgets.len() >= MAX_GADGETS {
        return Err(Problem::new(ErrorCode::GadgetLimit));
    }
    let input = GadgetInput {
        kind: kind.as_str(),
        title: fields.title,
        width: span(fields.width),
        height: span(fields.height),
        settings: &stored,
    };
    let gadget = infra::id::new_id();
    repo::add_gadget(&mut tx, id, if_match.versions(), gadget, &input)
        .await?
        .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %tx.account_id(), dashboard = %id, gadget = %gadget, kind = kind.as_str(), "gadget added");
    answer(tx, id, StatusCode::CREATED).await
}

/// `PUT /api/v1/dashboards/{id}/gadgets/{gadgetId}`: requires `If-Match`.
#[utoipa::path(
    put,
    path = "/dashboards/{id}/gadgets/{gadgetId}",
    tag = TAG,
    operation_id = "updateGadget",
    summary = "Change a gadget",
    description = "Its dashboard's owner only: its title, size and settings; its kind stays.",
    params(
        ("id" = Uuid, Path, description = "Id of the dashboard"),
        ("gadgetId" = Uuid, Path, description = "Id of the gadget"),
        ("If-Match" = String, Header, description = "ETag of the dashboard, or `*`"),
    ),
    request_body = GadgetBody,
    responses(
        (status = 200, description = "The dashboard", body = DashboardView, headers(
            ("ETag" = String, description = "New version of the dashboard"),
        )),
        (status = 400, description = "`validation_failed`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not its owner; or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such dashboard or gadget, or not the member's", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The dashboard changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn update_gadget(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath((id, gadget_id)): ApiPath<(Uuid, Uuid)>,
    ApiJson(body): ApiJson<GadgetBody>,
) -> Result<Response, Problem> {
    let dashboard = editable(&mut tx, id).await?;
    let gadget = dashboard
        .gadgets
        .iter()
        .find(|g| g.id == gadget_id)
        .ok_or_else(|| Problem::new(ErrorCode::NotFound))?;
    let if_match = require_if_match(&headers)?;
    let kind = kind_of(&gadget.kind)?;
    let (settings, stored) = settings_of(&mut tx, kind, &body.settings).await?;
    let fields = GadgetFields {
        title: body.title.as_deref(),
        width: body.width,
        height: body.height,
        settings: &settings,
    };
    rules::validate_gadget(&fields).map_err(Problem::validation)?;
    let input = GadgetInput {
        kind: kind.as_str(),
        title: fields.title,
        width: span(fields.width),
        height: span(fields.height),
        settings: &stored,
    };
    repo::update_gadget(&mut tx, id, if_match.versions(), gadget_id, &input)
        .await?
        .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %tx.account_id(), dashboard = %id, gadget = %gadget_id, "gadget changed");
    answer(tx, id, StatusCode::OK).await
}

/// `DELETE /api/v1/dashboards/{id}/gadgets/{gadgetId}`: requires `If-Match`.
#[utoipa::path(
    delete,
    path = "/dashboards/{id}/gadgets/{gadgetId}",
    tag = TAG,
    operation_id = "removeGadget",
    summary = "Remove a gadget from a dashboard",
    description = "Its dashboard's owner only; the gadgets after it move up one place. Answers the \
                   whole dashboard with its new ETag.",
    params(
        ("id" = Uuid, Path, description = "Id of the dashboard"),
        ("gadgetId" = Uuid, Path, description = "Id of the gadget"),
        ("If-Match" = String, Header, description = "ETag of the dashboard, or `*`"),
    ),
    responses(
        (status = 200, description = "Removed: the dashboard", body = DashboardView, headers(
            ("ETag" = String, description = "New version of the dashboard"),
        )),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not its owner; or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such dashboard or gadget, or not the member's", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The dashboard changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn remove_gadget(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath((id, gadget_id)): ApiPath<(Uuid, Uuid)>,
) -> Result<Response, Problem> {
    editable(&mut tx, id).await?;
    let if_match = require_if_match(&headers)?;
    repo::remove_gadget(&mut tx, id, if_match.versions(), gadget_id)
        .await?
        .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %tx.account_id(), dashboard = %id, gadget = %gadget_id, "gadget removed");
    answer(tx, id, StatusCode::OK).await
}

/// `PUT /api/v1/dashboards/last-viewed`.
#[utoipa::path(
    put,
    path = "/dashboards/last-viewed",
    tag = TAG,
    operation_id = "setLastViewedDashboard",
    summary = "Record the dashboard the member viewed last",
    description = "The dashboards page opens it first next time (`openingId` of the list).",
    request_body = LastViewedBody,
    responses(
        (status = 204, description = "Recorded"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such dashboard in this tenant, or not the member's", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn set_last_viewed(
    mut tx: TenantTx,
    ApiJson(body): ApiJson<LastViewedBody>,
) -> Result<StatusCode, Problem> {
    visible(&mut tx, body.dashboard_id).await?;
    let reader = tx.account_id();
    repo::set_last_viewed(&mut tx, reader, body.dashboard_id).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
