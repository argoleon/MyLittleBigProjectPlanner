//! Dashboards (specification §13, L14-US01): a member's pages of gadgets.
//! Every internal member creates their own, adds gadgets from the catalog,
//! moves and resizes them in a grid of four columns, and opens again the
//! dashboard they viewed last.
//!
//! A dashboard is its owner's; they share it (L14-US04) with members,
//! groups, teams or the whole organization, as viewer or editor. Editors
//! change it and its shares too; only the owner deletes it (and a tenant
//! admin, once shared). Anyone it is not shared with gets 404. Gadgets
//! always show what the reader's own rights let them see. Every change is
//! signalled in real time (`dashboard` events), so open pages read it
//! again.
//!
//! The burndown and workload mini-heatmap gadgets (L14-US03) name a Scrum
//! board or a team; their data comes from the board's sprint burndown and
//! the workload heatmap, read with the reader's own rights.
//!
//! The dashboard's version covers its gadgets: every write takes its ETag
//! in `If-Match` and answers the whole dashboard with the new one, so a
//! stale tab is told instead of overwriting a newer layout.

use std::collections::HashMap;

use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::boards::{Estimation, Kind};
use domain::dashboards::{
    self as rules, Access, CHART_DEFAULT_VALUES, ChartType, Column, DEFAULT_COLUMNS, DEFAULT_PAGE_SIZE,
    GadgetFields, GadgetKind, GadgetSettings, HEATMAP_DEFAULT_WEEKS, MAX_GADGETS, MAX_OWNED, MAX_SHARES,
    ShareFields, ShareRole, ShareTarget, Source, access, can_delete, can_edit, can_share, opening,
};
use domain::validation::FieldError;
use infra::boards::Board;
use infra::dashboards::{
    self as repo, Dashboard, DashboardSummary, Gadget, GadgetInput, Placement, Share, WriteConflict,
};
use infra::saved_filters::SavedFilter;
use infra::search::Context;
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::boards::EstimationView;
use crate::etag::{etag, if_none_match, require_if_match};
use crate::extract::{AcceptLanguage, ApiJson, ApiPath, ApiQuery};
use crate::idempotency::{self, Start};
use crate::nodes::{Sight, is_tenant_admin};
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::roles::Language;
use crate::search::{GroupByBody, query_problem, search_problem};
use crate::tenant::TenantTx;

pub const TAG: &str = "dashboards";

const PATH: &str = "/api/v1/dashboards";

/// Kinds of the `dashboard` real-time signals.
const UPDATED: &str = "dashboard.updated";
const RENAMED: &str = "dashboard.renamed";
const SHARED: &str = "dashboard.shared";
const DELETED: &str = "dashboard.deleted";

/// Share candidates listed per kind, by default and at most.
const CANDIDATES_DEFAULT: usize = 10;
const CANDIDATES_MAX: usize = 50;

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
    /// What the member reading it may do: everything (`owner`), change it
    /// and its shares (`editor`), or read it (`viewer`).
    access: AccessView,
    /// Shared with anyone.
    shared: bool,
    #[schema(example = 3)]
    version: i64,
}

/// What a member may do with a dashboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = DashboardAccess)]
pub enum AccessView {
    Owner,
    Editor,
    Viewer,
}

impl From<Access> for AccessView {
    fn from(access: Access) -> Self {
        match access {
            Access::Owner => Self::Owner,
            Access::Editor => Self::Editor,
            Access::Viewer => Self::Viewer,
        }
    }
}

/// What the reader of `summary` may do with it (they see it: a viewer at
/// least).
fn access_of(summary: &DashboardSummary, reader: Uuid) -> Access {
    let roles: Vec<ShareRole> = summary
        .role
        .as_deref()
        .and_then(ShareRole::parse)
        .into_iter()
        .collect();
    access(summary.owner_id == Some(reader), &roles).unwrap_or(Access::Viewer)
}

impl DashboardSummaryView {
    fn of(summary: DashboardSummary, reader: Uuid) -> Self {
        Self {
            id: summary.id,
            access: access_of(&summary, reader).into(),
            shared: summary.shared,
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
    /// Theirs and those shared with them, by name.
    items: Vec<DashboardSummaryView>,
    /// The one to open first: the one they viewed last if they still see
    /// it, else the first; `null` when they have none.
    #[schema(required = true)]
    opening_id: Option<Uuid>,
    /// The one they chose as their home page; `null` when they chose none,
    /// or do not see it any more.
    #[schema(required = true)]
    home_id: Option<Uuid>,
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

/// The Scrum board a burndown gadget follows.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = GadgetBoard)]
pub struct GadgetBoardView {
    id: Uuid,
    #[schema(example = "Platform sprints")]
    name: String,
    /// What its sprints burn down: story points, or remaining hours.
    estimation: EstimationView,
}

/// The team a workload mini-heatmap shows.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = GadgetTeam)]
pub struct GadgetTeamView {
    id: Uuid,
    /// In the language of the request.
    #[schema(required = true, example = "Platform")]
    name: Option<String>,
}

/// Whom a dashboard is shared with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = DashboardShareTarget)]
pub enum ShareTargetView {
    Member,
    Group,
    Team,
    Organization,
}

impl From<ShareTarget> for ShareTargetView {
    fn from(target: ShareTarget) -> Self {
        match target {
            ShareTarget::Member => Self::Member,
            ShareTarget::Group => Self::Group,
            ShareTarget::Team => Self::Team,
            ShareTarget::Organization => Self::Organization,
        }
    }
}

/// What a share gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = DashboardShareRole)]
pub enum ShareRoleView {
    /// Reads it.
    Viewer,
    /// Also renames it, changes its gadgets and its shares.
    Editor,
}

impl From<ShareRole> for ShareRoleView {
    fn from(role: ShareRole) -> Self {
        match role {
            ShareRole::Viewer => Self::Viewer,
            ShareRole::Editor => Self::Editor,
        }
    }
}

/// A share of a dashboard.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DashboardShare)]
pub struct ShareView {
    id: Uuid,
    /// `member`, `group`, `team` (the members its resources are) or
    /// `organization` (every member).
    target: ShareTargetView,
    /// The member's account, the group or the team; `null`: the organization.
    #[schema(required = true)]
    target_id: Option<Uuid>,
    /// The member's name, the group's, or the team's in the language of the
    /// request; `null`: the organization.
    #[schema(required = true, example = "Platform")]
    name: Option<String>,
    role: ShareRoleView,
}

impl ShareView {
    fn of(share: Share, language: &Language) -> Option<Self> {
        let target = ShareTarget::parse(&share.target)?;
        let name = match target {
            ShareTarget::Team => share.team_name.as_ref().and_then(|names| language.label(names)),
            _ => share.name,
        };
        Some(Self {
            id: share.id,
            target: target.into(),
            target_id: share.target_id,
            name,
            role: ShareRole::parse(&share.role)?.into(),
        })
    }
}

/// A gadget, in its dashboard's order.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = Gadget)]
pub struct GadgetView {
    id: Uuid,
    /// `my_tickets`: unresolved tickets assigned to the reader;
    /// `filter_results`: the tickets of a query in columns; `counter`: how
    /// many; `chart`: counted per value of a field; `burndown`: the active
    /// sprint of a Scrum board; `workload_heatmap`: a team's occupation by
    /// week.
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
    /// The Scrum board of a `burndown`, when the reader sees it: read its
    /// active sprint with `GET /boards/{id}/sprints?state=open`, then its
    /// burndown.
    #[schema(required = true)]
    board: Option<GadgetBoardView>,
    /// Its board is gone, no longer Scrum, or no longer seen by the reader.
    board_unavailable: bool,
    /// The team of a `workload_heatmap`, when it still exists: read with
    /// `GET /workload/heatmap?scale=week&teamId=` from the current week over
    /// `settings.weeks` weeks.
    #[schema(required = true)]
    team: Option<GadgetTeamView>,
    /// Its team is gone.
    team_unavailable: bool,
}

/// What the gadgets of a dashboard refer to, as the reader sees them.
#[derive(Default)]
struct Refs {
    /// The saved filters they see.
    filters: HashMap<Uuid, SavedFilter>,
    /// The Scrum boards they see.
    boards: HashMap<Uuid, Board>,
    /// The teams, their name in the reader's language.
    teams: HashMap<Uuid, Option<String>>,
    /// The dashboard's shares.
    shares: Vec<ShareView>,
}

/// The id stored settings hold under `key` (`filterId`, `boardId`,
/// `teamId`), if any.
fn id_in(settings: &serde_json::Value, key: &str) -> Option<Uuid> {
    settings
        .get(key)
        .and_then(serde_json::Value::as_str)
        .and_then(|id| Uuid::parse_str(id).ok())
}

impl GadgetView {
    /// `gadget`, with what it refers to as the reader sees it.
    fn of(gadget: Gadget, refs: &Refs) -> Self {
        let followed = id_in(&gadget.settings, "filterId");
        let filter = followed.and_then(|id| refs.filters.get(&id));
        let board_id = id_in(&gadget.settings, "boardId");
        let board = board_id.and_then(|id| refs.boards.get(&id));
        let team_id = id_in(&gadget.settings, "teamId");
        let team = team_id.and_then(|id| refs.teams.get(&id).map(|name| (id, name)));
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
            board: board.map(|b| GadgetBoardView {
                id: b.id,
                name: b.name.clone(),
                estimation: Estimation::parse(&b.estimation).unwrap_or_default().into(),
            }),
            board_unavailable: board_id.is_some() && board.is_none(),
            team: team.map(|(id, name)| GadgetTeamView {
                id,
                name: name.clone(),
            }),
            team_unavailable: team_id.is_some() && team.is_none(),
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
    /// What the member reading it may do: everything (`owner`), change it
    /// and its shares (`editor`), or read it (`viewer`).
    access: AccessView,
    /// The member reading it may change its name, layout and gadgets.
    can_edit: bool,
    /// The member reading it may share it, change and revoke its shares.
    can_share: bool,
    /// The member reading it may delete it: its owner, or a tenant admin
    /// once it is shared.
    can_delete: bool,
    /// Whom it is shared with: the organization first, then teams, groups
    /// and members.
    shares: Vec<ShareView>,
    /// Its gadgets in order: they flow in a grid of 4 columns.
    gadgets: Vec<GadgetView>,
    #[schema(example = 3)]
    version: i64,
}

impl DashboardView {
    fn of(dashboard: Dashboard, reader: Uuid, tenant_admin: bool, mut refs: Refs) -> Self {
        let access = access_of(&dashboard.summary, reader);
        let shared = dashboard.summary.shared;
        let summary = DashboardSummaryView::of(dashboard.summary, reader);
        let shares = std::mem::take(&mut refs.shares);
        Self {
            access: access.into(),
            can_edit: can_edit(access),
            can_share: can_share(access),
            can_delete: can_delete(access, tenant_admin, shared),
            shares,
            id: summary.id,
            name: summary.name,
            owner: summary.owner,
            mine: summary.mine,
            gadgets: dashboard
                .gadgets
                .into_iter()
                .map(|g| GadgetView::of(g, &refs))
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
    /// `my_tickets`, `filter_results`, `counter`, `chart`, `burndown` or
    /// `workload_heatmap`.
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
    /// 5 to 20; 10 by default). `burndown` takes `boardId` (a Scrum board
    /// the member sees); `workload_heatmap` takes `teamId` and `weeks` (2 to
    /// 12 from the current week; 4 by default).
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
#[schema(example = json!({"dashboardId": "0193a4f2-7c1e-7d5a-9b3e-2f6c8a1d4e71"}))]
pub struct LastViewedBody {
    dashboard_id: Uuid,
}

/// The dashboard the member wants as their home page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(example = json!({"dashboardId": "0193a4f2-7c1e-7d5a-9b3e-2f6c8a1d4e71"}))]
pub struct HomeDashboardBody {
    /// `null`: none.
    #[schema(required = true)]
    dashboard_id: Option<Uuid>,
}

/// A share to add to a dashboard.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = NewDashboardShare, example = json!({
    "target": "team",
    "targetId": "0193a3c0-0000-7000-8000-000000000001",
    "role": "viewer"
}))]
pub struct NewShareBody {
    /// `member`, `group`, `team` or `organization`.
    target: String,
    /// The member's account, the group or the team; none for the
    /// organization.
    #[serde(default)]
    target_id: Option<Uuid>,
    /// `viewer` or `editor`.
    role: String,
}

/// A share's new role.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = DashboardShareFields, example = json!({"role": "editor"}))]
pub struct ShareBody {
    /// `viewer` or `editor`.
    role: String,
}

/// `?search=&limit=` of the members, groups and teams a dashboard can be
/// shared with.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CandidateParams {
    /// Part of the name, any case.
    pub search: Option<String>,
    /// Most of each kind, from 1 to 50 (default 10).
    #[param(minimum = 1, maximum = 50)]
    pub limit: Option<usize>,
}

/// Someone a dashboard can be shared with.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DashboardShareCandidate)]
pub struct CandidateView {
    /// `member`, `group` or `team`.
    target: ShareTargetView,
    /// The member's account, the group or the team.
    id: Uuid,
    /// The team's in the language of the request.
    #[schema(example = "Platform")]
    name: String,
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

/// The settings of a burndown gadget, as written.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BurndownSettingsDoc {
    #[serde(default)]
    board_id: Option<Uuid>,
}

/// The settings of a workload mini-heatmap, as written.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HeatmapSettingsDoc {
    #[serde(default)]
    team_id: Option<Uuid>,
    #[serde(default)]
    weeks: Option<i64>,
}

fn required(field: &str) -> Problem {
    Problem::validation(vec![FieldError::new(format!("settings.{field}"), "required")])
}

/// The settings of a burndown: a Scrum board the member sees.
async fn burndown_settings(
    tx: &mut TenantTx,
    raw: &serde_json::Value,
) -> Result<(GadgetSettings, serde_json::Value), Problem> {
    let doc: BurndownSettingsDoc = serde_json::from_value(raw.clone())
        .map_err(|_| Problem::validation(vec![FieldError::new("settings", "invalid")]))?;
    let id = doc.board_id.ok_or_else(|| required("boardId"))?;
    let sight = Sight::of(tx).await?;
    let board = infra::boards::find(tx, id)
        .await?
        .filter(|b| sight.sees(b.node_id))
        .ok_or_else(|| Problem::validation(vec![FieldError::new("settings.boardId", "not_found")]))?;
    if Kind::parse(&board.kind) != Some(Kind::Scrum) {
        return Err(Problem::validation(vec![FieldError::new(
            "settings.boardId",
            "not_scrum",
        )]));
    }
    let mut stored = serde_json::Map::new();
    stored.insert("boardId".to_owned(), serde_json::Value::String(id.to_string()));
    Ok((
        GadgetSettings::Burndown { board: id.as_u128() },
        serde_json::Value::Object(stored),
    ))
}

/// The settings of a workload mini-heatmap: a team of the tenant, and how
/// many weeks.
async fn heatmap_settings(
    tx: &mut TenantTx,
    raw: &serde_json::Value,
) -> Result<(GadgetSettings, serde_json::Value), Problem> {
    let doc: HeatmapSettingsDoc = serde_json::from_value(raw.clone())
        .map_err(|_| Problem::validation(vec![FieldError::new("settings", "invalid")]))?;
    let id = doc.team_id.ok_or_else(|| required("teamId"))?;
    if infra::teams::find(tx, id).await?.is_none() {
        return Err(Problem::validation(vec![FieldError::new(
            "settings.teamId",
            "not_found",
        )]));
    }
    let weeks = doc.weeks.unwrap_or(HEATMAP_DEFAULT_WEEKS);
    let mut stored = serde_json::Map::new();
    stored.insert("teamId".to_owned(), serde_json::Value::String(id.to_string()));
    stored.insert("weeks".to_owned(), serde_json::Value::from(weeks));
    Ok((
        GadgetSettings::WorkloadHeatmap {
            team: id.as_u128(),
            weeks,
        },
        serde_json::Value::Object(stored),
    ))
}

/// The settings of `kind` read from `raw`, checked against what the
/// member sees (the query runs, the filter is theirs to see, the field
/// groups, the board or team exists and is seen), and as they are stored.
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
    match kind {
        GadgetKind::Burndown => return burndown_settings(tx, raw).await,
        GadgetKind::WorkloadHeatmap => return heatmap_settings(tx, raw).await,
        _ => {}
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
        (None, None) => return Err(required("query")),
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
        GadgetKind::MyTickets | GadgetKind::Burndown | GadgetKind::WorkloadHeatmap => {
            unreachable!("read above")
        }
    };
    Ok((settings, serde_json::Value::Object(stored)))
}

/// What the gadgets of `dashboard` refer to, as the reader sees it: the
/// saved filters, Scrum boards and teams still there for them.
async fn refs_of(tx: &mut TenantTx, dashboard: &Dashboard, language: &Language) -> Result<Refs, Problem> {
    let ids = |key: &str| -> Vec<Uuid> {
        let mut ids: Vec<Uuid> = dashboard
            .gadgets
            .iter()
            .filter_map(|g| id_in(&g.settings, key))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    };
    let (filters, boards, teams) = (ids("filterId"), ids("boardId"), ids("teamId"));
    let mut refs = Refs::default();
    if !filters.is_empty() {
        let reader = tx.account_id();
        refs.filters = infra::saved_filters::list(tx, reader)
            .await?
            .into_iter()
            .map(|f| (f.id, f))
            .collect();
    }
    if !boards.is_empty() {
        let sight = Sight::of(tx).await?;
        for id in boards {
            if let Some(board) = infra::boards::find(tx, id).await?
                && sight.sees(board.node_id)
                && Kind::parse(&board.kind) == Some(Kind::Scrum)
            {
                refs.boards.insert(id, board);
            }
        }
    }
    for id in teams {
        if let Some(team) = infra::teams::find(tx, id).await? {
            refs.teams.insert(id, language.label(&team.name_translations));
        }
    }
    refs.shares = repo::shares(tx, dashboard.summary.id)
        .await?
        .into_iter()
        .filter_map(|share| ShareView::of(share, language))
        .collect();
    Ok(refs)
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
    if !can_edit(access_of(&dashboard.summary, tx.account_id())) {
        return Err(
            Problem::new(ErrorCode::Forbidden).with_detail("only its owner and editors change a dashboard")
        );
    }
    Ok(dashboard)
}

/// The dashboard `id`, if the member may change its shares.
async fn shareable(tx: &mut TenantTx, id: Uuid) -> Result<Dashboard, Problem> {
    let dashboard = visible(tx, id).await?;
    if !can_share(access_of(&dashboard.summary, tx.account_id())) {
        return Err(
            Problem::new(ErrorCode::Forbidden).with_detail("only its owner and editors share a dashboard")
        );
    }
    Ok(dashboard)
}

/// The dashboard `id` as it now stands, with its ETag; commits.
async fn answer(
    mut tx: TenantTx,
    accept: &AcceptLanguage,
    id: Uuid,
    status: StatusCode,
) -> Result<Response, Problem> {
    let language = Language::of(&tx, accept);
    let dashboard = visible(&mut tx, id).await?;
    let version = dashboard.summary.version;
    let refs = refs_of(&mut tx, &dashboard, &language).await?;
    let view = DashboardView::of(dashboard, tx.account_id(), is_tenant_admin(&tx), refs);
    tx.commit().await?;
    Ok(with_etag((status, ApiJson(view)).into_response(), version))
}

/// `GET /api/v1/dashboards`.
#[utoipa::path(
    get,
    path = "/dashboards",
    tag = TAG,
    security(("session" = []), ("bearer" = ["dashboards:read"])),
    operation_id = "listDashboards",
    summary = "List the member's dashboards",
    description = "Theirs and those shared with them, by name, with the one to open first and the one \
                   chosen as their home page.",
    responses(
        (status = 200, description = "The dashboards", body = DashboardList),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list(mut tx: TenantTx) -> Result<ApiJson<DashboardList>, Problem> {
    let reader = tx.account_id();
    let dashboards = repo::list(&mut tx, reader).await?;
    let last = repo::last_viewed(&mut tx, reader).await?;
    let home = repo::home(&mut tx, reader).await?;
    tx.commit().await?;
    let ids: Vec<u128> = dashboards.iter().map(|d| d.id.as_u128()).collect();
    let opening_id = opening(last.map(|id| id.as_u128()), &ids).map(Uuid::from_u128);
    let home_id = home.filter(|id| dashboards.iter().any(|d| d.id == *id));
    Ok(ApiJson(DashboardList {
        items: dashboards
            .into_iter()
            .map(|d| DashboardSummaryView::of(d, reader))
            .collect(),
        opening_id,
        home_id,
    }))
}

/// `POST /api/v1/dashboards`: idempotent with `Idempotency-Key`.
#[utoipa::path(
    post,
    path = "/dashboards",
    tag = TAG,
    security(("session" = []), ("bearer" = ["dashboards:write"])),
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
        (status = 403, description = "`csrf.invalid`; `service_account.not_allowed`: a service account's token", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`dashboard.limit`, or `idempotency_key.in_flight`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 422, description = "`Idempotency-Key` already used for another request", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiJson(body): ApiJson<NewDashboardBody>,
) -> Result<Response, Problem> {
    let owner = tx.person()?;
    let key = match idempotency::start(&mut tx, &headers, &format!("POST {PATH}"), &body).await? {
        Start::Proceed(key) => key,
        Start::Replay(response) => return Ok(response),
    };
    rules::validate_name(&body.name).map_err(Problem::validation)?;
    if usize::try_from(repo::count_owned(&mut tx, owner).await?).unwrap_or(usize::MAX) >= MAX_OWNED {
        return Err(Problem::new(ErrorCode::DashboardLimit));
    }
    let id = infra::id::new_id();
    repo::insert(&mut tx, id, owner, &body.name).await?;
    tracing::info!(target: "audit", actor = %owner, dashboard = %id, "dashboard created");
    let dashboard = visible(&mut tx, id).await?;
    let version = dashboard.summary.version;
    let view = DashboardView::of(dashboard, owner, is_tenant_admin(&tx), Refs::default());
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
    security(("session" = []), ("bearer" = ["dashboards:read"])),
    operation_id = "getDashboard",
    summary = "Read a dashboard",
    description = "One the member owns or that is shared with them, with its shares and its gadgets in order.",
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
        (status = 404, description = "No such dashboard in this tenant, or not shared with the member", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn read(
    mut tx: TenantTx,
    accept: AcceptLanguage,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Response, Problem> {
    let language = Language::of(&tx, &accept);
    let dashboard = visible(&mut tx, id).await?;
    let version = dashboard.summary.version;
    let refs = refs_of(&mut tx, &dashboard, &language).await?;
    let view = DashboardView::of(dashboard, tx.account_id(), is_tenant_admin(&tx), refs);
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
    security(("session" = []), ("bearer" = ["dashboards:write"])),
    operation_id = "updateDashboard",
    summary = "Rename a dashboard and lay its gadgets out",
    description = "Its owner or an editor: its name, and every gadget in its new order with its size.",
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
        (status = 403, description = "`forbidden`: neither its owner nor an editor; or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such dashboard in this tenant, or not shared with the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The dashboard changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn update(
    mut tx: TenantTx,
    accept: AcceptLanguage,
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
    let renamed = body.name.trim() != dashboard.summary.name;
    repo::signal(&mut tx, id, if renamed { RENAMED } else { UPDATED }).await?;
    tracing::info!(target: "audit", actor = %tx.account_id(), dashboard = %id, "dashboard laid out");
    answer(tx, &accept, id, StatusCode::OK).await
}

/// `DELETE /api/v1/dashboards/{id}`: requires `If-Match`.
#[utoipa::path(
    delete,
    path = "/dashboards/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["dashboards:write"])),
    operation_id = "deleteDashboard",
    summary = "Delete a dashboard",
    description = "Its owner, or a tenant admin once it is shared; with its gadgets and shares.",
    params(
        ("id" = Uuid, Path, description = "Id of the dashboard"),
        ("If-Match" = String, Header, description = "ETag of the dashboard, or `*`"),
    ),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not its owner (nor a tenant admin, once shared); or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such dashboard in this tenant, or not shared with the member", body = ProblemBody, content_type = PROBLEM_JSON),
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
    let access = access_of(&dashboard.summary, actor);
    if !can_delete(access, is_tenant_admin(&tx), dashboard.summary.shared) {
        return Err(Problem::new(ErrorCode::Forbidden).with_detail("only its owner deletes a dashboard"));
    }
    let if_match = require_if_match(&headers)?;
    repo::delete(&mut tx, id, if_match.versions())
        .await?
        .map_err(conflict_problem)?;
    repo::signal(&mut tx, id, DELETED).await?;
    tracing::info!(target: "audit", actor = %actor, dashboard = %id, "dashboard deleted");
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/v1/dashboards/{id}/gadgets`: requires `If-Match`.
#[utoipa::path(
    post,
    path = "/dashboards/{id}/gadgets",
    tag = TAG,
    security(("session" = []), ("bearer" = ["dashboards:write"])),
    operation_id = "addGadget",
    summary = "Add a gadget to a dashboard",
    description = "Its owner or an editor: the gadget goes last, 30 per dashboard at most. Answers the whole \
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
        (status = 403, description = "`forbidden`: neither its owner nor an editor; or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such dashboard in this tenant, or not shared with the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`dashboard.gadget_limit`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The dashboard changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn add_gadget(
    mut tx: TenantTx,
    accept: AcceptLanguage,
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
    repo::signal(&mut tx, id, UPDATED).await?;
    tracing::info!(target: "audit", actor = %tx.account_id(), dashboard = %id, gadget = %gadget, kind = kind.as_str(), "gadget added");
    answer(tx, &accept, id, StatusCode::CREATED).await
}

/// `PUT /api/v1/dashboards/{id}/gadgets/{gadgetId}`: requires `If-Match`.
#[utoipa::path(
    put,
    path = "/dashboards/{id}/gadgets/{gadgetId}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["dashboards:write"])),
    operation_id = "updateGadget",
    summary = "Change a gadget",
    description = "Its dashboard's owner or an editor: its title, size and settings; its kind stays.",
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
        (status = 403, description = "`forbidden`: neither its owner nor an editor; or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such dashboard or gadget, or not shared with the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The dashboard changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn update_gadget(
    mut tx: TenantTx,
    accept: AcceptLanguage,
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
    repo::signal(&mut tx, id, UPDATED).await?;
    tracing::info!(target: "audit", actor = %tx.account_id(), dashboard = %id, gadget = %gadget_id, "gadget changed");
    answer(tx, &accept, id, StatusCode::OK).await
}

/// `DELETE /api/v1/dashboards/{id}/gadgets/{gadgetId}`: requires `If-Match`.
#[utoipa::path(
    delete,
    path = "/dashboards/{id}/gadgets/{gadgetId}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["dashboards:write"])),
    operation_id = "removeGadget",
    summary = "Remove a gadget from a dashboard",
    description = "Its dashboard's owner or an editor; the gadgets after it move up one place. Answers the \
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
        (status = 403, description = "`forbidden`: neither its owner nor an editor; or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such dashboard or gadget, or not shared with the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The dashboard changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn remove_gadget(
    mut tx: TenantTx,
    accept: AcceptLanguage,
    headers: HeaderMap,
    ApiPath((id, gadget_id)): ApiPath<(Uuid, Uuid)>,
) -> Result<Response, Problem> {
    editable(&mut tx, id).await?;
    let if_match = require_if_match(&headers)?;
    repo::remove_gadget(&mut tx, id, if_match.versions(), gadget_id)
        .await?
        .map_err(conflict_problem)?;
    repo::signal(&mut tx, id, UPDATED).await?;
    tracing::info!(target: "audit", actor = %tx.account_id(), dashboard = %id, gadget = %gadget_id, "gadget removed");
    answer(tx, &accept, id, StatusCode::OK).await
}

/// `PUT /api/v1/dashboards/last-viewed`.
#[utoipa::path(
    put,
    path = "/dashboards/last-viewed",
    tag = TAG,
    security(("session" = []), ("bearer" = ["dashboards:write"])),
    operation_id = "setLastViewedDashboard",
    summary = "Record the dashboard the member viewed last",
    description = "The dashboards page opens it first next time (`openingId` of the list).",
    request_body = LastViewedBody,
    responses(
        (status = 204, description = "Recorded"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`csrf.invalid`; `service_account.not_allowed`: a service account's token", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such dashboard in this tenant, or not shared with the member", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn set_last_viewed(
    mut tx: TenantTx,
    ApiJson(body): ApiJson<LastViewedBody>,
) -> Result<StatusCode, Problem> {
    let reader = tx.person()?;
    visible(&mut tx, body.dashboard_id).await?;
    repo::set_last_viewed(&mut tx, reader, body.dashboard_id).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /api/v1/dashboards/home`.
#[utoipa::path(
    put,
    path = "/dashboards/home",
    tag = TAG,
    security(("session" = []), ("bearer" = ["dashboards:write"])),
    operation_id = "setHomeDashboard",
    summary = "Choose the member's home page",
    description = "The home page shows that dashboard (`homeId` of the list), one of theirs or shared with \
                   them; `null`: none.",
    request_body = HomeDashboardBody,
    responses(
        (status = 204, description = "Recorded"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`csrf.invalid`; `service_account.not_allowed`: a service account's token", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such dashboard in this tenant, or not shared with the member", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn set_home(
    mut tx: TenantTx,
    ApiJson(body): ApiJson<HomeDashboardBody>,
) -> Result<StatusCode, Problem> {
    let reader = tx.person()?;
    if let Some(id) = body.dashboard_id {
        visible(&mut tx, id).await?;
    }
    repo::set_home(&mut tx, reader, body.dashboard_id).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/v1/dashboards/share-candidates`.
#[utoipa::path(
    get,
    path = "/dashboards/share-candidates",
    tag = TAG,
    security(("session" = []), ("bearer" = ["dashboards:read"])),
    operation_id = "listDashboardShareCandidates",
    summary = "Search whom a dashboard can be shared with",
    description = "Active members, then groups, then teams, whose name holds `search`, each by name \
                   (`limit` of each). Any member.",
    params(CandidateParams),
    responses(
        (status = 200, description = "The candidates", body = Vec<CandidateView>),
        (status = 400, description = "Invalid `limit`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn share_candidates(
    mut tx: TenantTx,
    accept: AcceptLanguage,
    ApiQuery(params): ApiQuery<CandidateParams>,
) -> Result<ApiJson<Vec<CandidateView>>, Problem> {
    let limit = params.limit.unwrap_or(CANDIDATES_DEFAULT);
    if !(1..=CANDIDATES_MAX).contains(&limit) {
        return Err(Problem::new(ErrorCode::InvalidQuery).with_detail("limit: 1 to 50"));
    }
    let language = Language::of(&tx, &accept);
    let search = params.search.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let (members, groups) = repo::candidates(&mut tx, search, limit).await?;
    let needle = search.map(str::to_lowercase);
    let mut teams: Vec<CandidateView> = infra::teams::list(&mut tx)
        .await?
        .into_iter()
        .filter_map(|team| {
            let name = language.label(&team.name_translations)?;
            needle
                .as_deref()
                .is_none_or(|n| name.to_lowercase().contains(n))
                .then_some(CandidateView {
                    target: ShareTargetView::Team,
                    id: team.id,
                    name,
                })
        })
        .collect();
    teams.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.id.cmp(&b.id))
    });
    teams.truncate(limit);
    tx.commit().await?;
    let of = |target: ShareTargetView| {
        move |c: repo::Candidate| CandidateView {
            target,
            id: c.id,
            name: c.name,
        }
    };
    Ok(ApiJson(
        members
            .into_iter()
            .map(of(ShareTargetView::Member))
            .chain(groups.into_iter().map(of(ShareTargetView::Group)))
            .chain(teams)
            .collect(),
    ))
}

/// `POST /api/v1/dashboards/{id}/shares`: requires `If-Match`.
#[utoipa::path(
    post,
    path = "/dashboards/{id}/shares",
    tag = TAG,
    security(("session" = []), ("bearer" = ["dashboards:write"])),
    operation_id = "addDashboardShare",
    summary = "Share a dashboard",
    description = "Its owner or an editor: with a member, a group, a team (the members its resources \
                   are) or the whole organization, as `viewer` or `editor`; 50 shares at most. Those \
                   it is shared with see the gadgets with their own rights. Answers the whole \
                   dashboard with its new ETag.",
    params(
        ("id" = Uuid, Path, description = "Id of the dashboard"),
        ("If-Match" = String, Header, description = "ETag of the dashboard, or `*`"),
    ),
    request_body = NewShareBody,
    responses(
        (status = 201, description = "Shared: the dashboard", body = DashboardView, headers(
            ("ETag" = String, description = "New version of the dashboard"),
        )),
        (status = 400, description = "`validation_failed` (`target`, `role`: `not_allowed`; `target`: \
                                      `duplicate` when already shared with them; `targetId`: `required`, \
                                      `not_allowed`, `not_found`, `owner`)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: neither its owner nor an editor; or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such dashboard in this tenant, or not shared with the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`dashboard.share_limit`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The dashboard changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn add_share(
    mut tx: TenantTx,
    accept: AcceptLanguage,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<NewShareBody>,
) -> Result<Response, Problem> {
    let dashboard = shareable(&mut tx, id).await?;
    let if_match = require_if_match(&headers)?;
    let fields = ShareFields {
        target: &body.target,
        target_id: body.target_id.map(|id| id.as_u128()),
        role: &body.role,
    };
    let owner = dashboard.summary.owner_id.map(|id| id.as_u128());
    let (target, role) = rules::validate_share(&fields, owner).map_err(Problem::validation)?;
    let target_id = body.target_id.filter(|_| target.names_one());
    if let Some(target_id) = target_id
        && !repo::target_exists(&mut tx, target.as_str(), target_id).await?
    {
        return Err(Problem::validation(vec![FieldError::new(
            "targetId",
            "not_found",
        )]));
    }
    if usize::try_from(repo::count_shares(&mut tx, id).await?).unwrap_or(usize::MAX) >= MAX_SHARES {
        return Err(Problem::new(ErrorCode::ShareLimit));
    }
    let share = infra::id::new_id();
    let added = repo::add_share(
        &mut tx,
        id,
        if_match.versions(),
        share,
        target.as_str(),
        target_id,
        role.as_str(),
    )
    .await?
    .map_err(conflict_problem)?;
    if !added {
        return Err(Problem::validation(vec![FieldError::new("target", "duplicate")]));
    }
    repo::signal(&mut tx, id, SHARED).await?;
    tracing::info!(
        target: "audit", actor = %tx.account_id(), dashboard = %id, share = %share,
        to = target.as_str(), role = role.as_str(), "dashboard shared"
    );
    answer(tx, &accept, id, StatusCode::CREATED).await
}

/// `PUT /api/v1/dashboards/{id}/shares/{shareId}`: requires `If-Match`.
#[utoipa::path(
    put,
    path = "/dashboards/{id}/shares/{shareId}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["dashboards:write"])),
    operation_id = "updateDashboardShare",
    summary = "Change the role a share gives",
    description = "Its dashboard's owner or an editor. Answers the whole dashboard with its new ETag.",
    params(
        ("id" = Uuid, Path, description = "Id of the dashboard"),
        ("shareId" = Uuid, Path, description = "Id of the share"),
        ("If-Match" = String, Header, description = "ETag of the dashboard, or `*`"),
    ),
    request_body = ShareBody,
    responses(
        (status = 200, description = "The dashboard", body = DashboardView, headers(
            ("ETag" = String, description = "New version of the dashboard"),
        )),
        (status = 400, description = "`validation_failed` (`role`: `not_allowed`)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: neither its owner nor an editor; or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such dashboard or share, or not shared with the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The dashboard changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn update_share(
    mut tx: TenantTx,
    accept: AcceptLanguage,
    headers: HeaderMap,
    ApiPath((id, share)): ApiPath<(Uuid, Uuid)>,
    ApiJson(body): ApiJson<ShareBody>,
) -> Result<Response, Problem> {
    shareable(&mut tx, id).await?;
    let if_match = require_if_match(&headers)?;
    let role = rules::validate_role(&body.role).map_err(Problem::validation)?;
    repo::update_share(&mut tx, id, if_match.versions(), share, role.as_str())
        .await?
        .map_err(conflict_problem)?;
    repo::signal(&mut tx, id, SHARED).await?;
    tracing::info!(
        target: "audit", actor = %tx.account_id(), dashboard = %id, share = %share,
        role = role.as_str(), "dashboard share changed"
    );
    answer(tx, &accept, id, StatusCode::OK).await
}

/// `DELETE /api/v1/dashboards/{id}/shares/{shareId}`: requires `If-Match`.
#[utoipa::path(
    delete,
    path = "/dashboards/{id}/shares/{shareId}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["dashboards:write"])),
    operation_id = "removeDashboardShare",
    summary = "Revoke a share",
    description = "Its dashboard's owner or an editor: those it named no longer see the dashboard, \
                   unless another share still gives it to them. Answers the whole dashboard with its \
                   new ETag, or 204 when the member revoked their own access.",
    params(
        ("id" = Uuid, Path, description = "Id of the dashboard"),
        ("shareId" = Uuid, Path, description = "Id of the share"),
        ("If-Match" = String, Header, description = "ETag of the dashboard, or `*`"),
    ),
    responses(
        (status = 200, description = "Revoked: the dashboard", body = DashboardView, headers(
            ("ETag" = String, description = "New version of the dashboard"),
        )),
        (status = 204, description = "Revoked: the member no longer sees the dashboard"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: neither its owner nor an editor; or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such dashboard or share, or not shared with the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The dashboard changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn remove_share(
    mut tx: TenantTx,
    accept: AcceptLanguage,
    headers: HeaderMap,
    ApiPath((id, share)): ApiPath<(Uuid, Uuid)>,
) -> Result<Response, Problem> {
    shareable(&mut tx, id).await?;
    let if_match = require_if_match(&headers)?;
    repo::remove_share(&mut tx, id, if_match.versions(), share)
        .await?
        .map_err(conflict_problem)?;
    repo::signal(&mut tx, id, SHARED).await?;
    let actor = tx.account_id();
    tracing::info!(target: "audit", actor = %actor, dashboard = %id, share = %share, "dashboard share revoked");
    if repo::find(&mut tx, actor, id).await?.is_none() {
        tx.commit().await?;
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    answer(tx, &accept, id, StatusCode::OK).await
}
