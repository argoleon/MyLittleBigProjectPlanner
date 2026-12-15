//! The Gantt chart's data (specification §7, L12-US02): `POST /api/v1/gantt`.
//!
//! A query of the language picks the tickets, as the search does: over the
//! projects the member sees, dates in their time zone, in the query's
//! order. They come back grouped by project, each project once with a
//! summary over its tickets (`project IN descendantsOf("PROG-X")` reaching
//! a project twice still shows it once), with how far each ticket is, and
//! the finish-to-start dependencies between them: the "blocks" and
//! "depends on" links. 5,000 tickets at most; beyond, `truncated`.
//!
//! Each dependency carries its lag in working days and, on the
//! organization's calendar, the first day its successor may start and
//! whether it starts earlier (violated, L12-US04): shown, never moved.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use domain::dependencies::{MAX_LAG_DAYS, earliest_start, violated};
use domain::gantt::{
    MAX_ROWS, finish_to_start, group_by_project, project_progress, summary_span, ticket_progress,
};
use domain::links::LinkType;
use domain::workflows::Category;
use infra::capacity::{local_date, sql_date};
use infra::full_text::Audience;
use infra::search::Context;
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use time::Date;
use utoipa::ToSchema;

use crate::extract::{AcceptLanguage, ApiJson};
use crate::issue_changes::require_edit;
use crate::issues::{Content, PersonView, StatusView, TypeView, person};
use crate::nodes::{Sight, ensure_changeable};
use crate::problem::{PROBLEM_JSON, Problem, ProblemBody};
use crate::roles::Language;
use crate::search::{query_problem, search_problem};
use crate::tenant::{AppState, TenantTx};

pub const TAG: &str = "gantt";

/// What a Gantt shows.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = GanttBody, example = json!({"query": "project IN descendantsOf(\"PROG-MODSI\") ORDER BY start"}))]
pub struct GanttBody {
    /// A query of the language (specification §6), usually a project, a
    /// program or a portfolio through `descendantsOf`, with its order.
    query: String,
}

/// A project of the Gantt: its summary row.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = GanttProject)]
pub struct ProjectView {
    id: Uuid,
    #[schema(example = "PLAT")]
    key: String,
    #[schema(example = "Identity platform")]
    name: String,
    /// The earliest start of its tickets shown; none if none is dated.
    #[schema(required = true)]
    start: Option<Date>,
    /// The latest end of its tickets shown.
    #[schema(required = true)]
    end: Option<Date>,
    /// The share of its tickets shown that are done, in percent.
    #[schema(example = 40)]
    progress: u8,
    /// The member may reschedule its tickets (`edit`, not archived).
    can_edit: bool,
}

/// A ticket of the Gantt: a bar, or a milestone's diamond.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = GanttTicket)]
pub struct RowView {
    id: Uuid,
    #[schema(example = "PLAT-142")]
    key: String,
    #[schema(example = "Migrate the authentication to OIDC")]
    summary: String,
    /// The project it is grouped under.
    project_id: Uuid,
    #[serde(rename = "type")]
    issue_type: TypeView,
    status: StatusView,
    #[schema(required = true)]
    assignee: Option<PersonView>,
    /// Without dates, listed with no bar; with one, a bar of that day.
    #[schema(required = true)]
    start_date: Option<Date>,
    #[schema(required = true)]
    due_date: Option<Date>,
    /// How far it is, in percent: the share of its children done, else by
    /// its status category (to do 0, in progress 50, done 100).
    #[schema(example = 50)]
    progress: u8,
    /// Of a milestone type: a diamond on its day.
    milestone: bool,
    /// Its version, for `If-Match` when rescheduling it.
    #[schema(example = 3)]
    version: i64,
    /// How many assignments it has: a move may take them along.
    #[schema(example = 2)]
    assignment_count: u32,
}

/// A finish-to-start dependency: the successor starts once the predecessor
/// is finished.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = GanttDependency)]
pub struct DependencyView {
    /// The link between the two tickets.
    id: Uuid,
    predecessor_id: Uuid,
    successor_id: Uuid,
    /// Working days the successor waits after the predecessor ends
    /// (negative: it may overlap).
    #[schema(example = 2)]
    lag_days: i32,
    /// The first day the successor may start; none while the predecessor
    /// has no date.
    #[schema(value_type = Option<String>, format = Date, required = true)]
    earliest_start: Option<Date>,
    /// The successor starts before `earliestStart`.
    violated: bool,
}

/// The Gantt of a query.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = Gantt)]
pub struct GanttView {
    /// The projects, each once, in the order their first ticket comes.
    projects: Vec<ProjectView>,
    /// The tickets, project after project, in the query's order within each.
    rows: Vec<RowView>,
    /// The dependencies between two tickets shown.
    dependencies: Vec<DependencyView>,
    /// More tickets match than the Gantt shows (`maxRows`): refine the query.
    truncated: bool,
    #[schema(example = 5000)]
    max_rows: u32,
}

/// The category of the status `status` in `content`.
fn category_of(content: &Content, status: Uuid) -> Category {
    content
        .workflows
        .statuses
        .iter()
        .find(|s| s.item_id == status)
        .and_then(|s| Category::parse(&s.category))
        .unwrap_or(Category::Todo)
}

/// Whether the member reschedules tickets of `project`: `edit` on it (tenant
/// admins always), and it is not archived.
async fn can_edit(state: &AppState, tx: &mut TenantTx, project: Uuid) -> Result<bool, Problem> {
    let Some(node) = infra::nodes::find(tx, project).await? else {
        return Ok(false);
    };
    if ensure_changeable(&node).is_err() {
        return Ok(false);
    }
    Ok(require_edit(state, tx, project).await.is_ok())
}

/// The finish-to-start dependencies of `links` between tickets of `dates`,
/// each with its earliest start and whether it is violated, on the
/// organization's calendar.
async fn dependency_views(
    tx: &mut TenantTx,
    links: Vec<infra::links::StoredLink>,
    dates: &HashMap<Uuid, (Option<Date>, Option<Date>)>,
) -> Result<Vec<DependencyView>, Problem> {
    let local = |date: Option<Date>| date.and_then(local_date);
    let found: Vec<(infra::links::StoredLink, Uuid, Uuid)> = links
        .into_iter()
        .filter_map(|link| {
            let (predecessor, successor) = finish_to_start(link.link_type, link.source_id, link.target_id)?;
            Some((link, predecessor, successor))
        })
        .collect();
    // The organization's calendar over every date involved, and as far as
    // the longest lag reaches.
    let involved: Vec<domain::dates::Date> = found
        .iter()
        .flat_map(|(_, p, s)| [dates.get(p), dates.get(s)])
        .flatten()
        .flat_map(|(start, due)| [local(*start), local(*due)])
        .flatten()
        .collect();
    let calendar_inputs = match (involved.iter().min(), involved.iter().max()) {
        (Some(first), Some(last)) => {
            let reach = MAX_LAG_DAYS * 2 + 30;
            match (sql_date(first.add_days(-reach)), sql_date(last.add_days(reach))) {
                (Some(from), Some(to)) => Some(infra::day_capacity::load(tx, &[], from, to).await?),
                _ => None,
            }
        }
        _ => None,
    };
    let levels = calendar_inputs
        .as_ref()
        .map(infra::day_capacity::CapacityInputs::tenant_levels)
        .unwrap_or_default();
    let calendar = calendar_inputs
        .as_ref()
        .map(|inputs| inputs.default_calendar(&levels));
    let working = |day: domain::dates::Date| calendar.as_ref().is_some_and(|c| c.day(day).scheduled > 0);
    Ok(found
        .into_iter()
        .map(|(link, predecessor_id, successor_id)| {
            let before = dates.get(&predecessor_id).copied().unwrap_or((None, None));
            let after = dates.get(&successor_id).copied().unwrap_or((None, None));
            let end = local(before.1.or(before.0));
            let earliest = end.and_then(|end| earliest_start(end, link.lag_days, working));
            let violated = violated(
                (local(before.0), local(before.1)),
                (local(after.0), local(after.1)),
                link.lag_days,
                working,
            );
            DependencyView {
                id: link.id,
                predecessor_id,
                successor_id,
                lag_days: link.lag_days,
                earliest_start: earliest.and_then(sql_date),
                violated,
            }
        })
        .collect())
}

/// `POST /api/v1/gantt`.
#[utoipa::path(
    post,
    path = "/gantt",
    tag = TAG,
    security(("session" = []), ("bearer" = ["workload:read"])),
    operation_id = "ganttOfQuery",
    summary = "The Gantt chart of a query",
    description = "Runs a query of the language over the tickets of the projects the member sees, as \
                   the search does (dates in the member's time zone, in the query's order), and \
                   returns them for the Gantt chart (specification §7): grouped by project, each \
                   project once with its summary (earliest start, latest end, share of tickets \
                   done), each ticket with its dates, assignee, progress and whether it is a \
                   milestone, and the finish-to-start dependencies between them (the \"blocks\" and \
                   \"depends on\" links). At most `maxRows` tickets; `truncated` when more match.",
    params(("Accept-Language" = Option<String>, Header, description = "Language of the labels")),
    request_body = GanttBody,
    responses(
        (status = 200, description = "The Gantt", body = GanttView),
        (status = 400, description = "`query.invalid` (see `query`)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn gantt(
    State(state): State<AppState>,
    mut tx: TenantTx,
    accept: AcceptLanguage,
    ApiJson(body): ApiJson<GanttBody>,
) -> Result<Response, Problem> {
    let query = domain::query::parse(&body.query).map_err(|e| query_problem(&e))?;
    let account = tx.account_id();
    let sight = Sight::of(&mut tx).await?;
    let visible = sight.visible();
    let time_zone = infra::search::time_zone_of(&mut tx, account).await?;
    let context = Context {
        account_id: account,
        time_zone: &time_zone,
        visible_projects: visible.as_deref(),
        audience: Audience::Members,
    };
    // One more than shown, to tell when there are more.
    let mut page = infra::search::search(&mut tx, &query, &context, None, MAX_ROWS + 1, false)
        .await
        .map_err(search_problem)?;
    let truncated = page.items.len() > MAX_ROWS;
    page.items.truncate(MAX_ROWS);

    let project_ids: Vec<Uuid> = page
        .items
        .iter()
        .map(|i| i.project_id)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let projects: HashMap<Uuid, infra::search::ProjectOfPage> =
        infra::search::projects_of(&mut tx, &project_ids)
            .await?
            .into_iter()
            .map(|p| (p.id, p))
            .collect();
    let mut contents: BTreeMap<Uuid, Content> = BTreeMap::new();
    for config in projects.values().filter_map(|p| p.config_id) {
        if let std::collections::btree_map::Entry::Vacant(entry) = contents.entry(config) {
            entry.insert(Content::of_config(&mut tx, config).await?);
        }
    }
    let content_of = |project: Uuid| {
        projects
            .get(&project)
            .and_then(|p| p.config_id)
            .and_then(|c| contents.get(&c))
    };

    let ids: Vec<Uuid> = page.items.iter().map(|i| i.id).collect();
    let dates: HashMap<Uuid, (Option<Date>, Option<Date>)> = page
        .items
        .iter()
        .map(|i| (i.id, (i.start_date, i.due_date)))
        .collect();
    let mut children: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
    for child in infra::gantt::children_of(&mut tx, &ids).await? {
        children.entry(child.parent_id).or_default().push(child.status_id);
    }
    let assignment_counts: HashMap<Uuid, u32> = infra::gantt::assignment_counts(&mut tx, &ids)
        .await?
        .into_iter()
        .map(|(id, count)| (id, u32::try_from(count).unwrap_or(u32::MAX)))
        .collect();
    let mut editable: HashMap<Uuid, bool> = HashMap::with_capacity(projects.len());
    for project in projects.keys() {
        editable.insert(*project, can_edit(&state, &mut tx, *project).await?);
    }
    let links = infra::links::among(&mut tx, &ids, &[LinkType::Blocks, LinkType::DependsOn]).await?;
    let language = Language::of(&tx, &accept);

    let groups = group_by_project(
        page.items
            .into_iter()
            .filter(|issue| content_of(issue.project_id).is_some())
            .map(|issue| (issue.project_id, issue)),
    );
    let mut project_views = Vec::with_capacity(groups.len());
    let mut rows = Vec::with_capacity(ids.len());
    for (project_id, issues) in groups {
        let (Some(project), Some(content)) = (projects.get(&project_id), content_of(project_id)) else {
            continue;
        };
        let categories: Vec<Category> = issues.iter().map(|i| category_of(content, i.status_id)).collect();
        let span = summary_span(issues.iter().map(|i| (i.start_date, i.due_date)));
        project_views.push(ProjectView {
            id: project.id,
            key: project.key.clone(),
            name: project.name.clone(),
            start: span.map(|(start, _)| start),
            end: span.map(|(_, end)| end),
            progress: project_progress(&categories),
            can_edit: editable.get(&project_id).copied().unwrap_or(false),
        });
        for (issue, category) in issues.into_iter().zip(categories) {
            let child_categories: Vec<Category> = children
                .get(&issue.id)
                .map(|statuses| statuses.iter().map(|s| category_of(content, *s)).collect())
                .unwrap_or_default();
            let milestone = content
                .types
                .iter()
                .any(|t| t.item_id == issue.type_id && t.is_milestone);
            rows.push(RowView {
                id: issue.id,
                key: issue.key,
                summary: issue.summary,
                project_id,
                issue_type: language.type_of(content, issue.type_id),
                status: language.status_view(content, issue.status_id),
                assignee: person(issue.assignee_id, issue.assignee_name.as_ref()),
                start_date: issue.start_date,
                due_date: issue.due_date,
                progress: ticket_progress(category, &child_categories),
                milestone,
                version: issue.version,
                assignment_count: assignment_counts.get(&issue.id).copied().unwrap_or(0),
            });
        }
    }
    let dependencies = dependency_views(&mut tx, links, &dates).await?;
    tx.commit().await?;
    let mut response = ApiJson(GanttView {
        projects: project_views,
        rows,
        dependencies,
        truncated,
        max_rows: u32::try_from(MAX_ROWS).unwrap_or(u32::MAX),
    })
    .into_response();
    language.headers(&mut response);
    Ok(response)
}
