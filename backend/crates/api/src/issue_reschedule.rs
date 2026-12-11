//! Rescheduling a ticket from the Gantt (specification §7, L12-US03): its
//! bar moved or resized changes its dates, and a move may take its
//! assignments along, in one transaction.
//!
//! A resize changes one date only: the assignments stay, and those outside
//! the ticket's new dates are flagged as L08 does. A move keeps the ticket's
//! length; asked to, every assignment's segments then move by the same
//! offset, in calendar days or in each resource's working days
//! (`domain::reschedule`). The overload of each assignment moved is checked
//! under its resource's lock, as a change of the assignment would be: in
//! blocking mode one overloaded resource refuses the whole move, unless a
//! member allowed to forces it, which is traced. The preview computes the
//! same without writing, for the dialog shown before saving.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use domain::assignments::Segment;
use domain::audit::Action;
use domain::overload::{self as overload_rules, Outcome, Overload, Policy};
use domain::reschedule::{self as rules, Shift};
use domain::validation::FieldError;
use infra::assignments::{self as repo, Assignment, AssignmentInput, StoredSegment};
use infra::audit::Entry;
use infra::capacity::{local_date, sql_date};
use infra::issues::Issue;
use infra::nodes::Node;
use infra::overload::{self as checks, Candidate};
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::Date;
use utoipa::ToSchema;

use crate::assignments::{
    OverloadModeView, assigns, conflict_problem, domain_segments, forces, require_placeable, trace_forced,
};
use crate::etag::require_if_match;
use crate::extract::{AcceptLanguage, ApiJson, ApiPath};
use crate::issue_changes::{locked, require_edit, series_owned_changed, ticket_response};
use crate::issues::{Content, IssueView, TAG, issue_view, visible_issue};
use crate::nodes::ensure_changeable;
use crate::problem::{ErrorCode, OverloadDay, OverloadProblem, PROBLEM_JSON, Problem, ProblemBody};
use crate::roles::Language;
use crate::tenant::{AppState, TenantTx};

/// Days around the dates involved for which the resources' absences and
/// closures are read, beyond twice the offset: working days farther away
/// count by their week and public holidays only.
const WINDOW_MARGIN: i32 = 120;

/// How the assignments follow the ticket.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = RescheduleShift)]
pub enum ShiftView {
    /// They stay: only the ticket's dates change.
    #[default]
    None,
    /// By the ticket's offset, in calendar days.
    CalendarDays,
    /// By as many working days of each resource as the ticket's first day
    /// moved over.
    WorkingDays,
}

impl From<ShiftView> for Shift {
    fn from(view: ShiftView) -> Self {
        match view {
            ShiftView::None => Self::None,
            ShiftView::CalendarDays => Self::CalendarDays,
            ShiftView::WorkingDays => Self::WorkingDays,
        }
    }
}

impl ShiftView {
    const fn unit(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::CalendarDays => "calendar_days",
            Self::WorkingDays => "working_days",
        }
    }
}

/// A ticket's new dates, and what its assignments do.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    as = Reschedule,
    example = json!({"startDate": "2027-03-08", "dueDate": "2027-03-12", "shift": "calendar_days", "force": false})
)]
pub struct RescheduleBody {
    /// The new start date; `null`: none.
    #[schema(value_type = Option<String>, format = Date)]
    start_date: Option<Date>,
    /// The new due date; `null`: none.
    #[schema(value_type = Option<String>, format = Date)]
    due_date: Option<Date>,
    /// Only for a move (both dates it has by the same offset): its
    /// assignments follow; needs `assign_resources`.
    #[serde(default)]
    shift: ShiftView,
    /// Writes despite overloads in blocking mode; needs `force_overload`.
    #[serde(default)]
    force: bool,
}

/// A ticket's new dates to preview, and what its assignments would do.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    as = ReschedulePreviewFields,
    example = json!({"startDate": "2027-03-08", "dueDate": "2027-03-12", "shift": "working_days"})
)]
pub struct PreviewBody {
    #[schema(value_type = Option<String>, format = Date)]
    start_date: Option<Date>,
    #[schema(value_type = Option<String>, format = Date)]
    due_date: Option<Date>,
    #[serde(default)]
    shift: ShiftView,
}

/// An assignment as it would move.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = RescheduledAssignment)]
pub struct MovedView {
    assignment_id: Uuid,
    resource_id: Uuid,
    resource_name: String,
    /// Its first and last day now.
    #[schema(value_type = String, format = Date)]
    start: Date,
    #[schema(value_type = String, format = Date)]
    end: Date,
    /// Its first and last day once moved.
    #[schema(value_type = String, format = Date)]
    new_start: Date,
    #[schema(value_type = String, format = Date)]
    new_end: Date,
}

/// What rescheduling a ticket would give, without writing it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ReschedulePreview)]
pub struct PreviewView {
    /// The ticket's offset in calendar days; none for a resize.
    #[schema(example = 7)]
    offset_days: Option<i32>,
    /// Its assignments, all of them.
    assignment_count: usize,
    /// The member may shift them (`assign_resources`).
    can_shift: bool,
    /// How they would move, by `shift`; empty when they stay.
    assignments: Vec<MovedView>,
    /// The days the move would overload, by date, with their resource.
    overloads: Vec<OverloadDay>,
    mode: OverloadModeView,
    /// The write would be refused (blocking mode, overloads, not forced).
    blocked: bool,
    /// The member may force it.
    forceable: bool,
}

/// An assignment and its segments once moved.
struct Move {
    assignment: Assignment,
    segments: Vec<StoredSegment>,
}

/// The overloads of the moves, by resource.
struct Checked {
    overloads: Vec<(usize, Vec<Overload>)>,
}

impl Checked {
    fn all(&self) -> Vec<Overload> {
        self.overloads
            .iter()
            .flat_map(|(_, days)| days.iter().cloned())
            .collect()
    }
}

fn dates_of(issue: &Issue) -> (Option<Date>, Option<Date>) {
    (issue.start_date, issue.due_date)
}

fn local(dates: (Option<Date>, Option<Date>)) -> (Option<domain::dates::Date>, Option<domain::dates::Date>) {
    (dates.0.and_then(local_date), dates.1.and_then(local_date))
}

fn shift_error(error: rules::MoveError) -> Problem {
    Problem::validation(vec![FieldError::new("shift", error.code())])
}

fn stored(segments: &[Segment], before: &[StoredSegment]) -> Result<Vec<StoredSegment>, Problem> {
    segments
        .iter()
        .zip(before)
        .map(|(s, b)| {
            let (Some(start), Some(end)) = (sql_date(s.start), sql_date(s.end)) else {
                return Err(Problem::validation(vec![FieldError::new(
                    "shift",
                    "out_of_range",
                )]));
            };
            Ok(StoredSegment {
                start,
                end,
                mode: b.mode,
                value: b.value,
            })
        })
        .collect()
}

/// The ticket's offset when its dates go from `before` to `after`.
fn offset_of(
    before: (Option<Date>, Option<Date>),
    after: (Option<Date>, Option<Date>),
) -> Result<i32, rules::MoveError> {
    rules::offset(local(before), local(after))
}

/// The assignments of a ticket moved by `offset` days from `before`, their
/// segments moved by `shift`.
async fn moves(
    tx: &mut TenantTx,
    assignments: Vec<Assignment>,
    before: (Option<Date>, Option<Date>),
    offset: i32,
    shift: Shift,
) -> Result<Vec<Move>, Problem> {
    let assignments: Vec<Assignment> = assignments
        .into_iter()
        .filter(|a| !a.segments.is_empty())
        .collect();
    match shift {
        Shift::None => Ok(Vec::new()),
        Shift::CalendarDays => assignments
            .into_iter()
            .map(|assignment| {
                let moved = rules::shift_by_days(&domain_segments(&assignment.segments), offset);
                let segments = stored(&moved, &assignment.segments)?;
                Ok(Move { assignment, segments })
            })
            .collect(),
        Shift::WorkingDays => {
            let Some(anchor) = local(before).0.or(local(before).1) else {
                return Ok(Vec::new());
            };
            let reach = offset.abs().saturating_mul(2).saturating_add(WINDOW_MARGIN);
            let mut resources: Vec<(Uuid, Option<Uuid>)> = assignments
                .iter()
                .map(|a| (a.resource.id, a.resource.calendar_id))
                .collect();
            resources.sort_unstable();
            resources.dedup();
            let spans: Vec<(Date, Date)> = assignments.iter().filter_map(Assignment::span).collect();
            let first = spans.iter().map(|s| s.0).chain(before.0).chain(before.1).min();
            let last = spans.iter().map(|s| s.1).chain(before.0).chain(before.1).max();
            let (Some(first), Some(last)) = (first.and_then(local_date), last.and_then(local_date)) else {
                return Ok(Vec::new());
            };
            let (Some(from), Some(to)) = (sql_date(first.add_days(-reach)), sql_date(last.add_days(reach)))
            else {
                return Err(Problem::validation(vec![FieldError::new(
                    "shift",
                    "out_of_range",
                )]));
            };
            let inputs = infra::day_capacity::load(tx, &resources, from, to).await?;
            let mut moved = Vec::with_capacity(assignments.len());
            for assignment in assignments {
                let levels = inputs.levels(assignment.resource.id);
                let segments = domain_segments(&assignment.segments);
                let shifted = match inputs.calendar(assignment.resource.id, &levels) {
                    Some(calendar) => {
                        let working = |d| calendar.day(d).scheduled > 0;
                        let count = rules::working_days_between(anchor, anchor.add_days(offset), working);
                        rules::shift_by_working_days(&segments, count, offset, working)
                    }
                    None => rules::shift_by_days(&segments, offset),
                };
                let segments = stored(&shifted, &assignment.segments)?;
                moved.push(Move { assignment, segments });
            }
            Ok(moved)
        }
    }
}

/// The overloads of `moves`, each resource locked first (in id order,
/// held until the transaction ends).
async fn check(tx: &mut TenantTx, policy: &Policy, moves: &[Move], lock: bool) -> Result<Checked, Problem> {
    if lock {
        let mut resources: Vec<Uuid> = moves.iter().map(|m| m.assignment.resource.id).collect();
        resources.sort_unstable();
        resources.dedup();
        for resource in resources {
            checks::lock_resource(tx, resource).await?;
        }
    }
    let mut overloads = Vec::new();
    for (i, moved) in moves.iter().enumerate() {
        let a = &moved.assignment;
        let days = checks::day_loads(
            tx,
            policy,
            &Candidate {
                assignment_id: Some(a.id),
                issue_id: a.issue_id,
                resource_id: a.resource.id,
                calendar_id: a.resource.calendar_id,
                provisional: a.provisional,
                segments: &moved.segments,
            },
        )
        .await?;
        let found = overload_rules::overloads(&days, policy);
        if !found.is_empty() {
            overloads.push((i, found));
        }
    }
    Ok(Checked { overloads })
}

/// The overloaded days of `checked`, with their resource, by date.
fn overload_days(moves: &[Move], checked: &Checked) -> Vec<OverloadDay> {
    let mut days: Vec<OverloadDay> = checked
        .overloads
        .iter()
        .flat_map(|(i, found)| {
            let resource = &moves[*i].assignment.resource;
            found.iter().filter_map(move |o| {
                Some(OverloadDay {
                    date: sql_date(o.date)?,
                    planned_minutes: o.planned,
                    available_minutes: o.available,
                    limit_minutes: o.limit,
                    resource_id: Some(resource.id),
                    resource_name: Some(resource.display_name.clone()),
                })
            })
        })
        .collect();
    days.sort_by_key(|d| d.date);
    days
}

fn moved_view(moved: &Move) -> Option<MovedView> {
    let (start, end) = moved.assignment.span()?;
    let new_start = moved.segments.iter().map(|s| s.start).min()?;
    let new_end = moved.segments.iter().map(|s| s.end).max()?;
    Some(MovedView {
        assignment_id: moved.assignment.id,
        resource_id: moved.assignment.resource.id,
        resource_name: moved.assignment.resource.display_name.clone(),
        start,
        end,
        new_start,
        new_end,
    })
}

/// `edit` on the ticket's project, and `assign_resources` when its
/// assignments are to follow.
async fn require_rights(
    state: &AppState,
    tx: &mut TenantTx,
    project: &Node,
    shift: ShiftView,
) -> Result<(), Problem> {
    require_edit(state, tx, project.id).await?;
    ensure_changeable(project)?;
    if shift != ShiftView::None && !assigns(state, tx, project).await? {
        return Err(
            Problem::new(ErrorCode::PermissionDenied).with_detail("missing permission: assign_resources")
        );
    }
    Ok(())
}

/// `POST /api/v1/issues/{idOrKey}/reschedule`: requires `If-Match`.
#[utoipa::path(
    post,
    path = "/issues/{idOrKey}/reschedule",
    tag = TAG,
    security(("session" = []), ("bearer" = ["tickets:write"])),
    operation_id = "rescheduleIssue",
    summary = "Reschedule a ticket, its assignments along",
    description = "Members with `edit` on its project (tenant admins always): the ticket's dates \
                   change as an edit of them would (L05 rules, a milestone keeps one day). With \
                   `shift`, only for a move (both dates it has by the same offset) and with \
                   `assign_resources`, every assignment's segments move by that offset, in calendar \
                   days or in each resource's working days; their overloads are checked as a change \
                   of each would be, and one refused refuses all (`workload.overload`, listing the \
                   days with their resource) unless `force`. All or nothing, in one transaction; the \
                   history keeps the offset and its unit.",
    params(
        ("idOrKey" = String, Path, description = "Id, key or former key of the ticket"),
        ("If-Match" = String, Header, description = "ETag of the version moved, or `*`"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    request_body = RescheduleBody,
    responses(
        (status = 200, description = "The ticket as rescheduled", body = IssueView,
         headers(("ETag" = String, description = "Its new version"))),
        (status = 400, description = "`validation.failed`: invalid dates, or `shift` with no \
                                      dates (`no_dates`) or for a resize (`not_a_move`)",
         body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`permission.denied`: `edit`, `assign_resources` or `force_overload`",
         body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such ticket visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`workload.overload` (blocking mode, not forced), \
                                      `assignment.segments_overlap`, `node.archived`",
         body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "`precondition_failed`: the ticket changed since", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`precondition_required`: no `If-Match`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn reschedule(
    State(state): State<AppState>,
    mut tx: TenantTx,
    accept: AcceptLanguage,
    headers: HeaderMap,
    ApiPath(id_or_key): ApiPath<String>,
    ApiJson(body): ApiJson<RescheduleBody>,
) -> Result<Response, Problem> {
    let if_match = require_if_match(&headers)?;
    let (issue, project) = visible_issue(&state, &mut tx, &id_or_key).await?;
    require_rights(&state, &mut tx, &project, body.shift).await?;
    let forceable = forces(&state, &mut tx, &project).await?;
    if body.force && !forceable {
        return Err(
            Problem::new(ErrorCode::PermissionDenied).with_detail("missing permission: force_overload")
        );
    }
    let issue = locked(&mut tx, issue.id, if_match.versions()).await?;
    let before = issue.clone();
    let after = (body.start_date, body.due_date);
    let offset = match body.shift {
        ShiftView::None => 0,
        _ => offset_of(dates_of(&before), after).map_err(shift_error)?,
    };
    let content = Content::of(&mut tx, project.id).await?;
    let edit = infra::tickets::edit::Edit {
        start_date: Some(body.start_date),
        due_date: Some(body.due_date),
        ..infra::tickets::edit::Edit::default()
    };
    let author = tx.author();
    let account = tx.account_id();
    let edited = infra::tickets::edit::apply(&mut tx, author, account, project.id, issue, &content, &edit)
        .await?
        .map_err(Problem::validation)?;
    if series_owned_changed(&before, &edited.issue) {
        infra::series_edits::detach(&mut tx, before.id, author).await?;
    }
    if dates_of(&before) != dates_of(&edited.issue) {
        infra::time_slots::release(&mut tx, before.id).await?;
    }

    let assignments = repo::of_issue(&mut tx, before.id).await?;
    let moves = moves(&mut tx, assignments, dates_of(&before), offset, body.shift.into()).await?;
    if !moves.is_empty() {
        let policy = checks::policy(&mut tx).await?;
        let checked = check(&mut tx, &policy, &moves, true).await?;
        if let Outcome::Refused(days) = overload_rules::decide(&policy, checked.all(), body.force) {
            let first = days.first().map(|d| d.date.to_string()).unwrap_or_default();
            return Err(Problem::overload(
                OverloadProblem {
                    days: overload_days(&moves, &checked),
                    forceable,
                },
                format!(
                    "{} day(s) over a resource's capacity plus tolerance, the first on {first}",
                    days.len()
                ),
            ));
        }
        for moved in &moves {
            let resource = (
                moved.assignment.resource.id,
                moved.assignment.resource.calendar_id,
            );
            require_placeable(&mut tx, resource, &moved.segments).await?;
        }
        for (i, moved) in moves.iter().enumerate() {
            let input = AssignmentInput {
                provisional: moved.assignment.provisional,
                segments: moved.segments.clone(),
            };
            let updated = repo::update(&mut tx, moved.assignment.id, None, &input, Some(account))
                .await?
                .map_err(conflict_problem)?;
            let own = checked
                .overloads
                .iter()
                .find(|(j, _)| *j == i)
                .map(|(_, days)| days.clone())
                .unwrap_or_default();
            let outcome = overload_rules::decide(&policy, own, body.force);
            trace_forced(&mut tx, &outcome, &updated).await?;
        }
        infra::audit::record(
            &mut tx,
            before.id,
            author,
            &[Entry {
                new: Some(json!({"days": offset, "unit": body.shift.unit(), "count": moves.len()})),
                ..Entry::action(Action::AssignmentsShifted)
            }],
        )
        .await?;
        tracing::info!(target: "audit", actor = %account, issue = %before.id, offset,
                       unit = body.shift.unit(), assignments = moves.len(), "assignments shifted");
    }
    let language = Language::of(&tx, &accept);
    let view = issue_view(&state, &mut tx, &language, edited.issue, &project, false).await?;
    tx.commit().await?;
    Ok(ticket_response(view, &language))
}

/// `POST /api/v1/issues/{idOrKey}/reschedule-preview`: changes nothing.
#[utoipa::path(
    post,
    path = "/issues/{idOrKey}/reschedule-preview",
    tag = TAG,
    security(("session" = []), ("bearer" = ["tickets:read"])),
    operation_id = "previewIssueReschedule",
    summary = "Preview rescheduling a ticket",
    description = "Members with `edit` on its project, and `assign_resources` for a `shift`: how \
                   its assignments would move and the days that would be overloaded, as the \
                   reschedule would check them. Changes nothing.",
    params(("idOrKey" = String, Path, description = "Id, key or former key of the ticket")),
    request_body = PreviewBody,
    responses(
        (status = 200, description = "The preview", body = PreviewView),
        (status = 400, description = "`validation.failed`: `shift` with no dates (`no_dates`) or \
                                      for a resize (`not_a_move`)",
         body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`permission.denied`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such ticket visible to the member", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn preview(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiPath(id_or_key): ApiPath<String>,
    ApiJson(body): ApiJson<PreviewBody>,
) -> Result<ApiJson<PreviewView>, Problem> {
    let (issue, project) = visible_issue(&state, &mut tx, &id_or_key).await?;
    require_rights(&state, &mut tx, &project, body.shift).await?;
    let can_shift = assigns(&state, &mut tx, &project).await?;
    let forceable = forces(&state, &mut tx, &project).await?;
    let after = (body.start_date, body.due_date);
    let offset = offset_of(dates_of(&issue), after);
    if body.shift != ShiftView::None {
        offset.map_err(shift_error)?;
    }
    let offset = offset.ok();
    let assignments = repo::of_issue(&mut tx, issue.id).await?;
    let assignment_count = assignments.len();
    let moves = match offset {
        Some(days) => moves(&mut tx, assignments, dates_of(&issue), days, body.shift.into()).await?,
        None => Vec::new(),
    };
    let policy = checks::policy(&mut tx).await?;
    let checked = check(&mut tx, &policy, &moves, false).await?;
    let blocked = matches!(
        overload_rules::decide(&policy, checked.all(), false),
        Outcome::Refused(_)
    );
    let view = PreviewView {
        offset_days: offset,
        assignment_count,
        can_shift,
        assignments: moves.iter().filter_map(moved_view).collect(),
        overloads: overload_days(&moves, &checked),
        mode: policy.mode.into(),
        blocked,
        forceable,
    };
    tx.commit().await?;
    Ok(ApiJson(view))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Date {
        Date::parse(text, &time::format_description::well_known::Iso8601::DATE).unwrap()
    }

    #[test]
    fn a_move_has_an_offset_and_a_resize_none() {
        let before = (Some(d("2027-03-01")), Some(d("2027-03-05")));
        assert_eq!(
            offset_of(before, (Some(d("2027-03-08")), Some(d("2027-03-12")))),
            Ok(7)
        );
        assert_eq!(
            offset_of(before, (Some(d("2027-03-01")), Some(d("2027-03-09")))),
            Err(rules::MoveError::NotAMove)
        );
        assert_eq!(
            offset_of((None, None), (None, None)),
            Err(rules::MoveError::NoDates)
        );
    }

    #[test]
    fn a_shift_body_defaults_to_dates_only() {
        let body: RescheduleBody =
            serde_json::from_value(json!({"startDate": "2027-03-08", "dueDate": null})).unwrap();
        assert_eq!(body.shift, ShiftView::None);
        assert!(!body.force);
        assert_eq!(body.due_date, None);
        assert!(
            serde_json::from_value::<RescheduleBody>(json!({"startDate": null, "dueDate": null, "x": 1}))
                .is_err()
        );
    }

    #[test]
    fn segments_keep_their_mode_and_value_when_stored_back() {
        let before = vec![StoredSegment {
            start: d("2027-03-01"),
            end: d("2027-03-05"),
            mode: domain::assignments::Mode::TotalEffort,
            value: 600,
        }];
        let shifted = rules::shift_by_days(&domain_segments(&before), 7);
        let back = stored(&shifted, &before).unwrap();
        assert_eq!(back[0].start, d("2027-03-08"));
        assert_eq!(back[0].end, d("2027-03-12"));
        assert_eq!(back[0].value, 600);
    }
}
