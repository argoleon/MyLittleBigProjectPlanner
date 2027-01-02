//! Formulas of the calculated fields of a configuration (specification §5,
//! P02-US04): what is wrong with one, which fields read another, and its
//! value on a ticket before it is saved.
//!
//! A formula is saved with its field (`config_fields`), in its options. It
//! is checked against the fields of the draft then; a field that a formula
//! reads cannot be removed, so that what is saved stays right.

use axum::extract::State;
use domain::fields::{Kind, Options};
use domain::formula::{FieldRef, FormulaError, Plan, Source, Ticket};
use domain::validation::FieldError;
use infra::calculated::{formula_date, formula_refs, json_of};
use infra::configs as configs_repo;
use infra::fields::Field;
use infra::tickets::stored_values;
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::AppState;
use crate::config_fields::{KindView, OptionsBody};
use crate::configs::{TAG, require_config_admin};
use crate::extract::{ApiJson, ApiPath};
use crate::issues::visible_issue;
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::tenant::TenantTx;

/// The field whose formula is checked, as it would be saved.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Edited<'a> {
    pub item: Uuid,
    pub key: &'a str,
    pub kind: Kind,
    pub options: &'a Options,
}

/// The formulas of `fields` once `edited` is saved, and what is wrong with
/// its own.
fn plan_with(fields: &[Field], edited: Edited<'_>) -> (Plan, Option<FormulaError>) {
    let id = edited.item.as_u128();
    let mut refs = formula_refs(fields);
    refs.retain(|f| f.id != id);
    refs.push(FieldRef {
        id,
        key: edited.key,
        kind: edited.kind,
        options: edited.options,
        formula: edited.options.formula.as_deref(),
    });
    let (plan, mut errors) = Plan::of(&refs);
    (plan, errors.remove(&id))
}

/// Why the formula of `edited` cannot be saved among `fields`, if so.
pub(crate) fn formula_error(fields: &[Field], edited: Edited<'_>) -> Option<FieldError> {
    let (_, error) = plan_with(fields, edited);
    error.map(|e| FieldError::new("options.formula", e.reason.code()))
}

/// The keys of the other fields whose formula reads the field `item`.
pub(crate) fn readers(fields: &[Field], item: Uuid) -> Vec<String> {
    let refs = formula_refs(fields);
    let names = domain::formula::names(&refs);
    refs.iter()
        .filter(|f| f.id != item.as_u128())
        .filter(|f| {
            f.formula
                .and_then(|text| domain::formula::Formula::read(text, f.kind, &names).ok())
                .is_some_and(|formula| formula.sources.contains(&Source::Field(item.as_u128())))
        })
        .map(|f| f.key.to_owned())
        .collect()
}

/// A formula to try.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    as = FormulaPreviewRequest,
    example = json!({"kind": "number", "options": {"formula": "due - start"}, "issue": "PLAT-12"})
)]
pub struct PreviewBody {
    /// The field it is for, if it exists already.
    #[serde(default)]
    field_id: Option<Uuid>,
    /// The identifier of the field, if it is a new one.
    #[serde(default)]
    #[schema(example = "duration")]
    key: Option<String>,
    /// The type of the field: number, short text, date or checkbox.
    kind: KindView,
    /// The options of the field, its `formula` among them.
    options: OptionsBody,
    /// Id or key of a ticket the member sees, in a project of the
    /// configuration; none: the formula is only checked.
    #[serde(default)]
    #[schema(example = "PLAT-12")]
    issue: Option<String>,
}

/// What is wrong in a formula, and where.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = FormulaProblem)]
pub struct FormulaProblemView {
    /// `required`, `too_long`, `too_deep`, `formula_syntax`,
    /// `unknown_field`, `unknown_function`, `formula_arguments`,
    /// `formula_type`, `formula_unsupported_field`, `formula_result` or
    /// `formula_cycle`.
    #[schema(example = "unknown_field")]
    code: &'static str,
    /// Where it starts, in characters.
    #[schema(example = 6)]
    position: usize,
    #[schema(example = 5)]
    length: usize,
}

/// What a formula gives.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = FormulaPreview)]
pub struct PreviewView {
    /// None: the formula can be saved.
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<FormulaProblemView>,
    /// The ticket it was tried on.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(example = "PLAT-12")]
    issue_key: Option<String>,
    /// Its value on that ticket, as the field would hold it: a number, a
    /// text, a date (`YYYY-MM-DD`) or a boolean; `null` when empty.
    #[schema(required = true)]
    value: serde_json::Value,
}

/// `POST /api/v1/project-configs/{id}/formula-preview`.
#[utoipa::path(
    post,
    path = "/project-configs/{id}/formula-preview",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "previewFormula",
    summary = "Check a formula and try it on a ticket, without effect",
    description = "Tenant admins and configuration admins. Checks the formula against the fields of \
                   the draft, else of the published version, and calculates it on a ticket, the \
                   other calculated fields included. Nothing is saved. A formula that cannot be \
                   saved is no error here: `problem` tells what and where.",
    params(("id" = Uuid, Path, description = "Id of the configuration")),
    request_body = PreviewBody,
    responses(
        (status = 200, description = "What it gives", body = PreviewView),
        (status = 400, description = "`validation_failed`: `kind` `not_applicable` (never calculated), `fieldId` `not_found`, `issue` `not_found` (no such ticket the member sees) or `other_configuration`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such configuration in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn preview(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<PreviewBody>,
) -> Result<ApiJson<PreviewView>, Problem> {
    require_config_admin(&tx)?;
    let refused = |field: &str, code| Problem::validation(vec![FieldError::new(field, code)]);
    let config = configs_repo::find(&mut tx, id)
        .await?
        .ok_or_else(|| Problem::new(ErrorCode::NotFound).with_detail("no such configuration"))?;
    let version = config.draft.map_or(config.published.id, |draft| draft.id);
    let fields = infra::fields::list(&mut tx, version).await?;
    let kind = Kind::from(body.kind);
    if !domain::formula::can_calculate(kind) {
        return Err(refused("kind", "not_applicable"));
    }
    let existing = match body.field_id {
        None => None,
        Some(item) => Some(
            fields
                .iter()
                .find(|f| f.item_id == item)
                .ok_or_else(|| refused("fieldId", "not_found"))?,
        ),
    };
    let mut options = body.options.options();
    options.formula.get_or_insert_default();
    // A new field has no id yet; no other has the nil one.
    let edited = Edited {
        item: existing.map_or(Uuid::nil(), |f| f.item_id),
        key: existing.map_or(body.key.as_deref().unwrap_or_default(), |f| f.key.as_str()),
        kind,
        options: &options,
    };
    let (plan, error) = plan_with(&fields, edited);
    let issue = match &body.issue {
        None => None,
        Some(wanted) => match visible_issue(&state, &mut tx, wanted).await {
            Ok((issue, _)) => Some(issue),
            Err(problem) if problem.code == ErrorCode::NotFound => {
                return Err(refused("issue", "not_found"));
            }
            Err(problem) => return Err(problem),
        },
    };
    if let Some(issue) = &issue
        && configs_repo::of_project(&mut tx, issue.project_id).await? != Some(id)
    {
        return Err(refused("issue", "other_configuration"));
    }
    tx.commit().await?;
    let value = match (&issue, &error) {
        (Some(issue), None) => {
            let held = stored_values(&issue.fields);
            let ticket = Ticket {
                summary: &issue.summary,
                priority: &issue.priority,
                start: formula_date(issue.start_date),
                due: formula_date(issue.due_date),
                fields: &held,
            };
            // The edited field, whatever the types it applies to for now.
            let applies = |field: u128| {
                field == edited.item.as_u128()
                    || fields
                        .iter()
                        .find(|f| f.item_id.as_u128() == field)
                        .is_some_and(|f| f.all_types || f.issue_type_ids.contains(&issue.type_id))
            };
            plan.compute(&ticket, applies)
                .get(&edited.item.as_u128())
                .map(json_of)
                .unwrap_or_default()
        }
        _ => serde_json::Value::Null,
    };
    Ok(ApiJson(PreviewView {
        problem: error.map(|e| FormulaProblemView {
            code: e.reason.code(),
            position: e.position,
            length: e.length,
        }),
        issue_key: issue.map(|i| i.key),
        value,
    }))
}
