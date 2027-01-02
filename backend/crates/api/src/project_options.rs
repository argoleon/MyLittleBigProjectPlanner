//! What the tickets of a project can be (L16-US02): the types, statuses,
//! transitions and fields of its published configuration, with their stable
//! keys.
//!
//! The settings screens read the configurations themselves
//! (`/project-configs/…`), for administrators only; the creation form
//! (`/projects/{key}/issue-form`) tells one type, to those who may create.
//! This is for whoever sees the project: an integration or an AI assistant
//! that writes queries and reads tickets needs the names the language and
//! the tickets use.

use std::collections::BTreeSet;

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use domain::permissions::Permission;
use infra::fields::Field;
use infra::uuid::Uuid;
use infra::workflows::Workflow;
use serde::Serialize;
use utoipa::ToSchema;

use crate::config_fields::{KindView, RuleView};
use crate::extract::{AcceptLanguage, ApiJson, ApiPath};
use crate::issue_transitions::actor;
use crate::issues::{
    Content, FormValueView, ProjectView, StatusView, TAG, TypeView, form_values, project_of_key, project_view,
};
use crate::nodes::ensure_changeable;
use crate::permissions;
use crate::problem::{PROBLEM_JSON, Problem, ProblemBody};
use crate::roles::Language;
use crate::tenant::{AppState, TenantTx};

/// A status of a workflow.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ProjectOptionsStatus)]
pub struct OptionStatusView {
    status: StatusView,
    /// New tickets start there.
    is_initial: bool,
}

/// A transition of a workflow.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ProjectOptionsTransition)]
pub struct OptionTransitionView {
    id: Uuid,
    #[schema(example = "Send to review")]
    name: Option<String>,
    /// The status it leaves; `null`: any.
    #[schema(required = true)]
    from_status_id: Option<Uuid>,
    to_status_id: Uuid,
    /// The member may run it: they have `edit` on the project, which is not
    /// archived, and their roles and groups meet its condition; what it asks
    /// of the ticket may still refuse it.
    allowed: bool,
}

/// A workflow, and the types that follow it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ProjectOptionsWorkflow)]
pub struct OptionWorkflowView {
    id: Uuid,
    key: String,
    type_ids: Vec<Uuid>,
    statuses: Vec<OptionStatusView>,
    transitions: Vec<OptionTransitionView>,
}

/// A field of the tickets of a project.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ProjectOptionsField)]
pub struct OptionFieldView {
    field_id: Uuid,
    /// Its name in the query language.
    #[schema(example = "story_points")]
    key: String,
    label: Option<String>,
    kind: KindView,
    /// Applies to every type.
    all_types: bool,
    /// The types it applies to, when not all.
    type_ids: Vec<Uuid>,
    /// Where it is hidden or required: by type, at creation or at a status;
    /// visible and optional elsewhere.
    rules: Vec<RuleView>,
    /// `hours`, `days` or `percent`.
    #[serde(skip_serializing_if = "Option::is_none")]
    unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    multiple: Option<bool>,
    /// Calculated from the other values of the ticket: read, never entered.
    calculated: bool,
    /// The active values to pick from, for a list field.
    #[serde(skip_serializing_if = "Option::is_none")]
    values: Option<Vec<FormValueView>>,
    /// `values` only holds the first ones: the others are found by searching
    /// (`searchFieldValues`).
    #[serde(skip_serializing_if = "Option::is_none")]
    searchable: Option<bool>,
}

/// What the tickets of a project can be.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ProjectOptions)]
pub struct OptionsView {
    project: ProjectView,
    /// In the order of the configuration, like the rest.
    types: Vec<TypeView>,
    workflows: Vec<OptionWorkflowView>,
    fields: Vec<OptionFieldView>,
}

fn field_view(language: &Language, field: &Field) -> OptionFieldView {
    let (values, searchable) = form_values(language, &field.options, &BTreeSet::new());
    OptionFieldView {
        field_id: field.item_id,
        key: field.key.clone(),
        label: language.label(&field.label_translations),
        kind: field.kind.into(),
        all_types: field.all_types,
        type_ids: field.issue_type_ids.clone(),
        rules: field.rules.iter().map(RuleView::of).collect(),
        unit: field.options.unit.map(|u| u.as_str().to_owned()),
        multiple: field.options.multiple,
        calculated: field.options.is_calculated(),
        values,
        searchable,
    }
}

/// `GET /api/v1/projects/{key}/options`.
#[utoipa::path(
    get,
    path = "/projects/{key}/options",
    tag = TAG,
    security(("session" = []), ("bearer" = ["tickets:read"])),
    operation_id = "getProjectOptions",
    summary = "The types, statuses, transitions and fields of a project's tickets",
    description = "Whoever sees the project. The published configuration it follows: its types, \
                   its workflows with their statuses and transitions (`allowed`: those the member \
                   may run, from a ticket in the status they leave), and its fields with their \
                   active values. The keys are those of the query language; the labels are in the \
                   language of the request.",
    params(
        ("key" = String, Path, description = "Key of the project"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    responses(
        (status = 200, description = "The options", body = OptionsView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such project visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn read(
    State(state): State<AppState>,
    mut tx: TenantTx,
    accept: AcceptLanguage,
    ApiPath(key): ApiPath<String>,
) -> Result<Response, Problem> {
    let project = project_of_key(&state, &mut tx, &key).await?;
    let content = Content::of(&mut tx, project.id).await?;
    let actor = actor(&state, &mut tx, project.id).await?;
    let may_edit = ensure_changeable(&project).is_ok()
        && (actor.admin
            || permissions::effective(&state, &mut tx, Some(project.id))
                .await?
                .contains(Permission::Edit));
    let language = Language::of(&tx, &accept);
    tx.commit().await?;

    let workflow_view = |workflow: &Workflow| OptionWorkflowView {
        id: workflow.item_id,
        key: workflow.key.clone(),
        type_ids: content
            .types
            .iter()
            .filter(|t| t.workflow_id == Some(workflow.item_id))
            .map(|t| t.item_id)
            .collect(),
        statuses: content
            .workflows
            .statuses_of(workflow.item_id)
            .map(|s| OptionStatusView {
                status: language.status_view(&content, s.item_id),
                is_initial: s.is_initial,
            })
            .collect(),
        transitions: content
            .workflows
            .transitions_of(workflow.item_id)
            .map(|t| OptionTransitionView {
                id: t.item_id,
                name: language.label(&t.name_translations),
                from_status_id: t.from_status_id,
                to_status_id: t.to_status_id,
                allowed: may_edit && t.rules.condition.possible(&actor),
            })
            .collect(),
    };
    let view = OptionsView {
        project: project_view(&project),
        types: content.types.iter().map(|t| language.type_view(t)).collect(),
        workflows: content.workflows.workflows.iter().map(workflow_view).collect(),
        fields: content.fields.iter().map(|f| field_view(&language, f)).collect(),
    };
    let mut response = ApiJson(view).into_response();
    language.headers(&mut response);
    Ok(response)
}
