//! The progress of epics (specification §6, L09-US07): on an epic's page
//! (`expand=progress`) and in the backlog of Scrum boards.

use std::collections::{BTreeMap, HashMap};

use domain::epics::{Child, Progress, Share};
use domain::workflows::Category;
use infra::uuid::Uuid;
use serde::Serialize;
use utoipa::ToSchema;

use crate::issues::Content;
use crate::problem::Problem;
use crate::tenant::TenantTx;

/// The tickets of one status category.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = EpicShare)]
pub struct ShareView {
    #[schema(example = 4)]
    count: u32,
    /// Their story points.
    #[schema(example = 21.0)]
    points: f64,
    /// Their original estimates, in hours.
    #[schema(example = 52.5)]
    hours: f64,
}

impl From<Share> for ShareView {
    fn from(s: Share) -> Self {
        Self {
            count: s.count,
            points: s.points,
            hours: s.hours,
        }
    }
}

/// How far an epic is: the tickets under it the member sees (sub-tasks
/// left out) by status category.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = EpicProgress)]
pub struct ProgressView {
    todo: ShareView,
    in_progress: ShareView,
    done: ShareView,
    #[schema(example = 10)]
    total: u32,
    /// The share of its tickets done, in whole percent (rounded down).
    #[schema(example = 40)]
    done_percent: u32,
}

impl From<Progress> for ProgressView {
    fn from(p: Progress) -> Self {
        Self {
            todo: p.todo.into(),
            in_progress: p.in_progress.into(),
            done: p.done.into(),
            total: p.total(),
            done_percent: p.done_percent(),
        }
    }
}

/// Whether the type `type_id` of `content` is an epic.
pub(crate) fn is_epic(content: &Content, type_id: Uuid) -> bool {
    content
        .types
        .iter()
        .any(|t| t.item_id == type_id && t.color == "epic")
}

/// The value of the number field `key` in `fields`, as `content` defines it.
fn number(content: &Content, fields: &serde_json::Value, key: &str) -> Option<f64> {
    let field = content.fields.iter().find(|f| f.key == key)?;
    fields
        .get(field.item_id.to_string())
        .and_then(serde_json::Value::as_f64)
}

/// The progress of each of `epics`, from the tickets under them in the
/// projects `visible` (`None`: all); an epic without any is absent.
pub(crate) async fn progress_of(
    tx: &mut TenantTx,
    visible: Option<&[Uuid]>,
    epics: &[Uuid],
) -> Result<HashMap<Uuid, Progress>, Problem> {
    let found = infra::epics::descendants(tx, epics, visible).await?;
    if found.is_empty() {
        return Ok(HashMap::new());
    }
    let mut projects: Vec<Uuid> = found.iter().map(|d| d.project_id).collect();
    projects.sort_unstable();
    projects.dedup();
    let configs: HashMap<Uuid, Option<Uuid>> = infra::search::projects_of(tx, &projects)
        .await?
        .into_iter()
        .map(|p| (p.id, p.config_id))
        .collect();
    let mut contents: BTreeMap<Uuid, Content> = BTreeMap::new();
    for config in configs.values().flatten() {
        if let std::collections::btree_map::Entry::Vacant(entry) = contents.entry(*config) {
            entry.insert(Content::of_config(tx, *config).await?);
        }
    }
    let mut children: HashMap<Uuid, Vec<Child>> = HashMap::new();
    for d in found {
        let Some(content) = configs
            .get(&d.project_id)
            .copied()
            .flatten()
            .and_then(|c| contents.get(&c))
        else {
            continue;
        };
        let category = content
            .workflows
            .statuses
            .iter()
            .find(|s| s.item_id == d.status_id)
            .and_then(|s| Category::parse(&s.category))
            .unwrap_or(Category::Todo);
        let subtask = content
            .types
            .iter()
            .any(|t| t.item_id == d.type_id && t.is_subtask);
        children.entry(d.epic_id).or_default().push(Child {
            category,
            subtask,
            points: number(content, &d.fields, "story_points"),
            hours: number(content, &d.fields, "original_estimate"),
        });
    }
    Ok(children
        .into_iter()
        .map(|(epic, list)| (epic, Progress::of(&list)))
        .collect())
}
