//! Request types of portals and public status labels (specification §11,
//! L13-US02). Tenant admins give a portal its request types, each with a
//! form built from the fields of the portal's project
//! ([`domain::request_types`]), and the labels requesters see for the
//! statuses; requesters read the forms in their language at
//! `GET /api/v1/portal/{slug}/request-types`.

use std::collections::{BTreeMap, BTreeSet};

use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::fields::Rules;
use domain::issue_types::is_permutation;
use domain::request_types::{
    Builtin, ConfigField, FieldRef, Item, RequestTypeInput, TypeInfo, effective, field_label, offers,
    public_status_label, validate, validate_status_labels,
};
use domain::validation::FieldError;
use domain::workflows::Category;
use infra::portals::{self as portals_repo, Portal};
use infra::request_types::{self as repo, RequestType, RequestTypeFields, WriteConflict};
use infra::tickets::{Content, type_ids_of};
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::config_fields::KindView;
use crate::etag::{if_none_match, require_if_match};
use crate::extract::{AcceptLanguage, ApiJson, ApiPath, ApiQuery};
use crate::idempotency::{self, Start};
use crate::issues::{FormFieldView, fields_shown};
use crate::portals::{FORBIDDEN, open, require_tenant_admin, with_etag};
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::roles::Language;
use crate::tenant::{PortalTx, TenantTx};
use crate::workflows::CategoryView;

pub use crate::portals::TAG;

type Labels = BTreeMap<String, String>;

const PATH: &str = "/api/v1/portals";

/// A built-in field of a request form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = RequestFieldBuiltin)]
pub enum BuiltinView {
    /// Always on the form, always required.
    Summary,
    Description,
    Priority,
    DueDate,
}

impl From<BuiltinView> for Builtin {
    fn from(view: BuiltinView) -> Self {
        match view {
            BuiltinView::Summary => Self::Summary,
            BuiltinView::Description => Self::Description,
            BuiltinView::Priority => Self::Priority,
            BuiltinView::DueDate => Self::DueDate,
        }
    }
}

impl From<Builtin> for BuiltinView {
    fn from(builtin: Builtin) -> Self {
        match builtin {
            Builtin::Summary => Self::Summary,
            Builtin::Description => Self::Description,
            Builtin::Priority => Self::Priority,
            Builtin::DueDate => Self::DueDate,
        }
    }
}

/// `(builtin, fieldId)` of a field reference: exactly one is set.
fn ref_parts(field: FieldRef) -> (Option<BuiltinView>, Option<Uuid>) {
    match field {
        FieldRef::Builtin(b) => (Some(b.into()), None),
        FieldRef::Custom(id) => (None, Some(Uuid::from_u128(id))),
    }
}

/// A field of a request form, as a tenant admin sets it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = RequestFieldFields)]
pub struct FieldBody {
    /// A built-in field; or else `fieldId`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    builtin: Option<BuiltinView>,
    /// A field of the project configuration (its id across versions); or
    /// else `builtin`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    field_id: Option<Uuid>,
    /// Its label on the form, per language, 80 characters at most; none:
    /// the field's own.
    #[serde(default)]
    label_translations: Labels,
    /// A help text under it, per language, 200 characters at most.
    #[serde(default)]
    help_translations: Labels,
    /// The requester must fill it in. Fields required by the configuration
    /// (and the summary) must be.
    #[serde(default)]
    required: bool,
}

/// A request type to create, or its new settings.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = RequestTypeFields, example = json!({
    "nameTranslations": {"fr": "Signaler un incident", "en": "Report an incident"},
    "descriptionTranslations": {"en": "Something does not work as it should."},
    "icon": "report",
    "issueTypeId": "01938c9e-7f3a-7cc2-9a41-6b1d2c3e4f50",
    "fields": [
        {"builtin": "summary", "required": true},
        {"builtin": "description", "helpTranslations": {"en": "What happened, and when?"}},
        {"fieldId": "01938c9e-7f3a-7cc2-9a41-6b1d2c3e4f51", "required": true}
    ]
}))]
pub struct RequestTypeBody {
    /// Its name per language, 80 characters at most, at least one.
    name_translations: Labels,
    /// What it is for, per language, 300 characters at most.
    #[serde(default)]
    description_translations: Labels,
    /// A Material Symbols name.
    #[schema(example = "report")]
    icon: String,
    /// The issue type of the tickets it creates: a type of the project's
    /// configuration, neither a sub-task nor a milestone type.
    issue_type_id: Uuid,
    /// The fields of its form, in order, 30 at most: the summary, and every
    /// field the configuration requires at creation for the type.
    fields: Vec<FieldBody>,
}

impl RequestTypeBody {
    /// Its fields, each a built-in one or a configuration's one.
    fn items(&self) -> Result<Vec<Item>, Problem> {
        let mut errors = Vec::new();
        let items: Vec<Item> = self
            .fields
            .iter()
            .enumerate()
            .filter_map(|(i, f)| {
                let field = match (f.builtin, f.field_id) {
                    (Some(b), None) => FieldRef::Builtin(b.into()),
                    (None, Some(id)) => FieldRef::Custom(id.as_u128()),
                    _ => {
                        errors.push(FieldError::new(format!("fields[{i}]"), "builtin_or_field_id"));
                        return None;
                    }
                };
                Some(Item {
                    field,
                    label: f.label_translations.clone(),
                    help: f.help_translations.clone(),
                    required: f.required,
                })
            })
            .collect();
        if errors.is_empty() {
            Ok(items)
        } else {
            Err(Problem::validation(errors))
        }
    }

    fn fields<'a>(&'a self, items: &'a [Item]) -> RequestTypeFields<'a> {
        RequestTypeFields {
            issue_type_id: self.issue_type_id,
            name_translations: &self.name_translations,
            description_translations: &self.description_translations,
            icon: &self.icon,
            items,
        }
    }
}

/// The order of a portal's request types.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = RequestTypeOrder, example = json!({"ids": ["0193a4f2-7c1e-7d5a-9b3e-2f6c8a1d4e72", "0193a4f2-7c1e-7d5a-9b3e-2f6c8a1d4e71"]}))]
pub struct OrderBody {
    /// Every request type of the portal once, in the new order.
    ids: Vec<Uuid>,
}

/// Whether requesters can use a request type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = RequestTypeAvailability)]
pub enum AvailabilityView {
    Available,
    /// Its issue type is gone from the project's configuration, or became a
    /// sub-task or milestone type: hidden from requesters.
    IssueTypeMissing,
    /// The configuration now requires at creation a field a portal cannot
    /// offer (a person, group or ticket picker, or a system field): hidden
    /// from requesters.
    RequiredFieldNotOfferable,
}

/// The issue type of a request type.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = RequestTypeIssueType)]
pub struct IssueTypeView {
    id: Uuid,
    label: Option<String>,
    icon: String,
    /// One of the `--app-type-*` tokens.
    color: String,
}

/// A field of a request form, as tenant admins see it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = RequestField)]
pub struct FieldView {
    #[serde(skip_serializing_if = "Option::is_none")]
    builtin: Option<BuiltinView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    field_id: Option<Uuid>,
    /// Its label in the request's language: the admin's, else the field's.
    label: Option<String>,
    label_translations: Labels,
    help_translations: Labels,
    required: bool,
    /// Required at creation by the configuration (the summary always is):
    /// it stays on the form, required.
    required_by_configuration: bool,
    /// No longer offered by the configuration (hidden at creation, removed,
    /// or not for this type): left out of the form.
    dropped: bool,
    /// The type of a configuration's field.
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<KindView>,
}

/// A request type, as tenant admins see it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = RequestType)]
pub struct RequestTypeView {
    id: Uuid,
    /// In the request's language.
    name: Option<String>,
    name_translations: Labels,
    description: Option<String>,
    description_translations: Labels,
    icon: String,
    issue_type_id: Uuid,
    /// None when gone from the configuration.
    #[schema(required = true)]
    issue_type: Option<IssueTypeView>,
    /// In order, as set.
    fields: Vec<FieldView>,
    availability: AvailabilityView,
    position: i32,
    #[schema(example = 1)]
    version: i64,
}

/// The request types of a portal.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RequestTypeList {
    /// In their order on the portal.
    items: Vec<RequestTypeView>,
}

/// A field a request type may put on its form.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = RequestFieldOffer)]
pub struct OfferView {
    #[serde(skip_serializing_if = "Option::is_none")]
    builtin: Option<BuiltinView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    field_id: Option<Uuid>,
    label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<KindView>,
    /// Must be on the form, required.
    required_by_configuration: bool,
}

/// An issue type a request type may create tickets of.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = RequestTypeOption)]
pub struct OptionView {
    id: Uuid,
    label: Option<String>,
    icon: String,
    color: String,
    /// False when the configuration requires at creation a field a portal
    /// cannot offer: no request type may use it.
    offerable: bool,
    /// The fields its forms may hold, built-in ones first.
    fields: Vec<OfferView>,
}

/// What request types of a portal may be made of.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RequestTypeOptions {
    /// The project configuration's types, sub-task and milestone types
    /// left out.
    issue_types: Vec<OptionView>,
}

/// The public label of a status on a portal.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalStatusLabel)]
pub struct StatusLabelView {
    status_id: Uuid,
    /// The workflow, in the request's language.
    workflow: Option<String>,
    /// The internal name of the status.
    status: Option<String>,
    category: CategoryView,
    /// The configuration's portal label, used without the portal's own.
    configuration_label: Option<String>,
    /// The portal's own label; empty: none.
    label_translations: Labels,
    /// What requesters see, in the request's language.
    label: String,
}

/// The statuses of the workflows a portal's request types use.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StatusLabelList {
    /// By workflow, then in workflow order.
    items: Vec<StatusLabelView>,
}

/// One public label of a status.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = PortalStatusLabelFields)]
pub struct StatusLabelBody {
    status_id: Uuid,
    /// Per language, 60 characters at most; empty: none.
    #[serde(default)]
    label_translations: Labels,
}

/// The public labels of a portal's statuses.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = PortalStatusLabels, example = json!({"labels": [{"statusId": "0193a4f2-7c1e-7d5a-9b3e-2f6c8a1d4e71", "labelTranslations": {"en": "We are on it", "fr": "En cours de traitement"}}]}))]
pub struct StatusLabelsBody {
    /// Every label the portal sets: the statuses left out lose theirs.
    labels: Vec<StatusLabelBody>,
}

/// A field of a form, as requesters get it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalRequestField)]
pub struct PortalFieldView {
    #[serde(skip_serializing_if = "Option::is_none")]
    builtin: Option<BuiltinView>,
    /// A field of the project configuration: its type, options and values.
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<FormFieldView>,
    label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    help: Option<String>,
    required: bool,
}

/// A request type, as requesters get it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalRequestType)]
pub struct PortalRequestTypeView {
    id: Uuid,
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    icon: String,
    /// In order.
    fields: Vec<PortalFieldView>,
}

/// The request types of a portal, as requesters get them.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PortalRequestTypeList {
    /// The available ones, in their order.
    items: Vec<PortalRequestTypeView>,
}

/// The configuration a portal's forms are resolved against.
pub(crate) struct Config {
    pub(crate) content: Content,
    type_ids: Vec<Vec<u128>>,
    types: Vec<TypeInfo>,
}

impl Config {
    pub(crate) async fn of(conn: &mut infra::sqlx::PgConnection, portal: &Portal) -> Result<Self, Problem> {
        let content = Content::of(conn, portal.project.id).await?;
        let type_ids = type_ids_of(&content.fields);
        let types = content
            .types
            .iter()
            .map(|t| TypeInfo {
                id: t.item_id.as_u128(),
                is_subtask: t.is_subtask,
                is_milestone: t.is_milestone,
            })
            .collect();
        Ok(Self {
            content,
            type_ids,
            types,
        })
    }

    pub(crate) fn fields(&self) -> Vec<ConfigField<'_>> {
        self.content
            .fields
            .iter()
            .zip(&self.type_ids)
            .map(|(f, types)| ConfigField {
                id: f.item_id.as_u128(),
                kind: f.kind,
                is_system: f.is_system,
                is_calculated: f.options.is_calculated(),
                rules: Rules {
                    all_types: f.all_types,
                    issue_types: types,
                    rules: &f.rules,
                },
            })
            .collect()
    }

    pub(crate) fn type_info(&self, id: Uuid) -> Option<&TypeInfo> {
        self.types.iter().find(|t| t.id == id.as_u128())
    }

    /// The label of `field` in `language`: `custom`, else its own.
    fn label(&self, language: &Language, field: FieldRef, custom: &Labels) -> Option<String> {
        let own: Labels = match field {
            FieldRef::Builtin(b) => [
                ("fr".to_owned(), b.label("fr").to_owned()),
                ("en".to_owned(), b.label("en").to_owned()),
            ]
            .into(),
            FieldRef::Custom(id) => self
                .content
                .fields
                .iter()
                .find(|f| f.item_id.as_u128() == id)
                .map(|f| f.label_translations.clone())
                .unwrap_or_default(),
        };
        field_label(custom, &own, language.locale(), language.fallback()).map(str::to_owned)
    }

    fn kind(&self, field: FieldRef) -> Option<KindView> {
        match field {
            FieldRef::Builtin(_) => None,
            FieldRef::Custom(id) => self
                .content
                .fields
                .iter()
                .find(|f| f.item_id.as_u128() == id)
                .map(|f| f.kind.into()),
        }
    }

    fn view(&self, language: &Language, request_type: RequestType) -> RequestTypeView {
        let fields = self.fields();
        let issue_type = self
            .content
            .types
            .iter()
            .find(|t| t.item_id == request_type.issue_type_id);
        let offered = self
            .type_info(request_type.issue_type_id)
            .filter(|t| t.allowed())
            .map(|t| offers(&fields, t.id));
        let availability = match &offered {
            None => AvailabilityView::IssueTypeMissing,
            Some(Err(_)) => AvailabilityView::RequiredFieldNotOfferable,
            Some(Ok(_)) => AvailabilityView::Available,
        };
        let offered = offered.and_then(Result::ok).unwrap_or_default();
        let field_views = request_type
            .items
            .iter()
            .map(|item| {
                let offer = offered.iter().find(|o| o.field == item.field);
                let (builtin, field_id) = ref_parts(item.field);
                FieldView {
                    builtin,
                    field_id,
                    label: self.label(language, item.field, &item.label),
                    label_translations: item.label.clone(),
                    help_translations: item.help.clone(),
                    required: item.required,
                    required_by_configuration: offer.is_some_and(|o| o.required_by_configuration),
                    dropped: offer.is_none(),
                    kind: self.kind(item.field),
                }
            })
            .collect();
        RequestTypeView {
            id: request_type.id,
            name: language.label(&request_type.name_translations),
            name_translations: request_type.name_translations,
            description: language.label(&request_type.description_translations),
            description_translations: request_type.description_translations,
            icon: request_type.icon,
            issue_type_id: request_type.issue_type_id,
            issue_type: issue_type.map(|t| IssueTypeView {
                id: t.item_id,
                label: language.label(&t.label_translations),
                icon: t.icon.clone(),
                color: t.color.clone(),
            }),
            fields: field_views,
            availability,
            position: request_type.position,
            version: request_type.version,
        }
    }

    fn options(&self, language: &Language) -> RequestTypeOptions {
        let fields = self.fields();
        let issue_types = self
            .content
            .types
            .iter()
            .filter(|t| !t.is_subtask && !t.is_milestone)
            .map(|t| {
                let offered = offers(&fields, t.item_id.as_u128());
                OptionView {
                    id: t.item_id,
                    label: language.label(&t.label_translations),
                    icon: t.icon.clone(),
                    color: t.color.clone(),
                    offerable: offered.is_ok(),
                    fields: offered
                        .unwrap_or_default()
                        .into_iter()
                        .map(|o| {
                            let (builtin, field_id) = ref_parts(o.field);
                            OfferView {
                                builtin,
                                field_id,
                                label: self.label(language, o.field, &Labels::new()),
                                kind: self.kind(o.field),
                                required_by_configuration: o.required_by_configuration,
                            }
                        })
                        .collect(),
                }
            })
            .collect();
        RequestTypeOptions { issue_types }
    }

    /// The statuses of the workflows the `request_types` create tickets
    /// in, by workflow then in workflow order.
    fn statuses(&self, request_types: &[RequestType]) -> Vec<&infra::workflows::Status> {
        let used: BTreeSet<Uuid> = request_types
            .iter()
            .filter_map(|r| {
                self.content
                    .types
                    .iter()
                    .find(|t| t.item_id == r.issue_type_id)
                    .and_then(|t| t.workflow_id)
            })
            .collect();
        let workflows = &self.content.workflows;
        let mut statuses: Vec<&infra::workflows::Status> = workflows
            .statuses
            .iter()
            .filter(|s| used.contains(&s.workflow_id))
            .collect();
        let workflow_position = |id: Uuid| {
            workflows
                .workflows
                .iter()
                .find(|w| w.item_id == id)
                .map_or(i32::MAX, |w| w.position)
        };
        statuses.sort_by_key(|s| (workflow_position(s.workflow_id), s.position));
        statuses
    }

    fn status_labels(
        &self,
        language: &Language,
        request_types: &[RequestType],
        portal_labels: &BTreeMap<Uuid, Labels>,
    ) -> StatusLabelList {
        let empty = Labels::new();
        let items = self
            .statuses(request_types)
            .into_iter()
            .map(|s| {
                let own = portal_labels.get(&s.item_id).unwrap_or(&empty);
                let category = Category::parse(&s.category).unwrap_or(Category::Todo);
                StatusLabelView {
                    status_id: s.item_id,
                    workflow: self
                        .content
                        .workflows
                        .workflows
                        .iter()
                        .find(|w| w.item_id == s.workflow_id)
                        .and_then(|w| language.label(&w.label_translations)),
                    status: language.label(&s.label_translations),
                    category: CategoryView::of(&s.category),
                    configuration_label: language.label(&s.portal_label_translations),
                    label_translations: own.clone(),
                    label: public_status_label(
                        own,
                        &s.portal_label_translations,
                        category,
                        language.locale(),
                        language.fallback(),
                    )
                    .to_owned(),
                }
            })
            .collect();
        StatusLabelList { items }
    }
}

fn conflict_problem(conflict: WriteConflict) -> Problem {
    match conflict {
        WriteConflict::NotFound => Problem::new(ErrorCode::NotFound),
        WriteConflict::VersionMismatch => Problem::new(ErrorCode::PreconditionFailed),
        WriteConflict::TooMany => Problem::new(ErrorCode::RequestTypeLimit),
        WriteConflict::IssueTypeNotAllowed => {
            Problem::validation(vec![FieldError::new("issueTypeId", "not_allowed")])
        }
    }
}

/// The portal `id` of the tenant, or 404.
async fn portal_of(tx: &mut TenantTx, id: Uuid) -> Result<Portal, Problem> {
    portals_repo::find(tx, id)
        .await?
        .ok_or_else(|| Problem::new(ErrorCode::NotFound))
}

/// Checks `body` against the configuration: its fields.
fn checked(config: &Config, body: &RequestTypeBody) -> Result<Vec<Item>, Problem> {
    let items = body.items()?;
    let input = RequestTypeInput {
        name: &body.name_translations,
        description: &body.description_translations,
        icon: &body.icon,
        issue_type: body.issue_type_id.as_u128(),
        items: &items,
    };
    validate(&input, &config.types, &config.fields()).map_err(Problem::validation)?;
    Ok(items)
}

pub(crate) fn localized(language: &Language, response: impl IntoResponse) -> Response {
    let mut response = response.into_response();
    language.headers(&mut response);
    response
}

/// `GET /api/v1/portals/{id}/request-types`.
#[utoipa::path(
    get,
    path = "/portals/{id}/request-types",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "listRequestTypes",
    summary = "List the request types of a portal",
    description = "Tenant admins. In their order on the portal, each with its form as set and what the \
                   project configuration now makes of it.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    responses(
        (status = 200, description = "The request types", body = RequestTypeList),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal in this organization", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list(
    mut tx: TenantTx,
    accept: AcceptLanguage,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let portal = portal_of(&mut tx, id).await?;
    let config = Config::of(&mut tx, &portal).await?;
    let request_types = repo::list(&mut tx, id).await?;
    let language = Language::of(&tx, &accept);
    tx.commit().await?;
    let items = request_types
        .into_iter()
        .map(|r| config.view(&language, r))
        .collect();
    Ok(localized(&language, ApiJson(RequestTypeList { items })))
}

/// `GET /api/v1/portals/{id}/request-type-options`.
#[utoipa::path(
    get,
    path = "/portals/{id}/request-type-options",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "getRequestTypeOptions",
    summary = "What the request types of a portal may be made of",
    description = "Tenant admins. The issue types of the project's configuration a request type may create \
                   tickets of, each with the fields its form may hold: the built-in ones, then the \
                   configuration's fields that apply to the type and are not hidden at creation, except \
                   person, group and ticket pickers and system fields.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    responses(
        (status = 200, description = "The options", body = RequestTypeOptions),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal in this organization", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn options(
    mut tx: TenantTx,
    accept: AcceptLanguage,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let portal = portal_of(&mut tx, id).await?;
    let config = Config::of(&mut tx, &portal).await?;
    let language = Language::of(&tx, &accept);
    tx.commit().await?;
    Ok(localized(&language, ApiJson(config.options(&language))))
}

const BODY_ERRORS: &str = "`validation_failed`: `nameTranslations` (`required`, `too_long`, \
                           `unsupported_locale`), `descriptionTranslations`, `icon` (`invalid`), `issueTypeId` \
                           (`not_found`, `not_allowed`, `required_field_not_offerable`), `fields` (`too_many`, \
                           `missing_required`), `fields[i]` (`builtin_or_field_id`, `duplicate`), \
                           `fields[i].field` (`not_offered`), `fields[i].required` (`required_by_configuration`), \
                           `fields[i].labelTranslations`, `fields[i].helpTranslations` (`too_long`)";

/// `POST /api/v1/portals/{id}/request-types`: idempotent with
/// `Idempotency-Key`.
#[utoipa::path(
    post,
    path = "/portals/{id}/request-types",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "createRequestType",
    summary = "Add a request type to a portal",
    description = "Tenant admins. It comes last on the portal; a portal has 50 at most.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
        ("Idempotency-Key" = Option<String>, Header, description = "Unique key of this creation, 1 to 255 visible ASCII characters"),
    ),
    request_body = RequestTypeBody,
    responses(
        (status = 201, description = "Created", body = RequestTypeView, headers(
            ("ETag" = String, description = "Version of the request type"),
            ("Location" = String, description = "URL of the request type"),
        )),
        (status = 400, description = BODY_ERRORS, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal in this organization", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`request_type.limit`, or `idempotency_key.in_flight`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 422, description = "`Idempotency-Key` already used for another request", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create(
    mut tx: TenantTx,
    headers: HeaderMap,
    accept: AcceptLanguage,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<RequestTypeBody>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let key = match idempotency::start(
        &mut tx,
        &headers,
        &format!("POST {PATH}/{id}/request-types"),
        &body,
    )
    .await?
    {
        Start::Proceed(key) => key,
        Start::Replay(response) => return Ok(response),
    };
    let portal = portal_of(&mut tx, id).await?;
    let config = Config::of(&mut tx, &portal).await?;
    let items = checked(&config, &body)?;
    let account_id = tx.account_id();
    let created = repo::insert(&mut tx, id, infra::id::new_id(), &body.fields(&items), account_id)
        .await?
        .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %account_id, portal = %id, request_type = %created.id, "request type created");
    let language = Language::of(&tx, &accept);
    let (created_id, version) = (created.id, created.version);
    let view = config.view(&language, created);
    let response = idempotency::created(
        &mut tx,
        key.as_deref(),
        &view,
        format!("{PATH}/{id}/request-types/{created_id}"),
        version,
    )
    .await?;
    tx.commit().await?;
    Ok(response)
}

/// `GET /api/v1/portals/{id}/request-types/{requestTypeId}`.
#[utoipa::path(
    get,
    path = "/portals/{id}/request-types/{requestTypeId}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "getRequestType",
    summary = "Read a request type",
    description = "Tenant admins.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("requestTypeId" = Uuid, Path, description = "Id of the request type"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
        ("If-None-Match" = Option<String>, Header, description = "ETag already held: 304 if still current"),
    ),
    responses(
        (status = 200, description = "The request type", body = RequestTypeView, headers(
            ("ETag" = String, description = "Version of the request type"),
        )),
        (status = 304, description = "Not modified since the `If-None-Match` ETag"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal or request type", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn read(
    mut tx: TenantTx,
    headers: HeaderMap,
    accept: AcceptLanguage,
    ApiPath((id, request_type_id)): ApiPath<(Uuid, Uuid)>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let portal = portal_of(&mut tx, id).await?;
    let request_type = repo::find(&mut tx, id, request_type_id)
        .await?
        .ok_or_else(|| Problem::new(ErrorCode::NotFound))?;
    let version = request_type.version;
    if if_none_match(&headers, version) {
        tx.commit().await?;
        return Ok(with_etag(StatusCode::NOT_MODIFIED.into_response(), version));
    }
    let config = Config::of(&mut tx, &portal).await?;
    let language = Language::of(&tx, &accept);
    tx.commit().await?;
    let view = config.view(&language, request_type);
    Ok(with_etag(localized(&language, ApiJson(view)), version))
}

/// `PUT /api/v1/portals/{id}/request-types/{requestTypeId}`: requires
/// `If-Match`.
#[utoipa::path(
    put,
    path = "/portals/{id}/request-types/{requestTypeId}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "updateRequestType",
    summary = "Change a request type",
    description = "Tenant admins. Its place on the portal stays.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("requestTypeId" = Uuid, Path, description = "Id of the request type"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
        ("If-Match" = String, Header, description = "ETag of the version being replaced, or `*`"),
    ),
    request_body = RequestTypeBody,
    responses(
        (status = 200, description = "The request type", body = RequestTypeView, headers(
            ("ETag" = String, description = "New version of the request type"),
        )),
        (status = 400, description = BODY_ERRORS, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal or request type", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The request type changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn update(
    mut tx: TenantTx,
    headers: HeaderMap,
    accept: AcceptLanguage,
    ApiPath((id, request_type_id)): ApiPath<(Uuid, Uuid)>,
    ApiJson(body): ApiJson<RequestTypeBody>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let if_match = require_if_match(&headers)?;
    let portal = portal_of(&mut tx, id).await?;
    let config = Config::of(&mut tx, &portal).await?;
    let items = checked(&config, &body)?;
    let updated = repo::update(
        &mut tx,
        id,
        request_type_id,
        if_match.versions(),
        &body.fields(&items),
    )
    .await?
    .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %tx.account_id(), portal = %id, request_type = %request_type_id, "request type changed");
    let language = Language::of(&tx, &accept);
    tx.commit().await?;
    let version = updated.version;
    let view = config.view(&language, updated);
    Ok(with_etag(localized(&language, ApiJson(view)), version))
}

/// `DELETE /api/v1/portals/{id}/request-types/{requestTypeId}`: requires
/// `If-Match`.
#[utoipa::path(
    delete,
    path = "/portals/{id}/request-types/{requestTypeId}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "deleteRequestType",
    summary = "Remove a request type from a portal",
    description = "Tenant admins. The tickets it created stay in their project.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("requestTypeId" = Uuid, Path, description = "Id of the request type"),
        ("If-Match" = String, Header, description = "ETag of the request type, or `*`"),
    ),
    responses(
        (status = 204, description = "Removed"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal or request type", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The request type changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn delete(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath((id, request_type_id)): ApiPath<(Uuid, Uuid)>,
) -> Result<StatusCode, Problem> {
    require_tenant_admin(&tx)?;
    let if_match = require_if_match(&headers)?;
    portal_of(&mut tx, id).await?;
    repo::delete(&mut tx, id, request_type_id, if_match.versions())
        .await?
        .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %tx.account_id(), portal = %id, request_type = %request_type_id, "request type removed");
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /api/v1/portals/{id}/request-types/order`.
#[utoipa::path(
    put,
    path = "/portals/{id}/request-types/order",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "reorderRequestTypes",
    summary = "Order the request types of a portal",
    description = "Tenant admins. Every request type of the portal once, in the new order.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    request_body = OrderBody,
    responses(
        (status = 200, description = "The request types, in their new order", body = RequestTypeList),
        (status = 400, description = "`validation_failed`: `ids` `not_a_permutation`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal in this organization", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn reorder(
    mut tx: TenantTx,
    accept: AcceptLanguage,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<OrderBody>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let portal = portal_of(&mut tx, id).await?;
    let current = repo::list(&mut tx, id).await?;
    let ids: Vec<u128> = current.iter().map(|r| r.id.as_u128()).collect();
    let order: Vec<u128> = body.ids.iter().map(Uuid::as_u128).collect();
    if !is_permutation(&order, &ids) {
        return Err(Problem::validation(vec![FieldError::new(
            "ids",
            "not_a_permutation",
        )]));
    }
    repo::reorder(&mut tx, id, &body.ids).await?;
    let config = Config::of(&mut tx, &portal).await?;
    let request_types = repo::list(&mut tx, id).await?;
    let language = Language::of(&tx, &accept);
    tx.commit().await?;
    let items = request_types
        .into_iter()
        .map(|r| config.view(&language, r))
        .collect();
    Ok(localized(&language, ApiJson(RequestTypeList { items })))
}

/// `GET /api/v1/portals/{id}/status-labels`.
#[utoipa::path(
    get,
    path = "/portals/{id}/status-labels",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "listPortalStatusLabels",
    summary = "The labels requesters see for the statuses",
    description = "Tenant admins. The statuses of the workflows the portal's request types create tickets in, \
                   each with the label requesters see: the portal's own, else the configuration's portal \
                   label, else the label of its category; never the internal name.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    responses(
        (status = 200, description = "The statuses", body = StatusLabelList),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal in this organization", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn status_labels(
    mut tx: TenantTx,
    accept: AcceptLanguage,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let portal = portal_of(&mut tx, id).await?;
    let config = Config::of(&mut tx, &portal).await?;
    let request_types = repo::list(&mut tx, id).await?;
    let labels = repo::status_labels(&mut tx, id).await?;
    let language = Language::of(&tx, &accept);
    tx.commit().await?;
    Ok(localized(
        &language,
        ApiJson(config.status_labels(&language, &request_types, &labels)),
    ))
}

/// `PUT /api/v1/portals/{id}/status-labels`.
#[utoipa::path(
    put,
    path = "/portals/{id}/status-labels",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "setPortalStatusLabels",
    summary = "Set the labels requesters see for the statuses",
    description = "Tenant admins. Replaces the portal's labels: a status left out, or with no text, falls \
                   back to the configuration's portal label, else to its category's.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    request_body = StatusLabelsBody,
    responses(
        (status = 200, description = "The statuses", body = StatusLabelList),
        (status = 400, description = "`validation_failed`: `labels[i].statusId` (`not_found`: not a status of the \
                                      workflows of the request types; `duplicate`), \
                                      `labels[i].labelTranslations` (`too_long`, `unsupported_locale`)",
         body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal in this organization", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn set_status_labels(
    mut tx: TenantTx,
    accept: AcceptLanguage,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<StatusLabelsBody>,
) -> Result<Response, Problem> {
    require_tenant_admin(&tx)?;
    let portal = portal_of(&mut tx, id).await?;
    let config = Config::of(&mut tx, &portal).await?;
    let request_types = repo::list(&mut tx, id).await?;
    let known: Vec<u128> = config
        .statuses(&request_types)
        .iter()
        .map(|s| s.item_id.as_u128())
        .collect();
    let set: Vec<(u128, Labels)> = body
        .labels
        .iter()
        .map(|l| (l.status_id.as_u128(), l.label_translations.clone()))
        .collect();
    validate_status_labels(&set, &known).map_err(Problem::validation)?;
    let labels: Vec<(Uuid, Labels)> = body
        .labels
        .into_iter()
        .map(|l| (l.status_id, l.label_translations))
        .collect();
    if !repo::set_status_labels(&mut tx, id, &labels).await? {
        return Err(Problem::new(ErrorCode::NotFound));
    }
    tracing::info!(target: "audit", actor = %tx.account_id(), portal = %id, "portal status labels changed");
    let stored = repo::status_labels(&mut tx, id).await?;
    let language = Language::of(&tx, &accept);
    tx.commit().await?;
    Ok(localized(
        &language,
        ApiJson(config.status_labels(&language, &request_types, &stored)),
    ))
}

/// `GET /api/v1/portal/{slug}/request-types`.
#[utoipa::path(
    get,
    path = "/portal/{slug}/request-types",
    tag = TAG,
    operation_id = "listPortalRequestTypes",
    security((), ("session" = [])),
    summary = "The request types of a portal, for requesters",
    description = "Whoever gets into the portal (see `getPortalSite`). The request types requesters can use, \
                   in their order, each with its form resolved against the project configuration as it is \
                   now: in the `Accept-Language` language, else the organization's.",
    params(
        ("slug" = String, Path, description = "Slug of the portal"),
        ("Accept-Language" = Option<String>, Header, description = "Language of the labels"),
    ),
    responses(
        (status = 200, description = "The request types", body = PortalRequestTypeList),
        (status = 401, description = "`portal.sign_in_required`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`portal.access_denied`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal, or not published", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn portal_list(
    mut tx: PortalTx,
    accept: AcceptLanguage,
    ApiPath(slug): ApiPath<String>,
) -> Result<Response, Problem> {
    let portal = open(&mut tx, &slug).await?;
    let config = Config::of(&mut tx, &portal).await?;
    let request_types = repo::list(&mut tx, portal.id).await?;
    let language = Language::negotiated(tx.default_locale(), &accept);
    tx.commit().await?;
    let fields = config.fields();
    let empty = Labels::new();
    let items = request_types
        .iter()
        .filter_map(|r| {
            let form = effective(&r.items, config.type_info(r.issue_type_id), &fields, &empty).ok()?;
            let custom: Vec<u128> = form
                .iter()
                .filter_map(|e| match e.field {
                    FieldRef::Custom(id) => Some(id),
                    FieldRef::Builtin(_) => None,
                })
                .collect();
            let mut shown = fields_shown(
                &language,
                &config.content,
                &custom,
                r.issue_type_id.as_u128(),
                domain::fields::Step::Creation,
                &BTreeSet::new(),
            );
            let fields = form
                .iter()
                .map(|e| {
                    let (builtin, field_id) = ref_parts(e.field);
                    let field = field_id.and_then(|id| {
                        shown
                            .iter()
                            .position(|f| f.field_id() == id)
                            .map(|i| shown.swap_remove(i))
                    });
                    PortalFieldView {
                        builtin,
                        field,
                        label: config.label(&language, e.field, e.label),
                        help: language.label(e.help),
                        required: e.required,
                    }
                })
                .collect();
            Some(PortalRequestTypeView {
                id: r.id,
                name: language.label(&r.name_translations),
                description: language.label(&r.description_translations),
                icon: r.icon.clone(),
                fields,
            })
        })
        .collect();
    Ok(localized(&language, ApiJson(PortalRequestTypeList { items })))
}

/// `GET /api/v1/portal/{slug}/fields/{fieldId}/values`.
#[utoipa::path(
    get,
    path = "/portal/{slug}/fields/{fieldId}/values",
    tag = TAG,
    operation_id = "searchPortalFieldValues",
    security((), ("session" = [])),
    summary = "Search the values of a list field of a request form",
    description = "Whoever gets into the portal (see `getPortalSite`), for a field of one of its request types \
                   whose values come from a source: those offered whose label or key at the source holds \
                   `search`, 50 at most.",
    params(
        ("slug" = String, Path, description = "Slug of the portal"),
        ("fieldId" = Uuid, Path, description = "Id of the field"),
        crate::external_sources::SearchParams,
    ),
    responses(
        (status = 200, description = "The values", body = Vec<crate::external_sources::ValueView>),
        (status = 401, description = "`portal.sign_in_required`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`portal.access_denied`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal, or field of its forms fed by a source", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn portal_field_values(
    mut tx: PortalTx,
    ApiPath((slug, field)): ApiPath<(String, Uuid)>,
    ApiQuery(params): ApiQuery<crate::external_sources::SearchParams>,
) -> Result<ApiJson<Vec<crate::external_sources::ValueView>>, Problem> {
    let portal = open(&mut tx, &slug).await?;
    let config = Config::of(&mut tx, &portal).await?;
    let request_types = repo::list(&mut tx, portal.id).await?;
    let fields = config.fields();
    let empty = Labels::new();
    let is_asked = request_types.iter().any(|r| {
        effective(&r.items, config.type_info(r.issue_type_id), &fields, &empty)
            .is_ok_and(|form| form.iter().any(|e| e.field == FieldRef::Custom(field.as_u128())))
    });
    if !is_asked {
        return Err(Problem::new(ErrorCode::NotFound).with_detail("no such field on the forms"));
    }
    let source = crate::issues::source_of_field(&config.content, field)?;
    let values = crate::external_sources::found(&mut tx, source, params.search.as_deref()).await?;
    tx.commit().await?;
    Ok(ApiJson(values))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(value: serde_json::Value) -> RequestTypeBody {
        serde_json::from_value(value).expect("body")
    }

    #[test]
    fn each_field_is_a_builtin_or_a_configuration_field() {
        let id = Uuid::from_u128(7);
        let parsed = body(serde_json::json!({
            "nameTranslations": {"en": "Ask"}, "icon": "help", "issueTypeId": id,
            "fields": [
                {"builtin": "summary", "required": true},
                {"fieldId": id, "labelTranslations": {"fr": "Version"}},
                {"builtin": "description", "fieldId": id},
                {}
            ]
        }));
        let problem = parsed.items().unwrap_err();
        assert_eq!(problem.code, ErrorCode::ValidationFailed);
        assert_eq!(
            problem.errors,
            vec![
                FieldError::new("fields[2]", "builtin_or_field_id"),
                FieldError::new("fields[3]", "builtin_or_field_id"),
            ]
        );
        let ok = body(serde_json::json!({
            "nameTranslations": {"en": "Ask"}, "icon": "help", "issueTypeId": id,
            "fields": [{"builtin": "due_date"}, {"fieldId": id, "required": true}]
        }));
        let items = ok.items().expect("valid");
        assert_eq!(items[0].field, FieldRef::Builtin(Builtin::DueDate));
        assert_eq!(items[1].field, FieldRef::Custom(7));
        assert!(items[1].required && !items[0].required);
    }

    #[test]
    fn unknown_fields_and_builtins_are_refused() {
        let id = Uuid::from_u128(7);
        let unknown = serde_json::json!({
            "nameTranslations": {"en": "Ask"}, "icon": "help", "issueTypeId": id, "fields": [], "color": "red"
        });
        assert!(serde_json::from_value::<RequestTypeBody>(unknown).is_err());
        let builtin = serde_json::json!({
            "nameTranslations": {"en": "Ask"}, "icon": "help", "issueTypeId": id, "fields": [{"builtin": "assignee"}]
        });
        assert!(serde_json::from_value::<RequestTypeBody>(builtin).is_err());
    }

    #[test]
    fn builtins_map_both_ways() {
        for builtin in Builtin::ALL {
            assert_eq!(Builtin::from(BuiltinView::from(builtin)), builtin);
        }
    }

    #[test]
    fn conflicts_have_their_codes() {
        assert_eq!(
            conflict_problem(WriteConflict::TooMany).code,
            ErrorCode::RequestTypeLimit
        );
        let refused = conflict_problem(WriteConflict::IssueTypeNotAllowed);
        assert_eq!(refused.code, ErrorCode::ValidationFailed);
        assert_eq!(
            refused.errors,
            vec![FieldError::new("issueTypeId", "not_allowed")]
        );
    }
}
