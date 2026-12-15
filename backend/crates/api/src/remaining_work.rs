//! Remaining work of a ticket (specification §10, L10-US02).
//!
//! Remaining work is the system field `remaining`, in hours with two
//! decimals: setting it goes through the ticket edit core
//! (`infra::tickets::edit`), so its history (which the hours burndown
//! replays day by day), its rules and the `issue.updated` event follow.
//! Those who log time on the project or edit its tickets re-estimate it,
//! here or while logging time (`api::time_entries`); it is given as typed
//! (`remaining`: `7h`, `1.5`…) or in minutes (`remainingMinutes`).

use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use domain::time_tracking as rules;
use domain::validation::{FieldError, Violations};
use infra::issues::Issue;
use infra::tickets::content::Content;
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::etag::etag;
use crate::extract::{ApiJson, ApiPath};
use crate::issue_changes::locked;
use crate::issues::{TAG, visible_issue};
use crate::nodes::ensure_changeable;
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::tenant::{AppState, TenantTx};

/// The key of the system field holding remaining work.
pub(crate) const FIELD_KEY: &str = "remaining";

/// Remaining work to set.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = RemainingWorkBody, example = json!({"remaining": "7h"}))]
pub struct RemainingBody {
    /// As typed: `7h`, `1h30`, `1.5` or `1,5` (hours), `90m`; `""` clears
    /// it. Give it or `remainingMinutes`, not both.
    #[serde(default)]
    remaining: Option<String>,
    /// In minutes, instead of `remaining`: 0 or more.
    #[serde(default)]
    remaining_minutes: Option<i64>,
}

/// The remaining work of a ticket.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = RemainingWork)]
pub struct RemainingView {
    /// In minutes; `null`: not estimated.
    #[schema(required = true, example = 420)]
    remaining_minutes: Option<i64>,
    /// The ticket's version once set.
    version: i64,
}

/// What a request asks of remaining work: `None` nothing, `Some(None)` to
/// clear it, `Some(Some(minutes))` to set it; the field errors otherwise.
/// `remaining` and `remainingMinutes` are its fields.
pub(crate) fn asked(typed: Option<&str>, minutes: Option<i64>) -> Result<Option<Option<i64>>, Problem> {
    let refused = |field: &str, code| Problem::validation(vec![FieldError::new(field, code)]);
    let (value, field) = match (typed, minutes) {
        (Some(_), Some(_)) => return Err(refused("remainingMinutes", "not_allowed")),
        (None, None) => return Ok(None),
        (Some(raw), None) if raw.trim().is_empty() => return Ok(Some(None)),
        (Some(raw), None) => (
            rules::parse_duration(raw).map_err(|e| refused("remaining", e.code()))?,
            "remaining",
        ),
        (None, Some(minutes)) => (minutes, "remainingMinutes"),
    };
    let mut violations = Violations::new();
    rules::check_remaining(value, field, &mut violations);
    violations.into_result().map_err(Problem::validation)?;
    Ok(Some(Some(value)))
}

/// The field holding remaining work in `content`, if the configuration has it.
fn field_of(content: &Content) -> Option<&infra::fields::Field> {
    content.fields.iter().find(|f| f.key == FIELD_KEY)
}

/// The remaining work `issue` holds, in minutes.
pub(crate) fn minutes_in(issue: &Issue, content: &Content) -> Option<i64> {
    let field = field_of(content)?;
    issue
        .fields
        .get(field.item_id.to_string())
        .and_then(serde_json::Value::as_f64)
        .and_then(rules::minutes_of)
}

/// Sets the remaining work of the ticket `id` of `project` to `minutes`
/// (`None` clears it) as the member of `tx`, through the edit core; the
/// ticket as stored. The field errors read `remaining` (`not_applicable`
/// when the ticket's type has no remaining work).
pub(crate) async fn set(
    tx: &mut TenantTx,
    project: Uuid,
    id: Uuid,
    minutes: Option<i64>,
) -> Result<Issue, Problem> {
    let issue = locked(tx, id, None).await?;
    let content = Content::of(tx, project).await?;
    let not_applicable = || Problem::validation(vec![FieldError::new("remaining", "not_applicable")]);
    let field = field_of(&content).ok_or_else(not_applicable)?;
    let value = minutes.map_or(serde_json::Value::Null, |m| serde_json::json!(rules::hours_of(m)));
    let edit = infra::tickets::edit::Edit {
        fields: [(field.item_id, value)].into_iter().collect(),
        ..Default::default()
    };
    let author = tx.author();
    let account = tx.account_id();
    let edited = infra::tickets::edit::apply(tx, author, account, project, issue, &content, &edit)
        .await?
        .map_err(|errors| {
            Problem::validation(
                errors
                    .into_iter()
                    .map(|e| FieldError::new("remaining", e.code))
                    .collect(),
            )
        })?;
    Ok(edited.issue)
}

/// Lowers the remaining work of the ticket `id` of `project` by `logged`
/// minutes, never below zero, when it holds some and the field takes the
/// new value (time logged without saying the remaining work, as Jira's
/// "adjust automatically"); nothing otherwise.
pub(crate) async fn adjust(tx: &mut TenantTx, project: Uuid, id: Uuid, logged: i64) -> Result<(), Problem> {
    let issue = locked(tx, id, None).await?;
    let content = Content::of(tx, project).await?;
    let current = minutes_in(&issue, &content);
    let Some(suggested) = rules::suggest_remaining(current, logged).filter(|s| Some(*s) != current) else {
        return Ok(());
    };
    // A rule of the field refusing the value leaves it as it was.
    match set(tx, project, id, Some(suggested)).await {
        Err(problem) if problem.code == ErrorCode::ValidationFailed => Ok(()),
        other => other.map(|_| ()),
    }
}

/// `PUT /api/v1/issues/{idOrKey}/remaining`.
#[utoipa::path(
    put,
    path = "/issues/{idOrKey}/remaining",
    tag = TAG,
    security(("session" = []), ("bearer" = ["tickets:write"])),
    operation_id = "setIssueRemainingWork",
    summary = "Re-estimate the remaining work of a ticket",
    description = "Members with `log_time` or `edit` on its project (tenant admins always). Sets \
                   the system field `remaining` (hours) like an edit: kept in the ticket's history, \
                   read by the hours burndown, written to the outbox as `issue.updated`.",
    params(("idOrKey" = String, Path, description = "Id, key or former key of the ticket")),
    request_body = RemainingBody,
    responses(
        (status = 200, description = "The remaining work", body = RemainingView, headers(
            ("ETag" = String, description = "Version of the ticket"),
        )),
        (status = 400, description = "`validation_failed`: `remaining` or `remainingMinutes` (`required`, `invalid`, `out_of_range`: below zero or too large, `not_allowed`: both given, `not_applicable`: the ticket's type has no remaining work, or a rule of the field)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`permission.denied`, or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such ticket visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`node.archived`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiPath(id_or_key): ApiPath<String>,
    ApiJson(body): ApiJson<RemainingBody>,
) -> Result<Response, Problem> {
    let (issue, project) = visible_issue(&state, &mut tx, &id_or_key).await?;
    let acting = crate::time_entries::acting(&state, &mut tx, project.id).await?;
    if !rules::can_estimate(&acting) {
        return Err(
            Problem::new(ErrorCode::PermissionDenied).with_detail("missing permission: log_time or edit")
        );
    }
    ensure_changeable(&project)?;
    let minutes = asked(body.remaining.as_deref(), body.remaining_minutes)?
        .ok_or_else(|| Problem::validation(vec![FieldError::new("remaining", "required")]))?;
    let updated = set(&mut tx, project.id, issue.id, minutes).await?;
    let content = Content::of(&mut tx, project.id).await?;
    let view = RemainingView {
        remaining_minutes: minutes_in(&updated, &content),
        version: updated.version,
    };
    tracing::info!(target: "audit", actor = %tx.account_id(), issue = %updated.id, remaining_minutes = ?view.remaining_minutes, "remaining work set");
    tx.commit().await?;
    let mut response = ApiJson(view).into_response();
    response.headers_mut().insert(header::ETAG, etag(updated.version));
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(result: Result<Option<Option<i64>>, Problem>) -> (String, &'static str) {
        let error = result.unwrap_err().errors.remove(0);
        (error.field, error.code)
    }

    #[test]
    fn remaining_work_is_typed_given_in_minutes_or_cleared() {
        assert_eq!(asked(None, None).unwrap(), None);
        assert_eq!(asked(Some("7h"), None).unwrap(), Some(Some(420)));
        assert_eq!(asked(Some("1,5"), None).unwrap(), Some(Some(90)));
        assert_eq!(asked(Some("0"), None).unwrap(), Some(Some(0)));
        assert_eq!(asked(None, Some(61 * 60)).unwrap(), Some(Some(3660)));
        assert_eq!(asked(Some("  "), None).unwrap(), Some(None));
        assert_eq!(
            code(asked(Some("7h"), Some(420))),
            ("remainingMinutes".to_owned(), "not_allowed")
        );
        assert_eq!(code(asked(Some("-1"), None)), ("remaining".to_owned(), "invalid"));
        assert_eq!(
            code(asked(None, Some(-5))),
            ("remainingMinutes".to_owned(), "out_of_range")
        );
        assert_eq!(
            code(asked(None, Some(rules::REMAINING_MAX_MINUTES + 1))),
            ("remainingMinutes".to_owned(), "out_of_range")
        );
    }
}
