//! Tickets (specification §5, §15, L05-US01): created in a project with the
//! creation screen of its type, read by id or key.
//!
//! A ticket follows the published version of its project's configuration:
//! its type, the initial status of the type's workflow, the custom fields
//! and their rules at creation (`domain::issues::validate_new`). It gets
//! the next key of its project (`PLAT-12`), unique in the tenant; creation
//! writes `issue.created` to the outbox in the same transaction. A ticket
//! of a project the member does not see answers 404, like one of another
//! tenant.

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::State;
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use domain::fields::{Kind, ListValue, Mode, Rules, Step, Value};
use domain::issues::{NewIssue, Parent, Priority, parse_key, validate_new};
use domain::permissions::Permission;
use domain::screens::{FieldRules, Kind as ScreenKind, pick, resolve};
use domain::validation::FieldError;
use infra::fields::Field;
use infra::issue_types::IssueType;
use infra::issues::{self as repo, Issue};
use infra::nodes::Node;
use infra::tickets::one_day;
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use utoipa::{IntoParams, ToSchema};

use crate::config_fields::{KindView, ModeView};
use crate::etag::etag;
use crate::extract::{AcceptLanguage, ApiJson, ApiPath, ApiQuery};
use crate::idempotency::{self, Start};
use crate::nodes::{Sight, ensure_changeable, is_tenant_admin, visible_node};
use crate::pagination::{PageParams, encode_cursor};
use crate::permissions;
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::roles::Language;
use crate::tenant::{AppState, TenantTx};

pub(crate) use infra::tickets::{Content, field_defs, ids_in, read_fields, type_ids_of, unknown_references};

pub const TAG: &str = "issues";

type Labels = BTreeMap<String, String>;

/// The priority of a ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = IssuePriority)]
pub enum PriorityView {
    Highest,
    High,
    Medium,
    Low,
    Lowest,
}

impl From<PriorityView> for Priority {
    fn from(view: PriorityView) -> Self {
        match view {
            PriorityView::Highest => Self::Highest,
            PriorityView::High => Self::High,
            PriorityView::Medium => Self::Medium,
            PriorityView::Low => Self::Low,
            PriorityView::Lowest => Self::Lowest,
        }
    }
}

impl From<Priority> for PriorityView {
    fn from(priority: Priority) -> Self {
        match priority {
            Priority::Highest => Self::Highest,
            Priority::High => Self::High,
            Priority::Medium => Self::Medium,
            Priority::Low => Self::Low,
            Priority::Lowest => Self::Lowest,
        }
    }
}

/// A project, by its key and name.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = IssueProject)]
pub struct ProjectView {
    id: Uuid,
    #[schema(example = "PLAT")]
    key: String,
    #[schema(example = "Identity platform")]
    name: String,
}

/// The type of a ticket.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = IssueTypeRef)]
pub struct TypeView {
    id: Uuid,
    key: String,
    #[schema(example = "Story")]
    label: Option<String>,
    label_translations: Labels,
    icon: String,
    /// One of the type color tokens: `epic`, `story`, `task`, `bug`.
    color: String,
    is_subtask: bool,
    /// Its tickets are milestones: one day, a diamond in the Gantt.
    is_milestone: bool,
    /// The types it may sit under.
    parent_ids: Vec<Uuid>,
}

/// The status of a ticket.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = IssueStatusRef)]
pub struct StatusView {
    id: Uuid,
    key: String,
    #[schema(example = "In progress")]
    label: Option<String>,
    category: crate::workflows::CategoryView,
}

/// A person of a ticket.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = IssuePerson)]
pub struct PersonView {
    id: Uuid,
    #[schema(example = "Camille Martin")]
    name: String,
}

/// Who sent a request without an account on a portal (L13-US05).
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AnonymousRequesterView {
    /// None once the requester was erased.
    #[schema(required = true, example = "m.roche@example.org")]
    pub(crate) email: Option<String>,
}

impl AnonymousRequesterView {
    pub(crate) fn of(id: Option<Uuid>, email: Option<String>) -> Option<Self> {
        id.map(|_| Self { email })
    }
}

/// The value of a custom field on a ticket.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = IssueFieldValue)]
pub struct FieldValueView {
    field_id: Uuid,
    key: String,
    #[schema(example = "Application")]
    label: Option<String>,
    kind: KindView,
    /// As sent: text, number, boolean, identifiers…
    value: serde_json::Value,
    /// What to show, in the language of the request: the labels of list
    /// values, the names of users and groups, the keys of tickets (of
    /// projects the member sees); `null` when the value shows as is.
    #[schema(required = true)]
    display: Option<String>,
    /// The members, groups or tickets the value names, each with its name
    /// (a ticket: its key), in the order of the value; empty for other
    /// kinds. Those that no longer exist, or tickets of projects the
    /// member does not see, are left out.
    references: Vec<PersonView>,
}

/// Another ticket, in a few words.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = IssueRef)]
pub struct IssueRefView {
    id: Uuid,
    #[schema(example = "PLAT-100")]
    key: String,
    summary: String,
}

/// A ticket.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = Issue)]
pub struct IssueView {
    id: Uuid,
    #[schema(example = "PLAT-142")]
    key: String,
    project: ProjectView,
    #[serde(rename = "type")]
    issue_type: TypeView,
    status: StatusView,
    #[schema(example = "Migrate the authentication to OIDC")]
    summary: String,
    /// The rich text document, as the editor reads it; `null`: none.
    #[schema(required = true)]
    description: Option<serde_json::Value>,
    /// The description as sanitized HTML, to show.
    #[schema(required = true)]
    description_html: Option<String>,
    priority: PriorityView,
    #[schema(required = true)]
    reporter: Option<PersonView>,
    /// Sent on a portal without an account: who sent it; `null` otherwise.
    #[schema(required = true)]
    anonymous_requester: Option<AnonymousRequesterView>,
    /// `true` when reported by someone outside the organization, a requester
    /// of its portals with or without an account; absent otherwise.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[schema(required = false)]
    external_reporter: bool,
    #[schema(required = true)]
    assignee: Option<PersonView>,
    #[schema(required = true)]
    start_date: Option<Date>,
    #[schema(required = true)]
    due_date: Option<Date>,
    /// The custom fields that hold a value, in the order of the
    /// configuration.
    fields: Vec<FieldValueView>,
    /// `expand=parent`: the ticket it sits under.
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<IssueRefView>,
    /// The ticket it sits under; `null`: at the top.
    #[schema(required = true)]
    parent_id: Option<Uuid>,
    /// The versions it is to be delivered in (L09-US06).
    fix_versions: Vec<crate::versions::VersionRefView>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    updated_at: OffsetDateTime,
    #[schema(example = 1)]
    version: i64,
    /// `expand=children`: its sub-tasks, oldest first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) children: Option<Vec<crate::issue_links::RelatedView>>,
    /// `expand=links`: its links to tickets the member sees, oldest first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) links: Option<Vec<crate::issue_links::LinkView>>,
    /// `expand=progress`, on an epic: its tickets the member sees by status
    /// category (L09-US07).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) progress: Option<crate::epics::ProgressView>,
    /// The recurring series it is an occurrence of (L11-US02); absent for
    /// other tickets.
    #[serde(skip_serializing_if = "Option::is_none")]
    series: Option<IssueSeriesView>,
    /// Where it was imported from (P01-US01); absent for other tickets.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[schema(required = false)]
    external_refs: Vec<ExternalRefView>,
}

/// The ticket of another tool a ticket was imported from.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = IssueExternalRef)]
pub struct ExternalRefView {
    #[schema(example = "jira")]
    system: String,
    /// Its key there.
    #[schema(example = "SUP-42")]
    key: String,
    /// Its page there.
    #[schema(required = true, example = "https://example.atlassian.net/browse/SUP-42")]
    url: Option<String>,
}

/// The recurring series a ticket is an occurrence of.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = IssueSeries)]
pub struct IssueSeriesView {
    id: Uuid,
    summary: String,
    /// The rule's date the ticket is the occurrence of.
    #[schema(value_type = String, format = Date)]
    occurrence_date: Date,
    /// Edited on its own: changes of the series no longer touch it.
    detached: bool,
    /// Still open while its day has passed (L11-US05).
    late: bool,
    /// Closed automatically as not done, missed (L11-US05).
    not_done: bool,
}

/// Whether `status` is a done one of `content`.
pub(crate) fn is_done(content: &Content, status: Uuid) -> bool {
    content
        .workflows
        .statuses
        .iter()
        .any(|s| s.item_id == status && s.category == "done")
}

/// A ticket in a list.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = IssueSummary)]
pub struct SummaryView {
    id: Uuid,
    key: String,
    summary: String,
    project: ProjectView,
    #[serde(rename = "type")]
    issue_type: TypeView,
    status: StatusView,
    priority: PriorityView,
    #[schema(required = true)]
    assignee: Option<PersonView>,
    #[serde(with = "time::serde::rfc3339")]
    updated_at: OffsetDateTime,
    /// A recurring occurrence still open while its day has passed (L11-US05).
    late: bool,
}

/// A page of tickets.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = IssuePage)]
pub struct IssuePage {
    items: Vec<SummaryView>,
    /// Cursor of the next page, `null` on the last page.
    #[schema(required = true)]
    next_cursor: Option<String>,
}

/// A new ticket.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    as = NewIssue,
    example = json!({
        "typeId": "01933b2e-7c4a-7b9e-8f3d-2a6c5e1f0b9a",
        "summary": "Migrate the authentication to OIDC",
        "description": {"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "Replace the local accounts."}]}]},
        "priority": "high",
        "fields": {}
    })
)]
pub struct NewIssueBody {
    /// A type of the project's configuration.
    type_id: Uuid,
    /// 1 to 255 characters.
    summary: String,
    /// A rich text document (Tiptap JSON): paragraphs, headings, lists,
    /// quotes, code, links (http, https, mailto) and bold, italic, strike,
    /// code marks.
    #[serde(default)]
    description: Option<serde_json::Value>,
    /// `medium` by default.
    #[serde(default)]
    priority: Option<PriorityView>,
    /// The ticket it sits under, in the same project; required for a
    /// sub-task.
    #[serde(default)]
    parent_id: Option<Uuid>,
    /// An active member of the organization.
    #[serde(default)]
    assignee_id: Option<Uuid>,
    #[serde(default)]
    start_date: Option<Date>,
    #[serde(default)]
    due_date: Option<Date>,
    /// Custom field values, by field id, as the field takes them.
    #[serde(default)]
    fields: BTreeMap<Uuid, serde_json::Value>,
}

/// `?expand=` of a ticket.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ReadParams {
    /// Comma-separated: `parent` (the ticket it sits under, in a few
    /// words), `children` (its sub-tasks), `links` (its links to tickets
    /// the member sees), `progress` (on an epic, its tickets by status
    /// category).
    pub expand: Option<String>,
}

/// `?typeId=` of the creation form.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query, rename_all = "camelCase")]
pub struct FormParams {
    /// The type chosen; by default the first that is no sub-task.
    pub type_id: Option<Uuid>,
}

/// Who `GET …/people` searches.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PeopleKind)]
pub enum PeopleKind {
    /// Active members.
    #[default]
    Member,
    /// Groups, for group fields.
    Group,
}

/// `?search=&kind=` of the people.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PeopleParams {
    /// Part of the name (or email of a member), any case.
    pub search: Option<String>,
    /// `member` (default) or `group`.
    #[serde(default)]
    #[param(inline)]
    pub kind: PeopleKind,
}

/// `?limit=&cursor=` of a list.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListParams {
    /// Page size, from 1 to 200 (default 50).
    #[param(minimum = 1, maximum = 200)]
    pub limit: Option<usize>,
    /// `nextCursor` of the previous page.
    pub cursor: Option<String>,
}

/// A list value offered by a field, active only.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = IssueFormValue)]
pub struct FormValueView {
    id: Uuid,
    label: Option<String>,
    #[schema(no_recursion)]
    children: Vec<FormValueView>,
}

/// A field of the creation screen.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = IssueFormField)]
pub struct FormFieldView {
    field_id: Uuid,
    key: String,
    label: Option<String>,
    kind: KindView,
    /// Visible or required.
    mode: ModeView,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_length: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    decimals: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<f64>,
    /// `hours`, `days` or `percent`.
    #[serde(skip_serializing_if = "Option::is_none")]
    unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    multiple: Option<bool>,
    /// The values to pick from, for a list field.
    #[serde(skip_serializing_if = "Option::is_none")]
    values: Option<Vec<FormValueView>>,
}

/// What creating a ticket in a project offers.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = IssueForm)]
pub struct FormView {
    project: ProjectView,
    /// The types of the project's configuration, in their order.
    types: Vec<TypeView>,
    /// The type the fields are for.
    type_id: Uuid,
    /// The fields of its creation screen, the rules applied.
    fields: Vec<FormFieldView>,
}

pub(crate) fn project_view(node: &Node) -> ProjectView {
    project_ref(node.id, node.key.clone(), node.name.clone())
}

pub(crate) const fn project_ref(id: Uuid, key: String, name: String) -> ProjectView {
    ProjectView { id, key, name }
}

impl Language {
    pub(crate) fn type_view(&self, t: &IssueType) -> TypeView {
        TypeView {
            id: t.item_id,
            key: t.key.clone(),
            label: self.label(&t.label_translations),
            label_translations: t.label_translations.clone(),
            icon: t.icon.clone(),
            color: t.color.clone(),
            is_subtask: t.is_subtask,
            is_milestone: t.is_milestone,
            parent_ids: t.parent_ids.clone(),
        }
    }

    pub(crate) fn status_view(&self, content: &Content, id: Uuid) -> StatusView {
        let status = content.workflows.statuses.iter().find(|s| s.item_id == id);
        StatusView {
            id,
            key: status.map(|s| s.key.clone()).unwrap_or_default(),
            label: status.and_then(|s| self.label(&s.label_translations)),
            category: crate::workflows::CategoryView::of(status.map_or("todo", |s| s.category.as_str())),
        }
    }

    pub(crate) fn type_of(&self, content: &Content, id: Uuid) -> TypeView {
        content.types.iter().find(|t| t.item_id == id).map_or_else(
            || TypeView {
                id,
                key: String::new(),
                label: None,
                label_translations: Labels::new(),
                icon: "help".to_owned(),
                color: "task".to_owned(),
                is_subtask: false,
                is_milestone: false,
                parent_ids: Vec::new(),
            },
            |t| self.type_view(t),
        )
    }

    /// The labels of the list values `ids` of `values`, joined.
    fn value_labels(&self, values: &[ListValue], ids: &[u128], separator: &str) -> Option<String> {
        let all: Vec<&ListValue> = values
            .iter()
            .flat_map(|v| std::iter::once(v).chain(&v.children))
            .collect();
        let labels: Vec<String> = ids
            .iter()
            .filter_map(|id| all.iter().find(|v| v.id == *id))
            .filter_map(|v| self.label(&v.labels))
            .collect();
        (!labels.is_empty()).then(|| labels.join(separator))
    }

    pub(crate) fn display(
        &self,
        field: &Field,
        value: &Value,
        people: &BTreeMap<Uuid, String>,
    ) -> Option<String> {
        let ids = |value: &Value| ids_in(value).iter().map(Uuid::as_u128).collect::<Vec<_>>();
        let values = field.options.values.as_deref().unwrap_or_default();
        match field.kind {
            Kind::SingleSelect | Kind::MultiSelect => self.value_labels(values, &ids(value), ", "),
            Kind::CascadingSelect => self.value_labels(values, &ids(value), " › "),
            Kind::User | Kind::Group | Kind::IssueLink => {
                let names: Vec<&str> = ids(value)
                    .into_iter()
                    .filter_map(|id| people.get(&Uuid::from_u128(id)).map(String::as_str))
                    .collect();
                (!names.is_empty()).then(|| names.join(", "))
            }
            _ => None,
        }
    }
}

/// The custom field values of `issue`, in the order of the configuration.
pub(crate) fn field_values(
    language: &Language,
    content: &Content,
    issue: &Issue,
    people: &BTreeMap<Uuid, String>,
) -> Vec<FieldValueView> {
    content
        .fields
        .iter()
        .filter_map(|field| {
            let json = issue.fields.get(field.item_id.to_string())?;
            let value = infra::fields::value_of(json)?;
            if value.is_empty() {
                return None;
            }
            let references = match field.kind {
                Kind::User | Kind::Group | Kind::IssueLink => ids_in(&value)
                    .into_iter()
                    .filter_map(|id| {
                        people.get(&id).map(|name| PersonView {
                            id,
                            name: name.clone(),
                        })
                    })
                    .collect(),
                _ => Vec::new(),
            };
            Some(FieldValueView {
                field_id: field.item_id,
                key: field.key.clone(),
                label: language.label(&field.label_translations),
                kind: field.kind.into(),
                display: language.display(field, &value, people),
                value: json.clone(),
                references,
            })
        })
        .collect()
}

/// The identifiers that fields of `kind` of `issue` hold.
pub(crate) fn ids_of_kind(content: &Content, issue: &Issue, kind: Kind) -> Vec<Uuid> {
    content
        .fields
        .iter()
        .filter(|f| f.kind == kind)
        .filter_map(|f| issue.fields.get(f.item_id.to_string()))
        .flat_map(|json| match json {
            serde_json::Value::String(s) => vec![s.clone()],
            serde_json::Value::Array(items) => items
                .iter()
                .filter_map(|i| i.as_str().map(str::to_owned))
                .collect(),
            _ => Vec::new(),
        })
        .filter_map(|s| Uuid::parse_str(&s).ok())
        .collect()
}

/// What the user, group and ticket fields of `issue` name, by id: names of
/// members and groups, keys of the tickets whose project the member sees.
pub(crate) async fn names_of(
    state: &AppState,
    tx: &mut TenantTx,
    content: &Content,
    issue: &Issue,
) -> Result<BTreeMap<Uuid, String>, Problem> {
    let mut names: BTreeMap<Uuid, String> =
        infra::rule_references::members(tx, &ids_of_kind(content, issue, Kind::User))
            .await?
            .into_iter()
            .collect();
    names.extend(infra::rule_references::groups(tx, &ids_of_kind(content, issue, Kind::Group)).await?);
    for id in ids_of_kind(content, issue, Kind::IssueLink) {
        if let Some(linked) = repo::find(tx, id).await?
            && visible_node(state, tx, linked.project_id, "").await.is_ok()
        {
            names.insert(id, linked.key);
        }
    }
    Ok(names)
}

pub(crate) fn person(id: Option<Uuid>, name: Option<&String>) -> Option<PersonView> {
    id.map(|id| PersonView {
        id,
        name: name.cloned().unwrap_or_default(),
    })
}

impl FormFieldView {
    pub(crate) const fn field_id(&self) -> Uuid {
        self.field_id
    }

    /// Marks it required (a transition's validator).
    pub(crate) fn require(&mut self) {
        self.mode = ModeView::Required;
    }
}

impl IssueView {
    pub(crate) const fn version(&self) -> i64 {
        self.version
    }
}

/// `issue` in a few words.
impl StatusView {
    /// Its stable key: empty if the configuration no longer has it.
    pub(crate) fn key(&self) -> &str {
        &self.key
    }
}

impl PersonView {
    pub(crate) const fn id(&self) -> Uuid {
        self.id
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }
}

impl IssueRefView {
    pub(crate) const fn new(id: Uuid, key: String, summary: String) -> Self {
        Self { id, key, summary }
    }

    pub(crate) const fn id(&self) -> Uuid {
        self.id
    }

    /// Its project's key and its number, to sort by.
    pub(crate) fn order(&self) -> (String, u64) {
        let (project, number) = self.key.rsplit_once('-').unwrap_or((self.key.as_str(), "0"));
        (project.to_owned(), number.parse().unwrap_or(0))
    }
}

pub(crate) fn issue_ref(issue: &Issue) -> IssueRefView {
    IssueRefView {
        id: issue.id,
        key: issue.key.clone(),
        summary: issue.summary.clone(),
    }
}

/// The view of `issue`, with its parent if `expand` asks for it.
pub(crate) async fn issue_view(
    state: &AppState,
    tx: &mut TenantTx,
    language: &Language,
    issue: Issue,
    project: &Node,
    expand_parent: bool,
) -> Result<IssueView, Problem> {
    let content = Content::of(tx, issue.project_id).await?;
    let people = names_of(state, tx, &content, &issue).await?;
    let parent = match (expand_parent, issue.parent_id) {
        (true, Some(parent)) => repo::find(tx, parent).await?.map(|p| IssueRefView {
            id: p.id,
            key: p.key,
            summary: p.summary,
        }),
        _ => None,
    };
    let description = issue
        .description
        .as_ref()
        .and_then(|json| infra::rich_text::parse(json).ok());
    let fix_versions = crate::versions::refs_of(tx, &[issue.id])
        .await?
        .remove(&issue.id)
        .unwrap_or_default();
    let open = !is_done(&content, issue.status_id);
    let series = infra::occurrences::series_of(tx, issue.id)
        .await?
        .map(|link| IssueSeriesView {
            id: link.series_id,
            summary: link.summary,
            occurrence_date: link.occurrence_date,
            detached: link.detached,
            late: open && link.late_since.is_some(),
            not_done: link.not_done,
        });
    let reporter: Vec<Uuid> = issue.reporter_id.into_iter().collect();
    let external_reporter = issue.anonymous_requester_id.is_some()
        || !infra::memberships::external_among(tx, &reporter)
            .await?
            .is_empty();
    let external_refs = infra::imports::refs_of(tx, issue.id)
        .await?
        .into_iter()
        .map(|from| {
            let key = from.external_key.unwrap_or(from.external_id);
            ExternalRefView {
                url: infra::imports::source::System::parse(&from.system)
                    .filter(|_| !from.site.is_empty())
                    .map(|system| system.ticket_url(&from.site, &key)),
                system: from.system,
                key,
            }
        })
        .collect();
    Ok(IssueView {
        external_refs,
        external_reporter,
        series,
        fix_versions,
        fields: field_values(language, &content, &issue, &people),
        issue_type: language.type_of(&content, issue.type_id),
        status: language.status_view(&content, issue.status_id),
        project: project_view(project),
        description_html: description.as_ref().map(domain::rich_text::Doc::to_html),
        description: issue.description,
        priority: Priority::parse(&issue.priority).unwrap_or_default().into(),
        reporter: person(issue.reporter_id, issue.reporter_name.as_ref()),
        anonymous_requester: AnonymousRequesterView::of(
            issue.anonymous_requester_id,
            issue.anonymous_requester_email,
        ),
        assignee: person(issue.assignee_id, issue.assignee_name.as_ref()),
        start_date: issue.start_date,
        due_date: issue.due_date,
        parent,
        parent_id: issue.parent_id,
        id: issue.id,
        key: issue.key,
        summary: issue.summary,
        created_at: issue.created_at,
        updated_at: issue.updated_at,
        version: issue.version,
        children: None,
        links: None,
        progress: None,
    })
}

/// The project `key`, if the member sees it; else 404.
pub(crate) async fn project_of_key(state: &AppState, tx: &mut TenantTx, key: &str) -> Result<Node, Problem> {
    let not_found = || Problem::new(ErrorCode::NotFound).with_detail("no such project");
    let id = infra::nodes::project_of_key(tx, key)
        .await?
        .ok_or_else(not_found)?;
    visible_node(state, tx, id, "no such project").await
}

/// 403 `permission.denied` unless the member may create tickets in `project`.
pub(crate) async fn require_create(
    state: &AppState,
    tx: &mut TenantTx,
    project: Uuid,
) -> Result<(), Problem> {
    if is_tenant_admin(tx) {
        return Ok(());
    }
    let permissions = permissions::effective(state, tx, Some(project)).await?;
    permissions::check(permissions, Permission::CreateTicket)
}

/// The ticket `id_or_key` (a key, a former key, or an id), if the member
/// sees its project; else 404.
pub(crate) async fn visible_issue(
    state: &AppState,
    tx: &mut TenantTx,
    id_or_key: &str,
) -> Result<(Issue, Node), Problem> {
    let not_found = || Problem::new(ErrorCode::NotFound).with_detail("no such ticket");
    let id = match Uuid::parse_str(id_or_key) {
        Ok(id) => Some(id),
        Err(_) if parse_key(id_or_key).is_some() => repo::id_of_key(tx, id_or_key).await?,
        Err(_) => None,
    };
    let issue = match id {
        Some(id) => repo::find(tx, id).await?,
        None => None,
    }
    .ok_or_else(not_found)?;
    let project = visible_node(state, tx, issue.project_id, "no such ticket").await?;
    Ok((issue, project))
}

/// A new ticket, as its request gives it: what [`insert`] creates.
pub(crate) struct Creation<'a> {
    pub project_id: Uuid,
    pub project_key: &'a str,
    pub type_id: Uuid,
    pub summary: &'a str,
    /// The rich text document (Tiptap JSON), already read.
    pub description: Option<&'a serde_json::Value>,
    pub priority: Priority,
    pub parent_id: Option<Uuid>,
    /// The parent found for `parent_id`; None also when there is none.
    pub parent: Option<Parent>,
    /// None: a request sent without an account on a portal (L13-US05).
    pub reporter_id: Option<Uuid>,
    pub assignee_id: Option<Uuid>,
    pub start_date: Option<Date>,
    pub due_date: Option<Date>,
    /// Custom field values, by field `item_id`, as the request gives them.
    pub fields: &'a BTreeMap<Uuid, serde_json::Value>,
}

/// Creates the ticket `new` in its project, whose published configuration
/// is `content`, on behalf of `author`, the field errors `errors` already
/// found by the caller included: checks its type, summary, parent, dates
/// and custom fields at creation, gives it the next key and the initial
/// status of its type's workflow, writes `issue.created` to the event
/// outbox, records it in its history and has its reporter and assignee
/// follow it. The caller checks who may create it.
pub(crate) async fn insert(
    conn: &mut sqlx::PgConnection,
    content: &Content,
    author: infra::audit::Author,
    new: &Creation<'_>,
    mut errors: Vec<FieldError>,
) -> Result<Issue, Problem> {
    let values = read_fields(new.fields).unwrap_or_else(|e| {
        errors.extend(e);
        BTreeMap::new()
    });
    let type_ids = type_ids_of(&content.fields);
    let defs = field_defs(&content.fields, &type_ids);
    errors.extend(infra::capacity::unplannable(new.start_date, new.due_date));
    let dates_in_order = match (new.start_date, new.due_date) {
        (Some(start), Some(due)) => start <= due,
        _ => true,
    };
    let milestone = content
        .types
        .iter()
        .any(|t| t.item_id == new.type_id && t.is_milestone);
    let checked = NewIssue {
        type_id: new.type_id.as_u128(),
        summary: new.summary,
        parent: new.parent,
        dates_in_order,
        milestone_on_one_day: !milestone || one_day(new.start_date, new.due_date),
        fields: &values,
    };
    if let Err(e) = validate_new(&checked, &content.type_nodes(), &defs) {
        // An unknown parent is already named; it is not missing too.
        let parent_named = errors.iter().any(|e| e.field == "parentId");
        errors.extend(e.into_iter().filter(|e| !(parent_named && e.field == "parentId")));
    }
    let unknown = unknown_references(conn, &content.fields, &values, &errors).await?;
    errors.extend(unknown);
    if !errors.is_empty() {
        // A field the caller found missing may be missing for the ticket too.
        let mut seen = BTreeSet::new();
        errors.retain(|e| seen.insert((e.field.clone(), e.code)));
        return Err(Problem::validation(errors));
    }
    let issue_type = content
        .types
        .iter()
        .find(|t| t.item_id == new.type_id)
        .ok_or_else(|| Problem::validation(vec![FieldError::new("typeId", "not_found")]))?;
    let status = issue_type
        .workflow_id
        .and_then(|w| content.workflows.statuses_of(w).find(|s| s.is_initial))
        .ok_or(Problem::new(ErrorCode::WorkflowInvalid))?
        .item_id;
    // Only the values given, by field id.
    let stored: serde_json::Map<String, serde_json::Value> = new
        .fields
        .iter()
        .filter(|(id, _)| values.get(&id.as_u128()).is_some_and(|v| !v.is_empty()))
        .map(|(id, json)| (id.to_string(), json.clone()))
        .collect();
    let stored = serde_json::Value::Object(stored);
    let issue = repo::create(
        conn,
        &repo::NewIssue {
            id: infra::id::new_id(),
            project_id: new.project_id,
            project_key: new.project_key,
            type_id: new.type_id,
            status_id: status,
            parent_id: new.parent_id,
            summary: new.summary,
            description: new.description,
            priority: new.priority.as_str(),
            reporter_id: new.reporter_id,
            assignee_id: new.assignee_id,
            start_date: new.start_date,
            due_date: new.due_date,
            fields: &stored,
        },
    )
    .await?;
    infra::outbox::record(
        conn,
        &infra::outbox::Event {
            kind: "issue.created",
            aggregate_type: "issue",
            aggregate_id: issue.id,
            payload: serde_json::json!({
                "key": issue.key,
                "projectId": new.project_id,
                "typeId": issue.type_id,
                "assigneeId": issue.assignee_id,
            }),
            actor_id: author.actor_id,
        },
    )
    .await?;
    infra::audit::record(
        conn,
        issue.id,
        author,
        &[infra::audit::Entry::action(domain::audit::Action::Created)],
    )
    .await?;
    // Its reporter and its assignee follow it.
    if let Some(reporter) = new.reporter_id {
        infra::watchers::watch(conn, issue.id, reporter).await?;
    }
    if let Some(assignee) = issue.assignee_id {
        infra::watchers::watch(conn, issue.id, assignee).await?;
    }
    Ok(issue)
}

/// `POST /api/v1/projects/{key}/issues`: idempotent with `Idempotency-Key`.
#[utoipa::path(
    post,
    path = "/projects/{key}/issues",
    tag = TAG,
    security(("session" = []), ("bearer" = ["tickets:write"])),
    operation_id = "createIssue",
    summary = "Create a ticket in a project",
    description = "Members with `create_ticket` on the project (tenant admins always). The ticket \
                   gets the next key of its project and the initial status of its type's workflow; \
                   its custom fields follow the rules of its type at creation. Writes \
                   `issue.created` to the event outbox.",
    params(
        ("key" = String, Path, description = "Key of the project (`PLAT`)"),
        ("Idempotency-Key" = Option<String>, Header, description = "Unique key of this creation, 1 to 255 visible ASCII characters"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    request_body = NewIssueBody,
    responses(
        (status = 201, description = "Created", body = IssueView, headers(
            ("ETag" = String, description = "Version of the ticket"),
            ("Location" = String, description = "URL of the ticket, by its key"),
        )),
        (status = 400, description = "`validation_failed`: `summary`, `typeId`, `parentId` (`required`, `not_found`, `not_allowed`, `other_project`), `assigneeId` `unknown_member`, `dueDate` (`before_start`, `milestone_one_day`), `description` `invalid`, `fields.{id}` (`required`, `not_applicable`, `not_found`, a value code, or `unknown_member`, `unknown_group`, `unknown_issue`)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`permission.denied`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such project visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`node.archived`, or `idempotency_key.in_flight`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 422, description = "`Idempotency-Key` already used for another request", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    mut tx: TenantTx,
    accept: AcceptLanguage,
    headers: HeaderMap,
    ApiPath(key): ApiPath<String>,
    ApiJson(body): ApiJson<NewIssueBody>,
) -> Result<Response, Problem> {
    let request = format!("POST /api/v1/projects/{key}/issues");
    let project = project_of_key(&state, &mut tx, &key).await?;
    require_create(&state, &mut tx, project.id).await?;
    let idempotency_key = match idempotency::start(&mut tx, &headers, &request, &body).await? {
        Start::Proceed(key) => key,
        Start::Replay(response) => return Ok(response),
    };
    ensure_changeable(&project)?;
    let content = Content::of(&mut tx, project.id).await?;

    let mut errors = Vec::new();
    let parent = match body.parent_id {
        None => None,
        Some(id) => match repo::find(&mut tx, id).await? {
            Some(p) => Some(Parent {
                type_id: p.type_id.as_u128(),
                same_project: p.project_id == project.id,
            }),
            None => {
                errors.push(FieldError::new("parentId", "not_found"));
                None
            }
        },
    };
    let description = match &body.description {
        None => None,
        Some(json) => infra::tickets::read_description(json).unwrap_or_else(|e| {
            errors.push(e);
            None
        }),
    };
    if let Some(assignee) = body.assignee_id
        && infra::rule_references::members(&mut tx, &[assignee])
            .await?
            .is_empty()
    {
        errors.push(FieldError::new("assigneeId", "unknown_member"));
    }
    let actor = tx.account_id();
    let author = tx.author();
    let issue = insert(
        &mut tx,
        &content,
        author,
        &Creation {
            project_id: project.id,
            project_key: &project.key,
            type_id: body.type_id,
            summary: &body.summary,
            description: description.as_ref(),
            priority: body.priority.map_or(Priority::default(), Priority::from),
            parent_id: body.parent_id,
            parent,
            reporter_id: Some(actor),
            assignee_id: body.assignee_id,
            start_date: body.start_date,
            due_date: body.due_date,
            fields: &body.fields,
        },
        errors,
    )
    .await?;
    tracing::info!(target: "audit", actor = %actor, issue = %issue.id, key = %issue.key, "ticket created");
    let language = Language::of(&tx, &accept);
    let location = format!("/api/v1/issues/{}", issue.key);
    let view = issue_view(&state, &mut tx, &language, issue, &project, false).await?;
    let version = view.version;
    let mut response =
        idempotency::created(&mut tx, idempotency_key.as_deref(), &view, location, version).await?;
    tx.commit().await?;
    language.headers(&mut response);
    Ok(response)
}

/// `GET /api/v1/issues/{idOrKey}`.
#[utoipa::path(
    get,
    path = "/issues/{idOrKey}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["tickets:read"])),
    operation_id = "getIssue",
    summary = "Read a ticket",
    description = "Whoever sees its project. By id, key (`PLAT-142`) or former key.",
    params(
        ("idOrKey" = String, Path, description = "Id or key of the ticket"),
        ReadParams,
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    responses(
        (status = 200, description = "The ticket", body = IssueView, headers(
            ("ETag" = String, description = "Version of the ticket"),
        )),
        (status = 400, description = "`invalid_query`: an unknown `expand`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such ticket visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn read(
    State(state): State<AppState>,
    mut tx: TenantTx,
    accept: AcceptLanguage,
    ApiPath(id_or_key): ApiPath<String>,
    ApiQuery(params): ApiQuery<ReadParams>,
) -> Result<Response, Problem> {
    let expand: BTreeSet<&str> = params
        .expand
        .as_deref()
        .map(|e| e.split(',').map(str::trim).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    if let Some(unknown) = expand
        .iter()
        .find(|e| !["parent", "children", "links", "progress"].contains(e))
    {
        return Err(Problem::new(ErrorCode::InvalidQuery).with_detail(format!("unknown expand: {unknown}")));
    }
    let (issue, project) = visible_issue(&state, &mut tx, &id_or_key).await?;
    let language = Language::of(&tx, &accept);
    let epic = expand.contains("progress")
        && crate::epics::is_epic(&Content::of(&mut tx, issue.project_id).await?, issue.type_id);
    let mut view = issue_view(
        &state,
        &mut tx,
        &language,
        issue,
        &project,
        expand.contains("parent"),
    )
    .await?;
    let id = view.id;
    if expand.contains("children") {
        let children = repo::children(&mut tx, id).await?;
        view.children = Some(crate::issue_links::related_views(&state, &mut tx, &language, children).await?);
    }
    if expand.contains("links") {
        view.links = Some(crate::issue_links::link_views(&state, &mut tx, &language, id).await?);
    }
    if epic {
        let sight = Sight::of(&mut tx).await?;
        let progress = crate::epics::progress_of(&mut tx, sight.visible().as_deref(), &[id]).await?;
        view.progress = Some(progress.get(&id).copied().unwrap_or_default().into());
    }
    tx.commit().await?;
    let version = view.version;
    let mut response = ApiJson(view).into_response();
    response.headers_mut().insert(header::ETAG, etag(version));
    language.headers(&mut response);
    Ok(response)
}

/// `GET /api/v1/projects/{key}/issue-form`.
#[utoipa::path(
    get,
    path = "/projects/{key}/issue-form",
    tag = TAG,
    security(("session" = []), ("bearer" = ["tickets:read"])),
    operation_id = "getIssueForm",
    summary = "What creating a ticket in a project offers",
    description = "Members with `create_ticket` on the project. The types of its configuration, \
                   and for the type chosen the fields of its creation screen, the rules applied: \
                   hidden ones left out, required ones marked (added if the screen lacks them).",
    params(
        ("key" = String, Path, description = "Key of the project"),
        FormParams,
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    responses(
        (status = 200, description = "The form", body = FormView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`permission.denied`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such project visible to the member, or type", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn form(
    State(state): State<AppState>,
    mut tx: TenantTx,
    accept: AcceptLanguage,
    ApiPath(key): ApiPath<String>,
    ApiQuery(params): ApiQuery<FormParams>,
) -> Result<Response, Problem> {
    let project = project_of_key(&state, &mut tx, &key).await?;
    require_create(&state, &mut tx, project.id).await?;
    let content = Content::of(&mut tx, project.id).await?;
    let language = Language::of(&tx, &accept);
    tx.commit().await?;
    let chosen = match params.type_id {
        Some(id) => content.types.iter().find(|t| t.item_id == id),
        None => content
            .types
            .iter()
            .find(|t| !t.is_subtask)
            .or(content.types.first()),
    }
    .ok_or_else(|| Problem::new(ErrorCode::NotFound).with_detail("no such type"))?;
    let fields = screen_fields(
        &language,
        &content,
        ScreenKind::Creation,
        chosen.item_id.as_u128(),
        Step::Creation,
        &BTreeSet::new(),
    );
    let view = FormView {
        project: project_view(&project),
        types: content.types.iter().map(|t| language.type_view(t)).collect(),
        type_id: chosen.item_id,
        fields,
    };
    let mut response = ApiJson(view).into_response();
    language.headers(&mut response);
    Ok(response)
}

/// The fields of the screen of `kind` for a ticket of `type_id` at `step`,
/// the rules applied: hidden ones left out, required ones marked (added if
/// the screen lacks them). List fields offer their active values, and
/// those of `held` (the ticket's own) even if deactivated.
pub(crate) fn screen_fields(
    language: &Language,
    content: &Content,
    kind: ScreenKind,
    type_id: u128,
    step: Step,
    held: &BTreeSet<u128>,
) -> Vec<FormFieldView> {
    let screens: Vec<domain::screens::Screen> = content
        .screens
        .iter()
        .map(infra::screens::Screen::domain)
        .collect();
    let on_screen = pick(&screens, kind, type_id)
        .map(|s| s.fields.clone())
        .unwrap_or_default();
    fields_shown(language, content, &on_screen, type_id, step, held)
}

/// The fields `on_screen` for a ticket of `type_id` at `step`, the rules
/// applied (see [`screen_fields`]).
pub(crate) fn fields_shown(
    language: &Language,
    content: &Content,
    on_screen: &[u128],
    type_id: u128,
    step: Step,
    held: &BTreeSet<u128>,
) -> Vec<FormFieldView> {
    let type_ids = type_ids_of(&content.fields);
    let rules: Vec<FieldRules<'_>> = content
        .fields
        .iter()
        .zip(&type_ids)
        .map(|(f, types)| FieldRules {
            id: f.item_id.as_u128(),
            rules: Rules {
                all_types: f.all_types,
                issue_types: types,
                rules: &f.rules,
            },
        })
        .collect();
    let offered = |v: &ListValue| v.active || held.contains(&v.id);
    resolve(on_screen, &rules, type_id, step)
        .into_iter()
        .filter_map(|shown| {
            let field = content
                .fields
                .iter()
                .find(|f| f.item_id.as_u128() == shown.field)?;
            let o = &field.options;
            Some(FormFieldView {
                field_id: field.item_id,
                key: field.key.clone(),
                label: language.label(&field.label_translations),
                kind: field.kind.into(),
                mode: if shown.mode == Mode::Required {
                    ModeView::Required
                } else {
                    ModeView::Visible
                },
                max_length: o.max_length,
                decimals: o.decimals,
                min: o.min,
                max: o.max,
                unit: o.unit.map(|u| u.as_str().to_owned()),
                multiple: o.multiple,
                values: o
                    .values
                    .as_deref()
                    .map(|values| offered_values(language, values, offered)),
            })
        })
        .collect()
}

/// The values of a list field that are `offered`, with their labels.
pub(crate) fn offered_values(
    language: &Language,
    values: &[ListValue],
    offered: impl Fn(&ListValue) -> bool + Copy,
) -> Vec<FormValueView> {
    values
        .iter()
        .filter(|v| offered(v))
        .map(|v| FormValueView {
            id: Uuid::from_u128(v.id),
            label: language.label(&v.labels),
            children: offered_values(language, &v.children, offered),
        })
        .collect()
}

/// `GET /api/v1/me/issues`.
#[utoipa::path(
    get,
    path = "/me/issues",
    tag = TAG,
    security(("session" = []), ("bearer" = ["tickets:read"])),
    operation_id = "listMyIssues",
    summary = "List the tickets assigned to the signed-in member or reported by them",
    description = "Newest first; only those of projects they see.",
    params(ListParams, ("Accept-Language" = Option<String>, Header, description = "Language of the labels")),
    responses(
        (status = 200, description = "A page of tickets", body = IssuePage),
        (status = 400, description = "Invalid `limit` or `cursor`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn mine(
    State(state): State<AppState>,
    mut tx: TenantTx,
    accept: AcceptLanguage,
    ApiQuery(params): ApiQuery<ListParams>,
) -> Result<Response, Problem> {
    let (limit, after) = PageParams {
        limit: params.limit,
        cursor: params.cursor,
    }
    .resolve()?;
    let account = tx.account_id();
    let page = repo::of_account(&mut tx, account, after, limit).await?;
    let language = Language::of(&tx, &accept);
    let mut projects: BTreeMap<Uuid, Option<(Node, Content)>> = BTreeMap::new();
    let ids: Vec<Uuid> = page.items.iter().map(|i| i.id).collect();
    let marked = infra::missed::marked_late(&mut tx, &ids).await?;
    let mut items = Vec::new();
    for issue in page.items {
        if let std::collections::btree_map::Entry::Vacant(entry) = projects.entry(issue.project_id) {
            let seen = match visible_node(&state, &mut tx, issue.project_id, "").await {
                Ok(node) => Some((node, Content::of(&mut tx, issue.project_id).await?)),
                Err(_) => None,
            };
            entry.insert(seen);
        }
        let Some(Some((node, content))) = projects.get(&issue.project_id) else {
            continue;
        };
        items.push(SummaryView {
            issue_type: language.type_of(content, issue.type_id),
            status: language.status_view(content, issue.status_id),
            project: project_view(node),
            priority: Priority::parse(&issue.priority).unwrap_or_default().into(),
            assignee: person(issue.assignee_id, issue.assignee_name.as_ref()),
            id: issue.id,
            late: marked.contains(&issue.id) && !is_done(content, issue.status_id),
            key: issue.key,
            summary: issue.summary,
            updated_at: issue.updated_at,
        });
    }
    tx.commit().await?;
    let mut response = ApiJson(IssuePage {
        items,
        next_cursor: page.next.map(encode_cursor),
    })
    .into_response();
    language.headers(&mut response);
    Ok(response)
}

/// `GET /api/v1/projects/{key}/people`.
#[utoipa::path(
    get,
    path = "/projects/{key}/people",
    tag = TAG,
    security(("session" = []), ("bearer" = ["tickets:read"])),
    operation_id = "listProjectPeople",
    summary = "Search the members or groups a ticket of a project can name",
    description = "Whoever sees the project. The active members of the organization whose name \
                   or email holds `search` (the assignee, user fields), or with `kind=group` its \
                   groups (group fields); by name, ten at most.",
    params(("key" = String, Path, description = "Key of the project"), PeopleParams),
    responses(
        (status = 200, description = "The members or groups", body = Vec<PersonView>),
        (status = 400, description = "`invalid_query`: an unknown `kind`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such project visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn people(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiPath(key): ApiPath<String>,
    ApiQuery(params): ApiQuery<PeopleParams>,
) -> Result<ApiJson<Vec<PersonView>>, Problem> {
    project_of_key(&state, &mut tx, &key).await?;
    let search = params.search.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let found = infra::grants::candidates(&mut tx, search, 10).await?;
    tx.commit().await?;
    Ok(ApiJson(
        found
            .into_iter()
            .filter_map(|c| match c {
                infra::grants::Candidate::Member {
                    account_id,
                    display_name,
                    ..
                } if params.kind == PeopleKind::Member => Some(PersonView {
                    id: account_id,
                    name: display_name,
                }),
                infra::grants::Candidate::Group { id, name } if params.kind == PeopleKind::Group => {
                    Some(PersonView { id, name })
                }
                _ => None,
            })
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priorities_map_both_ways() {
        for priority in Priority::ALL {
            assert_eq!(Priority::from(PriorityView::from(priority)), priority);
        }
        assert_eq!(serde_json::to_value(PriorityView::Highest).unwrap(), "highest");
    }

    #[test]
    fn field_values_are_read_as_their_fields_take_them() {
        let id = Uuid::from_u128(7);
        let fine: BTreeMap<Uuid, serde_json::Value> = [(id, serde_json::json!(["a", 1.5]))].into();
        assert_eq!(
            read_fields(&fine).unwrap()[&7],
            Value::List(vec![Value::Text("a".into()), Value::Number(1.5)])
        );
        let object: BTreeMap<Uuid, serde_json::Value> = [(id, serde_json::json!({"a": 1}))].into();
        assert_eq!(
            read_fields(&object).unwrap_err(),
            [FieldError::new(format!("fields.{id}"), "wrong_type")]
        );
    }
}
