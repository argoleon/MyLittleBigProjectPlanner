//! Rules of a workflow transition (specification §5, L04-US05 and
//! P02-US02): what must hold to take it, the fields it requires and its post-functions, as the API
//! speaks them; checked against the roles, groups and members of the
//! tenant and the fields of the draft. Plus what the rules editor picks
//! from: the roles, and the groups and members found by name.
//!
//! The transitions carry their rules (`WorkflowTransition.rules`); the
//! workflow list names what they refer to (`references`). Tickets apply
//! them from L05 on (domain::transitions::evaluate).

use std::collections::{BTreeMap, BTreeSet};

use domain::conditions::{Condition, Item, Mode, Operator, Person, PersonIs, Quantifier, Test};
use domain::fields::Value;
use domain::transitions::{AssignTo, FieldRef, PostFunction, References, Rules, validate_rules};
use domain::validation::{FieldError, Violations};
use domain::workflows::Category;
use infra::tickets::transition::named_by;
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::configs::{TAG, require_config_admin};
use crate::extract::{AcceptLanguage, ApiJson, ApiQuery};
use crate::grants::{CandidateParams, CandidateView, RoleRefView};
use crate::issue_links::RelationView;
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::roles::Language;
use crate::tenant::TenantTx;
use crate::workflows::CategoryView;
use axum::response::{IntoResponse, Response};

/// What a post-function does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PostFunctionKind)]
pub enum PostFunctionKind {
    /// Assign the ticket (`assignTo`).
    Assign,
    /// Give a field (`fieldId`) a value (`value`).
    SetField,
    /// Empty a field (`fieldId`).
    ClearField,
    /// Add a comment (`text`).
    AddComment,
}

/// Whom the Assign post-function assigns the ticket to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = AssignTarget)]
pub enum AssignTarget {
    /// Whoever takes the transition.
    CurrentUser,
    /// Whoever reported the ticket.
    Reporter,
    /// A member of the organization (`accountId`).
    Member,
    /// Nobody: unassigned.
    Nobody,
}

/// Whether all the conditions of a group must hold, or one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ConditionMode)]
pub enum ModeView {
    All,
    Any,
}

/// What a condition of a group is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ConditionKind)]
pub enum ConditionKindView {
    /// Another group (`group`).
    Group,
    /// Whoever takes the transition has one of the roles (`roleIds`) on the
    /// project.
    Roles,
    /// Or belongs to one of the groups (`groupIds`).
    Groups,
    /// The assignee of the ticket is `person`.
    Assignee,
    /// Its reporter is `person`.
    Reporter,
    /// The value of a field (`fieldId`) compares so (`operator`) with
    /// `value`.
    Field,
    /// The tickets under it: all, one or none (`quantifier`) in
    /// `statusCategories`.
    Subtasks,
    /// The tickets in this `relation` with it, likewise.
    Links,
}

/// Who the assignee or the reporter must be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ConditionPerson)]
pub enum PersonView {
    /// Whoever takes the transition.
    CurrentUser,
    /// Anyone else, or nobody.
    NotCurrentUser,
    /// A member of the organization (`accountId`).
    Member,
    /// Anyone: set.
    Somebody,
    /// Not set.
    Nobody,
}

/// How a field is compared. `equals` and `not_equals`: single values;
/// `contains` and `not_contains`: texts (whatever the case) and fields of
/// several values; the others: numbers, dates and date-times.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ConditionOperator)]
pub enum OperatorView {
    IsEmpty,
    IsNotEmpty,
    Equals,
    NotEquals,
    Contains,
    NotContains,
    LessThan,
    AtMost,
    GreaterThan,
    AtLeast,
}

/// How many of the related tickets must be in the categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ConditionQuantifier)]
pub enum QuantifierView {
    /// Every one; holds when there is none.
    All,
    /// At least one.
    Any,
    /// Not one.
    None,
}

/// A group of conditions; 50 at most in all, on 5 levels.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ConditionGroup)]
pub struct GroupBody {
    mode: ModeView,
    /// None at the top: nothing is asked. At least one in a group inside
    /// another.
    conditions: Vec<ConditionBody>,
}

/// A condition of a group; each kind takes its own properties.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = TransitionCondition)]
pub struct ConditionBody {
    kind: ConditionKindView,
    /// `group` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(no_recursion)]
    group: Option<GroupBody>,
    /// `roles` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    role_ids: Option<Vec<Uuid>>,
    /// `groups` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    group_ids: Option<Vec<Uuid>>,
    /// `assignee` and `reporter`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    person: Option<PersonView>,
    /// When `person` is `member`: their account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account_id: Option<Uuid>,
    /// `field` only: a field of the configuration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    field_id: Option<Uuid>,
    /// `field` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    operator: Option<OperatorView>,
    /// `field`, except with `is_empty` and `is_not_empty`: one value that
    /// fits the field, as on a ticket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<serde_json::Value>,
    /// `links` only: how the other tickets relate to this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relation: Option<RelationView>,
    /// `subtasks` and `links`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quantifier: Option<QuantifierView>,
    /// `subtasks` and `links`: at least one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status_categories: Option<Vec<CategoryView>>,
}

/// What must hold for a ticket to take a transition. Nothing when it is
/// all empty. Only roles and groups: whoever has one of the roles on the
/// project or belongs to one of the groups. Anything else is a `group`,
/// given instead of them.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = TransitionConditions)]
pub struct ConditionsBody {
    #[serde(default)]
    role_ids: Vec<Uuid>,
    #[serde(default)]
    group_ids: Vec<Uuid>,
    /// Absent when `roleIds` and `groupIds` say it all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    group: Option<GroupBody>,
}

fn uuids(ids: &[u128]) -> Vec<Uuid> {
    ids.iter().map(|id| Uuid::from_u128(*id)).collect()
}

fn numbers(ids: &[Uuid]) -> Vec<u128> {
    ids.iter().map(Uuid::as_u128).collect()
}

impl From<ModeView> for Mode {
    fn from(view: ModeView) -> Self {
        match view {
            ModeView::All => Self::All,
            ModeView::Any => Self::Any,
        }
    }
}

impl From<Mode> for ModeView {
    fn from(value: Mode) -> Self {
        match value {
            Mode::All => Self::All,
            Mode::Any => Self::Any,
        }
    }
}

impl From<QuantifierView> for Quantifier {
    fn from(view: QuantifierView) -> Self {
        match view {
            QuantifierView::All => Self::All,
            QuantifierView::Any => Self::Any,
            QuantifierView::None => Self::None,
        }
    }
}

impl From<Quantifier> for QuantifierView {
    fn from(value: Quantifier) -> Self {
        match value {
            Quantifier::All => Self::All,
            Quantifier::Any => Self::Any,
            Quantifier::None => Self::None,
        }
    }
}

impl From<OperatorView> for Operator {
    fn from(view: OperatorView) -> Self {
        match view {
            OperatorView::IsEmpty => Self::IsEmpty,
            OperatorView::IsNotEmpty => Self::IsNotEmpty,
            OperatorView::Equals => Self::Equals,
            OperatorView::NotEquals => Self::NotEquals,
            OperatorView::Contains => Self::Contains,
            OperatorView::NotContains => Self::NotContains,
            OperatorView::LessThan => Self::LessThan,
            OperatorView::AtMost => Self::AtMost,
            OperatorView::GreaterThan => Self::GreaterThan,
            OperatorView::AtLeast => Self::AtLeast,
        }
    }
}

impl From<Operator> for OperatorView {
    fn from(value: Operator) -> Self {
        match value {
            Operator::IsEmpty => Self::IsEmpty,
            Operator::IsNotEmpty => Self::IsNotEmpty,
            Operator::Equals => Self::Equals,
            Operator::NotEquals => Self::NotEquals,
            Operator::Contains => Self::Contains,
            Operator::NotContains => Self::NotContains,
            Operator::LessThan => Self::LessThan,
            Operator::AtMost => Self::AtMost,
            Operator::GreaterThan => Self::GreaterThan,
            Operator::AtLeast => Self::AtLeast,
        }
    }
}

impl ConditionsBody {
    fn of(condition: &Condition) -> Self {
        match condition.simple() {
            Some((roles, groups)) => Self {
                role_ids: uuids(roles),
                group_ids: uuids(groups),
                group: None,
            },
            None => Self {
                group: Some(GroupBody::of(condition)),
                ..Self::default()
            },
        }
    }

    /// The condition; the errors of what its kinds miss or should not have
    /// go to `v`.
    fn condition(&self, v: &mut Violations) -> Condition {
        match &self.group {
            None => Condition::of(numbers(&self.role_ids), numbers(&self.group_ids)),
            Some(group) => {
                if !self.role_ids.is_empty() || !self.group_ids.is_empty() {
                    v.add("rules.conditions.group", "not_applicable");
                }
                group.condition(v, "rules.conditions.group")
            }
        }
    }
}

impl GroupBody {
    fn of(condition: &Condition) -> Self {
        Self {
            mode: condition.mode.into(),
            conditions: condition.items.iter().map(ConditionBody::of).collect(),
        }
    }

    fn condition(&self, v: &mut Violations, path: &str) -> Condition {
        let mut items = Vec::new();
        for (i, body) in self.conditions.iter().enumerate() {
            let path = format!("{path}.conditions[{i}]");
            if let Some(group) = body
                .group
                .as_ref()
                .filter(|_| body.kind == ConditionKindView::Group)
            {
                items.push(Item::Group(group.condition(v, &format!("{path}.group"))));
                continue;
            }
            match body.test() {
                Ok(test) => items.push(Item::Test(test)),
                Err((property, code)) => v.add(format!("{path}.{property}"), code),
            }
        }
        Condition::new(self.mode.into(), items)
    }
}

impl ConditionBody {
    const fn empty(kind: ConditionKindView) -> Self {
        Self {
            kind,
            group: None,
            role_ids: None,
            group_ids: None,
            person: None,
            account_id: None,
            field_id: None,
            operator: None,
            value: None,
            relation: None,
            quantifier: None,
            status_categories: None,
        }
    }

    fn of(item: &Item) -> Self {
        let categories = |categories: &[Category]| {
            Some(
                categories
                    .iter()
                    .map(|c| CategoryView::of(c.as_str()))
                    .collect::<Vec<_>>(),
            )
        };
        match item {
            Item::Group(group) => Self {
                group: Some(GroupBody::of(group)),
                ..Self::empty(ConditionKindView::Group)
            },
            Item::Test(Test::Roles(roles)) => Self {
                role_ids: Some(uuids(roles)),
                ..Self::empty(ConditionKindView::Roles)
            },
            Item::Test(Test::Groups(groups)) => Self {
                group_ids: Some(uuids(groups)),
                ..Self::empty(ConditionKindView::Groups)
            },
            Item::Test(Test::Person { who, is }) => {
                let (person, account_id) = match is {
                    PersonIs::CurrentUser => (PersonView::CurrentUser, None),
                    PersonIs::NotCurrentUser => (PersonView::NotCurrentUser, None),
                    PersonIs::Member(member) => (PersonView::Member, Some(Uuid::from_u128(*member))),
                    PersonIs::Somebody => (PersonView::Somebody, None),
                    PersonIs::Nobody => (PersonView::Nobody, None),
                };
                Self {
                    person: Some(person),
                    account_id,
                    ..Self::empty(match who {
                        Person::Assignee => ConditionKindView::Assignee,
                        Person::Reporter => ConditionKindView::Reporter,
                    })
                }
            }
            Item::Test(Test::Field {
                field,
                operator,
                value,
            }) => Self {
                field_id: Some(Uuid::from_u128(*field)),
                operator: Some((*operator).into()),
                value: operator.takes_value().then(|| infra::fields::json_of(value)),
                ..Self::empty(ConditionKindView::Field)
            },
            Item::Test(Test::Subtasks {
                quantifier,
                categories: among,
            }) => Self {
                quantifier: Some((*quantifier).into()),
                status_categories: categories(among),
                ..Self::empty(ConditionKindView::Subtasks)
            },
            Item::Test(Test::Links {
                relation,
                quantifier,
                categories: among,
            }) => Self {
                relation: Some((*relation).into()),
                quantifier: Some((*quantifier).into()),
                status_categories: categories(among),
                ..Self::empty(ConditionKindView::Links)
            },
        }
    }

    /// The test, or the property it misses or should not have.
    fn test(&self) -> Result<Test, (&'static str, &'static str)> {
        use ConditionKindView as Kind;
        let kind = self.kind;
        let person = matches!(kind, Kind::Assignee | Kind::Reporter);
        let related = matches!(kind, Kind::Subtasks | Kind::Links);
        for (present, expected, name) in [
            (self.group.is_some(), kind == Kind::Group, "group"),
            (self.role_ids.is_some(), kind == Kind::Roles, "roleIds"),
            (self.group_ids.is_some(), kind == Kind::Groups, "groupIds"),
            (self.person.is_some(), person, "person"),
            (
                self.account_id.is_some(),
                person && self.person == Some(PersonView::Member),
                "accountId",
            ),
            (self.field_id.is_some(), kind == Kind::Field, "fieldId"),
            (self.operator.is_some(), kind == Kind::Field, "operator"),
            (self.value.is_some(), kind == Kind::Field, "value"),
            (self.relation.is_some(), kind == Kind::Links, "relation"),
            (self.quantifier.is_some(), related, "quantifier"),
            (self.status_categories.is_some(), related, "statusCategories"),
        ] {
            if present && !expected {
                return Err((name, "not_applicable"));
            }
        }
        let categories = || {
            self.status_categories
                .iter()
                .flatten()
                .map(|c| Category::from(*c))
                .collect::<Vec<_>>()
        };
        let quantifier = || {
            self.quantifier
                .map(Quantifier::from)
                .ok_or(("quantifier", "required"))
        };
        Ok(match kind {
            Kind::Group => return Err(("group", "required")),
            Kind::Roles => Test::Roles(numbers(self.role_ids.as_deref().unwrap_or_default())),
            Kind::Groups => Test::Groups(numbers(self.group_ids.as_deref().unwrap_or_default())),
            Kind::Assignee | Kind::Reporter => Test::Person {
                who: if kind == Kind::Assignee {
                    Person::Assignee
                } else {
                    Person::Reporter
                },
                is: match self.person.ok_or(("person", "required"))? {
                    PersonView::CurrentUser => PersonIs::CurrentUser,
                    PersonView::NotCurrentUser => PersonIs::NotCurrentUser,
                    PersonView::Member => {
                        PersonIs::Member(self.account_id.ok_or(("accountId", "required"))?.as_u128())
                    }
                    PersonView::Somebody => PersonIs::Somebody,
                    PersonView::Nobody => PersonIs::Nobody,
                },
            },
            Kind::Field => Test::Field {
                field: self.field_id.ok_or(("fieldId", "required"))?.as_u128(),
                operator: self.operator.ok_or(("operator", "required"))?.into(),
                value: match &self.value {
                    None => Value::Null,
                    Some(json) => infra::fields::value_of(json).ok_or(("value", "wrong_type"))?,
                },
            },
            Kind::Subtasks => Test::Subtasks {
                quantifier: quantifier()?,
                categories: categories(),
            },
            Kind::Links => Test::Links {
                relation: self.relation.ok_or(("relation", "required"))?.into(),
                quantifier: quantifier()?,
                categories: categories(),
            },
        })
    }
}

/// One post-function; each kind takes its own properties.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = TransitionPostFunction)]
pub struct PostFunctionBody {
    kind: PostFunctionKind,
    /// `assign` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    assign_to: Option<AssignTarget>,
    /// `assign` to a `member` only: their account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account_id: Option<Uuid>,
    /// `set_field` and `clear_field`: a field of the configuration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    field_id: Option<Uuid>,
    /// `set_field`: a value that fits the field, as on a ticket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<serde_json::Value>,
    /// `add_comment`: 2,000 characters at most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

/// The rules of a transition.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = TransitionRules)]
pub struct RulesBody {
    #[serde(default)]
    conditions: ConditionsBody,
    /// Fields of the configuration that must hold a value.
    #[serde(default)]
    validators: Vec<Uuid>,
    /// Run in their order, in the transaction of the transition.
    #[serde(default)]
    post_functions: Vec<PostFunctionBody>,
    /// A transition screen of the configuration, shown before the
    /// transition runs (L04-US06); `null`: none.
    #[serde(default)]
    screen_id: Option<Uuid>,
}

impl RulesBody {
    /// The rules as an admin reads them, with the transition screen.
    pub(crate) fn of(rules: &Rules, screen_id: Option<Uuid>) -> Self {
        Self {
            conditions: ConditionsBody::of(&rules.condition),
            validators: uuids(&rules.validators),
            post_functions: rules.post_functions.iter().map(post_function_body).collect(),
            screen_id,
        }
    }

    /// The rules, if each post-function has what its kind takes; the
    /// errors otherwise, under `rules.`.
    fn rules(&self) -> Result<Rules, Vec<FieldError>> {
        let mut v = Violations::new();
        let condition = self.conditions.condition(&mut v);
        let mut post_functions = Vec::new();
        for (i, body) in self.post_functions.iter().enumerate() {
            match post_function(body) {
                Ok(post) => post_functions.push(post),
                Err((property, code)) => v.add(format!("rules.postFunctions[{i}].{property}"), code),
            }
        }
        v.into_result().map(|()| Rules {
            condition,
            validators: numbers(&self.validators),
            post_functions,
        })
    }
}

fn post_function_body(post: &PostFunction) -> PostFunctionBody {
    let mut body = PostFunctionBody {
        kind: PostFunctionKind::Assign,
        assign_to: None,
        account_id: None,
        field_id: None,
        value: None,
        text: None,
    };
    match post {
        PostFunction::Assign(to) => {
            body.assign_to = Some(match to {
                AssignTo::CurrentUser => AssignTarget::CurrentUser,
                AssignTo::Reporter => AssignTarget::Reporter,
                AssignTo::Member(member) => {
                    body.account_id = Some(Uuid::from_u128(*member));
                    AssignTarget::Member
                }
                AssignTo::Nobody => AssignTarget::Nobody,
            });
        }
        PostFunction::SetField { field, value } => {
            body.kind = PostFunctionKind::SetField;
            body.field_id = Some(Uuid::from_u128(*field));
            body.value = Some(infra::fields::json_of(value));
        }
        PostFunction::ClearField { field } => {
            body.kind = PostFunctionKind::ClearField;
            body.field_id = Some(Uuid::from_u128(*field));
        }
        PostFunction::AddComment { text } => {
            body.kind = PostFunctionKind::AddComment;
            body.text = Some(text.clone());
        }
    }
    body
}

/// The post-function, or the property it misses or should not have.
fn post_function(body: &PostFunctionBody) -> Result<PostFunction, (&'static str, &'static str)> {
    let unexpected = |present: bool, name: &'static str| {
        if present {
            Err((name, "not_applicable"))
        } else {
            Ok(())
        }
    };
    let required = |id: Option<Uuid>, name: &'static str| id.map(|id| id.as_u128()).ok_or((name, "required"));
    let kind = body.kind;
    unexpected(
        kind != PostFunctionKind::Assign && body.assign_to.is_some(),
        "assignTo",
    )?;
    unexpected(
        body.assign_to != Some(AssignTarget::Member) && body.account_id.is_some(),
        "accountId",
    )?;
    unexpected(
        !matches!(kind, PostFunctionKind::SetField | PostFunctionKind::ClearField) && body.field_id.is_some(),
        "fieldId",
    )?;
    unexpected(
        kind != PostFunctionKind::SetField && body.value.is_some(),
        "value",
    )?;
    unexpected(
        kind != PostFunctionKind::AddComment && body.text.is_some(),
        "text",
    )?;
    Ok(match kind {
        PostFunctionKind::Assign => {
            PostFunction::Assign(match body.assign_to.ok_or(("assignTo", "required"))? {
                AssignTarget::CurrentUser => AssignTo::CurrentUser,
                AssignTarget::Reporter => AssignTo::Reporter,
                AssignTarget::Member => AssignTo::Member(required(body.account_id, "accountId")?),
                AssignTarget::Nobody => AssignTo::Nobody,
            })
        }
        PostFunctionKind::SetField => PostFunction::SetField {
            field: required(body.field_id, "fieldId")?,
            value: match &body.value {
                None => Value::Null,
                Some(json) => infra::fields::value_of(json).ok_or(("value", "wrong_type"))?,
            },
        },
        PostFunctionKind::ClearField => PostFunction::ClearField {
            field: required(body.field_id, "fieldId")?,
        },
        PostFunctionKind::AddComment => PostFunction::AddComment {
            text: body.text.clone().unwrap_or_default(),
        },
    })
}

/// The rules of `body`, checked against the roles, groups and members of
/// the tenant and the fields of `version`.
/// The rules of `body` and its transition screen, checked: the screen must
/// be a transition screen of `version`.
pub(crate) async fn checked(
    tx: &mut TenantTx,
    version: Uuid,
    body: &RulesBody,
) -> Result<(Rules, Option<Uuid>), Problem> {
    let rules = body.rules().map_err(Problem::validation)?;
    let fields = infra::fields::list(tx, version).await?;
    let named = named_by(&rules.condition, &fields);
    let mut members = named.members;
    members.extend(rules.post_functions.iter().filter_map(|p| match p {
        PostFunction::Assign(AssignTo::Member(member)) => Some(Uuid::from_u128(*member)),
        _ => None,
    }));
    let found = |items: Vec<Uuid>| {
        items
            .into_iter()
            .map(|id| id.as_u128())
            .collect::<BTreeSet<u128>>()
    };
    let roles = found(
        infra::rule_references::roles(tx, &named.roles)
            .await?
            .into_iter()
            .map(|(id, _)| id)
            .collect(),
    );
    let groups = found(
        infra::rule_references::groups(tx, &named.groups)
            .await?
            .into_iter()
            .map(|(id, _)| id)
            .collect(),
    );
    let members = found(
        infra::rule_references::members(tx, &members)
            .await?
            .into_iter()
            .map(|(id, _)| id)
            .collect(),
    );
    let refs = References {
        roles,
        groups,
        members,
        fields: fields
            .iter()
            .map(|f| {
                (
                    f.item_id.as_u128(),
                    FieldRef {
                        kind: f.kind,
                        options: &f.options,
                    },
                )
            })
            .collect(),
    };
    let mut errors: Vec<FieldError> = validate_rules(&rules, &refs)
        .err()
        .unwrap_or_default()
        .into_iter()
        .map(|e| FieldError::new(format!("rules.{}", e.field), e.code))
        .collect();
    if let Some(screen) = body.screen_id {
        let found = infra::screens::find(tx, version, screen).await?;
        if !found.is_some_and(|s| s.kind == domain::screens::Kind::Transition) {
            errors.push(FieldError::new("rules.screenId", "not_found"));
        }
    }
    if !errors.is_empty() {
        return Err(Problem::validation(errors));
    }
    Ok((rules, body.screen_id))
}

/// A group or a member the rules name.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NamedRef)]
pub struct NamedRefView {
    id: Uuid,
    name: String,
}

/// What the rules of the transitions name, with their names: a role, a
/// group or a member missing here was deleted since, and matches nobody.
#[derive(Debug, Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TransitionRuleReferences)]
pub struct ReferencesView {
    roles: Vec<RoleRefView>,
    groups: Vec<NamedRefView>,
    /// By account.
    members: Vec<NamedRefView>,
}

/// The roles, groups and members `rules` name, with their names.
pub(crate) async fn references<'a>(
    tx: &mut TenantTx,
    language: &Language,
    fields: &[infra::fields::Field],
    rules: impl Iterator<Item = &'a Rules>,
) -> Result<ReferencesView, Problem> {
    let mut roles = BTreeSet::new();
    let mut groups = BTreeSet::new();
    let mut members = BTreeSet::new();
    for rules in rules {
        let named = named_by(&rules.condition, fields);
        roles.extend(named.roles);
        groups.extend(named.groups);
        members.extend(named.members);
        members.extend(rules.post_functions.iter().filter_map(|p| match p {
            PostFunction::Assign(AssignTo::Member(member)) => Some(Uuid::from_u128(*member)),
            _ => None,
        }));
    }
    named_references(tx, language, roles, groups, members).await
}

/// The roles, groups and members of the tenant among these, with their
/// names: one deleted since is left out.
pub(crate) async fn named_references(
    tx: &mut TenantTx,
    language: &Language,
    roles: BTreeSet<Uuid>,
    groups: BTreeSet<Uuid>,
    members: BTreeSet<Uuid>,
) -> Result<ReferencesView, Problem> {
    let list = |set: BTreeSet<Uuid>| set.into_iter().collect::<Vec<_>>();
    let named = |items: Vec<(Uuid, String)>| {
        items
            .into_iter()
            .map(|(id, name)| NamedRefView { id, name })
            .collect()
    };
    Ok(ReferencesView {
        roles: infra::rule_references::roles(tx, &list(roles))
            .await?
            .into_iter()
            .map(|(id, labels)| role_view(language, id, labels))
            .collect(),
        groups: named(infra::rule_references::groups(tx, &list(groups)).await?),
        members: named(infra::rule_references::members(tx, &list(members)).await?),
    })
}

fn role_view(language: &Language, id: Uuid, labels: BTreeMap<String, String>) -> RoleRefView {
    RoleRefView {
        id,
        label: language.label(&labels),
        label_translations: labels,
    }
}

/// Roles offered at most to the rules editor.
const MAX_ROLES: usize = 200;

/// `GET /api/v1/project-configs/transition-roles`.
#[utoipa::path(
    get,
    path = "/project-configs/transition-roles",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "listTransitionRoles",
    summary = "List the roles a transition can be restricted to",
    description = "Tenant admins and configuration admins. Every role of the tenant, from the \
                   oldest.",
    params(("Accept-Language" = Option<String>, Header, description = "Language of the labels")),
    responses(
        (status = 200, description = "The roles", body = Vec<RoleRefView>),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn roles(mut tx: TenantTx, accept: AcceptLanguage) -> Result<Response, Problem> {
    require_config_admin(&tx)?;
    let roles = infra::roles::list(&mut tx, None, MAX_ROLES).await?.items;
    let language = Language::of(&tx, &accept);
    tx.commit().await?;
    let views: Vec<RoleRefView> = roles
        .into_iter()
        .map(|role| role_view(&language, role.id, role.label_translations))
        .collect();
    let mut response = ApiJson(views).into_response();
    language.headers(&mut response);
    Ok(response)
}

/// `GET /api/v1/project-configs/transition-candidates`.
#[utoipa::path(
    get,
    path = "/project-configs/transition-candidates",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "listTransitionCandidates",
    summary = "Search the groups and members transition rules can name",
    description = "Tenant admins and configuration admins. The groups, then the active members of \
                   the tenant, whose name (or email) holds `search`, each by name: a condition \
                   names groups, the Assign post-function a member.",
    params(CandidateParams),
    responses(
        (status = 200, description = "The candidates", body = Vec<CandidateView>),
        (status = 400, description = "Invalid `limit`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn candidates(
    mut tx: TenantTx,
    ApiQuery(params): ApiQuery<CandidateParams>,
) -> Result<ApiJson<Vec<CandidateView>>, Problem> {
    require_config_admin(&tx)?;
    let limit = params.limit.unwrap_or(10);
    if !(1..=50).contains(&limit) {
        return Err(Problem::new(ErrorCode::InvalidQuery).with_detail("limit: 1 to 50"));
    }
    let search = params.search.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let found = infra::grants::candidates(&mut tx, search, limit).await?;
    tx.commit().await?;
    Ok(ApiJson(found.into_iter().map(CandidateView::from).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(json: serde_json::Value) -> PostFunctionBody {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn each_post_function_takes_its_own_properties() {
        let member = Uuid::from_u128(7);
        let field = Uuid::from_u128(8);
        for (json, expected) in [
            (
                serde_json::json!({"kind": "assign", "assignTo": "current_user"}),
                PostFunction::Assign(AssignTo::CurrentUser),
            ),
            (
                serde_json::json!({"kind": "assign", "assignTo": "member", "accountId": member}),
                PostFunction::Assign(AssignTo::Member(7)),
            ),
            (
                serde_json::json!({"kind": "set_field", "fieldId": field, "value": [1.5]}),
                PostFunction::SetField {
                    field: 8,
                    value: Value::List(vec![Value::Number(1.5)]),
                },
            ),
            (
                serde_json::json!({"kind": "clear_field", "fieldId": field}),
                PostFunction::ClearField { field: 8 },
            ),
            (
                serde_json::json!({"kind": "add_comment", "text": "Started"}),
                PostFunction::AddComment {
                    text: "Started".into(),
                },
            ),
        ] {
            let body = body(json);
            let post = post_function(&body).unwrap();
            assert_eq!(post, expected);
            // And back, as an admin reads it.
            assert_eq!(
                serde_json::to_value(post_function_body(&post)).unwrap(),
                serde_json::to_value(&body).unwrap()
            );
        }
    }

    #[test]
    fn a_post_function_names_what_it_misses_or_should_not_have() {
        for (json, expected) in [
            (serde_json::json!({"kind": "assign"}), ("assignTo", "required")),
            (
                serde_json::json!({"kind": "assign", "assignTo": "member"}),
                ("accountId", "required"),
            ),
            (
                serde_json::json!({"kind": "assign", "assignTo": "nobody", "accountId": Uuid::from_u128(1)}),
                ("accountId", "not_applicable"),
            ),
            (
                serde_json::json!({"kind": "set_field", "value": 1}),
                ("fieldId", "required"),
            ),
            (
                serde_json::json!({"kind": "set_field", "fieldId": Uuid::from_u128(1), "value": {"a": 1}}),
                ("value", "wrong_type"),
            ),
            (
                serde_json::json!({"kind": "clear_field", "fieldId": Uuid::from_u128(1), "value": 1}),
                ("value", "not_applicable"),
            ),
            (
                serde_json::json!({"kind": "add_comment", "assignTo": "nobody"}),
                ("assignTo", "not_applicable"),
            ),
        ] {
            assert_eq!(
                post_function(&body(json.clone())).unwrap_err(),
                expected,
                "{json}"
            );
        }
        // Missing text is the domain's: an empty comment is `required` there.
        assert_eq!(
            post_function(&body(serde_json::json!({"kind": "add_comment"}))).unwrap(),
            PostFunction::AddComment { text: String::new() }
        );
        let rules: RulesBody = serde_json::from_value(serde_json::json!({
            "postFunctions": [{"kind": "assign", "assignTo": "nobody"}, {"kind": "clear_field"}]
        }))
        .unwrap();
        assert_eq!(
            rules.rules().unwrap_err(),
            [FieldError::new("rules.postFunctions[1].fieldId", "required")]
        );
    }
}
