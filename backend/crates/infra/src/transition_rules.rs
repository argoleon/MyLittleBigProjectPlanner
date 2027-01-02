//! The rules of a workflow transition as `workflow_transition.rules`
//! stores them (L04-US05): the JSON the API speaks, read into and written
//! from `domain::transitions::Rules`.

use domain::conditions::{Condition, Item, Mode, Operator, Person, PersonIs, Quantifier, Test};
use domain::fields::Value;
use domain::links::Relation;
use domain::transitions::{AssignTo, PostFunction, Rules};
use domain::workflows::Category;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::fields::{json_of, value_of};

/// The stored rules; an empty object is a transition without rules.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RulesDoc {
    #[serde(default)]
    conditions: ConditionsDoc,
    #[serde(default)]
    validators: Vec<Uuid>,
    #[serde(default)]
    post_functions: Vec<PostFunctionDoc>,
}

/// The condition: roles and groups, one of which is enough, or a group of
/// tests when it asks more than that (P02-US02).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConditionsDoc {
    #[serde(default)]
    role_ids: Vec<Uuid>,
    #[serde(default)]
    group_ids: Vec<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    group: Option<GroupDoc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GroupDoc {
    mode: String,
    conditions: Vec<ItemDoc>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemDoc {
    kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    group: Option<GroupDoc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    role_ids: Option<Vec<Uuid>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    group_ids: Option<Vec<Uuid>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    person: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    field_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    operator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quantifier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status_categories: Option<Vec<String>>,
}

fn uuids(ids: &[u128]) -> Vec<Uuid> {
    ids.iter().map(|id| Uuid::from_u128(*id)).collect()
}

fn numbers(ids: &[Uuid]) -> Vec<u128> {
    ids.iter().map(Uuid::as_u128).collect()
}

impl From<&Condition> for ConditionsDoc {
    fn from(condition: &Condition) -> Self {
        match condition.simple() {
            Some((roles, groups)) => Self {
                role_ids: uuids(roles),
                group_ids: uuids(groups),
                group: None,
            },
            None => Self {
                group: Some(GroupDoc::from(condition)),
                ..Self::default()
            },
        }
    }
}

impl From<&ConditionsDoc> for Condition {
    fn from(doc: &ConditionsDoc) -> Self {
        match &doc.group {
            Some(group) => group.condition(),
            None => Self::of(numbers(&doc.role_ids), numbers(&doc.group_ids)),
        }
    }
}

impl From<&Condition> for GroupDoc {
    fn from(condition: &Condition) -> Self {
        Self {
            mode: condition.mode.as_str().to_owned(),
            conditions: condition.items.iter().map(ItemDoc::from).collect(),
        }
    }
}

impl GroupDoc {
    /// The condition. A test that is not understood holds for nobody: it
    /// never opens a transition.
    fn condition(&self) -> Condition {
        Condition::new(
            Mode::parse(&self.mode).unwrap_or_default(),
            self.conditions
                .iter()
                .map(|item| item.item().unwrap_or(Item::Test(Test::Roles(Vec::new()))))
                .collect(),
        )
    }
}

impl From<&Item> for ItemDoc {
    fn from(item: &Item) -> Self {
        let of = |kind: &str| Self {
            kind: kind.to_owned(),
            ..Self::default()
        };
        let categories = |categories: &[Category]| {
            Some(
                categories
                    .iter()
                    .map(|c| c.as_str().to_owned())
                    .collect::<Vec<_>>(),
            )
        };
        match item {
            Item::Group(group) => Self {
                group: Some(GroupDoc::from(group)),
                ..of("group")
            },
            Item::Test(Test::Roles(roles)) => Self {
                role_ids: Some(uuids(roles)),
                ..of("roles")
            },
            Item::Test(Test::Groups(groups)) => Self {
                group_ids: Some(uuids(groups)),
                ..of("groups")
            },
            Item::Test(Test::Person { who, is }) => {
                let (person, account) = match is {
                    PersonIs::CurrentUser => ("current_user", None),
                    PersonIs::NotCurrentUser => ("not_current_user", None),
                    PersonIs::Member(member) => ("member", Some(Uuid::from_u128(*member))),
                    PersonIs::Somebody => ("somebody", None),
                    PersonIs::Nobody => ("nobody", None),
                };
                Self {
                    person: Some(person.to_owned()),
                    account_id: account,
                    ..of(match who {
                        Person::Assignee => "assignee",
                        Person::Reporter => "reporter",
                    })
                }
            }
            Item::Test(Test::Field {
                field,
                operator,
                value,
            }) => Self {
                field_id: Some(Uuid::from_u128(*field)),
                operator: Some(operator.as_str().to_owned()),
                value: operator.takes_value().then(|| json_of(value)),
                ..of("field")
            },
            Item::Test(Test::Subtasks {
                quantifier,
                categories: among,
            }) => Self {
                quantifier: Some(quantifier.as_str().to_owned()),
                status_categories: categories(among),
                ..of("subtasks")
            },
            Item::Test(Test::Links {
                relation,
                quantifier,
                categories: among,
            }) => Self {
                relation: Some(relation.as_str().to_owned()),
                quantifier: Some(quantifier.as_str().to_owned()),
                status_categories: categories(among),
                ..of("links")
            },
        }
    }
}

impl ItemDoc {
    /// What it stores; none if it is not understood.
    fn item(&self) -> Option<Item> {
        let quantifier = || self.quantifier.as_deref().and_then(Quantifier::parse);
        let categories = || {
            self.status_categories
                .iter()
                .flatten()
                .map(|c| Category::parse(c))
                .collect::<Option<Vec<_>>>()
        };
        Some(Item::Test(match self.kind.as_str() {
            "group" => return Some(Item::Group(self.group.as_ref()?.condition())),
            "roles" => Test::Roles(numbers(self.role_ids.as_ref()?)),
            "groups" => Test::Groups(numbers(self.group_ids.as_ref()?)),
            kind @ ("assignee" | "reporter") => Test::Person {
                who: if kind == "assignee" {
                    Person::Assignee
                } else {
                    Person::Reporter
                },
                is: match self.person.as_deref()? {
                    "current_user" => PersonIs::CurrentUser,
                    "not_current_user" => PersonIs::NotCurrentUser,
                    "member" => PersonIs::Member(self.account_id?.as_u128()),
                    "somebody" => PersonIs::Somebody,
                    "nobody" => PersonIs::Nobody,
                    _ => return None,
                },
            },
            "field" => Test::Field {
                field: self.field_id?.as_u128(),
                operator: Operator::parse(self.operator.as_deref()?)?,
                value: match &self.value {
                    Some(value) => value_of(value)?,
                    None => Value::Null,
                },
            },
            "subtasks" => Test::Subtasks {
                quantifier: quantifier()?,
                categories: categories()?,
            },
            "links" => Test::Links {
                relation: Relation::parse(self.relation.as_deref()?)?,
                quantifier: quantifier()?,
                categories: categories()?,
            },
            _ => return None,
        }))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PostFunctionDoc {
    kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    assign_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    field_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

impl PostFunctionDoc {
    fn of(kind: &str) -> Self {
        Self {
            kind: kind.to_owned(),
            assign_to: None,
            account_id: None,
            field_id: None,
            value: None,
            text: None,
        }
    }

    /// The post-function; none if the stored one is not understood.
    fn post_function(&self) -> Option<PostFunction> {
        let field = self.field_id.map(|f| f.as_u128());
        match self.kind.as_str() {
            "assign" => Some(PostFunction::Assign(match self.assign_to.as_deref()? {
                "current_user" => AssignTo::CurrentUser,
                "reporter" => AssignTo::Reporter,
                "member" => AssignTo::Member(self.account_id?.as_u128()),
                "nobody" => AssignTo::Nobody,
                _ => return None,
            })),
            "set_field" => Some(PostFunction::SetField {
                field: field?,
                value: value_of(self.value.as_ref()?)?,
            }),
            "clear_field" => Some(PostFunction::ClearField { field: field? }),
            "add_comment" => Some(PostFunction::AddComment {
                text: self.text.clone()?,
            }),
            _ => None,
        }
    }
}

impl From<&PostFunction> for PostFunctionDoc {
    fn from(post: &PostFunction) -> Self {
        match post {
            PostFunction::Assign(to) => {
                let (assign_to, account) = match to {
                    AssignTo::CurrentUser => ("current_user", None),
                    AssignTo::Reporter => ("reporter", None),
                    AssignTo::Member(member) => ("member", Some(Uuid::from_u128(*member))),
                    AssignTo::Nobody => ("nobody", None),
                };
                Self {
                    assign_to: Some(assign_to.to_owned()),
                    account_id: account,
                    ..Self::of("assign")
                }
            }
            PostFunction::SetField { field, value } => Self {
                field_id: Some(Uuid::from_u128(*field)),
                value: Some(json_of(value)),
                ..Self::of("set_field")
            },
            PostFunction::ClearField { field } => Self {
                field_id: Some(Uuid::from_u128(*field)),
                ..Self::of("clear_field")
            },
            PostFunction::AddComment { text } => Self {
                text: Some(text.trim().to_owned()),
                ..Self::of("add_comment")
            },
        }
    }
}

impl From<&Rules> for RulesDoc {
    fn from(rules: &Rules) -> Self {
        Self {
            conditions: ConditionsDoc::from(&rules.condition),
            validators: uuids(&rules.validators),
            post_functions: rules.post_functions.iter().map(PostFunctionDoc::from).collect(),
        }
    }
}

impl From<&RulesDoc> for Rules {
    fn from(doc: &RulesDoc) -> Self {
        Self {
            condition: Condition::from(&doc.conditions),
            validators: numbers(&doc.validators),
            post_functions: doc
                .post_functions
                .iter()
                .filter_map(PostFunctionDoc::post_function)
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_round_trip_through_their_stored_form() {
        let rules = Rules {
            condition: Condition::of(vec![1], vec![2]),
            validators: vec![3],
            post_functions: vec![
                PostFunction::Assign(AssignTo::CurrentUser),
                PostFunction::Assign(AssignTo::Member(4)),
                PostFunction::SetField {
                    field: 3,
                    value: Value::List(vec![Value::Text("a".into()), Value::Number(2.5)]),
                },
                PostFunction::ClearField { field: 3 },
                PostFunction::AddComment {
                    text: " Started ".into(),
                },
            ],
        };
        let json = serde_json::to_value(RulesDoc::from(&rules)).unwrap();
        assert_eq!(
            json["postFunctions"][0],
            serde_json::json!({"kind": "assign", "assignTo": "current_user"})
        );
        assert_eq!(json["conditions"]["roleIds"][0], Uuid::from_u128(1).to_string());
        let back = Rules::from(&serde_json::from_value::<RulesDoc>(json).unwrap());
        assert_eq!(
            back.post_functions[4],
            PostFunction::AddComment {
                text: "Started".into()
            }
        );
        assert_eq!(back.post_functions[..4], rules.post_functions[..4]);
        assert_eq!(back.condition, rules.condition);
        // A transition without rules.
        let empty: RulesDoc = serde_json::from_str("{}").unwrap();
        assert_eq!(Rules::from(&empty), Rules::default());
    }

    #[test]
    fn conditions_round_trip_and_never_open_what_they_do_not_understand() {
        let all = [Category::Done, Category::InProgress].to_vec();
        let condition = Condition::new(
            Mode::All,
            vec![
                Item::Test(Test::Roles(vec![1])),
                Item::Group(Condition::new(
                    Mode::Any,
                    vec![
                        Item::Test(Test::Groups(vec![2])),
                        Item::Test(Test::Person {
                            who: Person::Assignee,
                            is: PersonIs::Member(4),
                        }),
                        Item::Test(Test::Person {
                            who: Person::Reporter,
                            is: PersonIs::NotCurrentUser,
                        }),
                    ],
                )),
                Item::Test(Test::Field {
                    field: 3,
                    operator: Operator::AtLeast,
                    value: Value::Number(2.5),
                }),
                Item::Test(Test::Field {
                    field: 3,
                    operator: Operator::IsNotEmpty,
                    value: Value::Null,
                }),
                Item::Test(Test::Subtasks {
                    quantifier: Quantifier::All,
                    categories: all.clone(),
                }),
                Item::Test(Test::Links {
                    relation: Relation::BlockedBy,
                    quantifier: Quantifier::None,
                    categories: all,
                }),
            ],
        );
        let rules = Rules {
            condition: condition.clone(),
            ..Rules::default()
        };
        let json = serde_json::to_value(RulesDoc::from(&rules)).unwrap();
        assert_eq!(
            json["conditions"]["group"]["conditions"][3],
            serde_json::json!({"kind": "field", "fieldId": Uuid::from_u128(3), "operator": "is_not_empty"})
        );
        let back = Rules::from(&serde_json::from_value::<RulesDoc>(json).unwrap());
        assert_eq!(back.condition, condition);

        // What L04 stored reads as before.
        let before: RulesDoc = serde_json::from_value(serde_json::json!({
            "conditions": {"roleIds": [Uuid::from_u128(1)], "groupIds": [Uuid::from_u128(2)]}
        }))
        .unwrap();
        assert_eq!(Rules::from(&before).condition, Condition::of(vec![1], vec![2]));

        let unknown: RulesDoc = serde_json::from_value(serde_json::json!({
            "conditions": {"group": {"mode": "all", "conditions": [{"kind": "moon", "phase": "full"}]}}
        }))
        .unwrap();
        let unknown = Rules::from(&unknown).condition;
        assert!(
            unknown
                .unmet(
                    &domain::transitions::Ticket::default(),
                    &domain::transitions::Actor::default()
                )
                .is_some()
        );
    }
}
