//! What a condition asks, in words (P02-US02): a refused transition names
//! what is not met, to the member in their language and to integrations.
//!
//! The texts are statements that would make the condition hold ("the field
//! “Cost” holds a value"), one per item of an "all" group; an "any" group
//! is one statement.

use std::collections::BTreeMap;

use crate::conditions::{Condition, Item, Mode, Operator, Person, PersonIs, Quantifier, Test};
use crate::fields::{Kind, Options, Value, parse_uuid};
use crate::i18n::resolve;
use crate::links::Relation;
use crate::workflows::Category;

type Labels = BTreeMap<String, String>;

/// A field a condition names.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldName<'a> {
    pub labels: &'a Labels,
    pub kind: Kind,
    pub options: &'a Options,
}

/// The names of what conditions refer to; what is missing was deleted.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Names<'a> {
    pub roles: BTreeMap<u128, Labels>,
    pub groups: BTreeMap<u128, String>,
    pub members: BTreeMap<u128, String>,
    pub fields: BTreeMap<u128, FieldName<'a>>,
}

/// What `condition` asks: one text per thing that must hold, in French or
/// else in English.
pub fn describe(condition: &Condition, names: &Names<'_>, french: bool) -> Vec<String> {
    let words = Words { names, french };
    match condition.mode {
        Mode::All => condition.items.iter().filter_map(|i| words.item(i)).collect(),
        Mode::Any => words.group(condition).into_iter().collect(),
    }
}

struct Words<'a> {
    names: &'a Names<'a>,
    french: bool,
}

impl Words<'_> {
    fn pick(&self, french: &'static str, english: &'static str) -> &'static str {
        if self.french { french } else { english }
    }

    fn quoted(&self, name: &str) -> String {
        if self.french {
            format!("« {name} »")
        } else {
            format!("“{name}”")
        }
    }

    fn deleted(&self) -> String {
        self.pick("(supprimé)", "(deleted)").to_owned()
    }

    fn label(&self, labels: Option<&Labels>) -> String {
        labels
            .and_then(|l| resolve(l, self.pick("fr", "en"), self.pick("en", "fr")))
            .map_or_else(|| self.deleted(), |l| self.quoted(l))
    }

    fn name(&self, name: Option<&String>) -> String {
        name.map_or_else(|| self.deleted(), |n| self.quoted(n))
    }

    fn or(&self, parts: &[String]) -> String {
        parts.join(self.pick(" ou ", " or "))
    }

    fn item(&self, item: &Item) -> Option<String> {
        match item {
            Item::Test(test) => Some(self.test(test)),
            Item::Group(group) => self.group(group),
        }
    }

    /// A group inside another: in brackets when it has several parts.
    fn group(&self, group: &Condition) -> Option<String> {
        let parts: Vec<String> = group
            .items
            .iter()
            .filter_map(|item| {
                let text = self.item(item)?;
                let several = matches!(item, Item::Group(inner) if inner.items.len() > 1);
                Some(if several { format!("({text})") } else { text })
            })
            .collect();
        if parts.is_empty() {
            return None;
        }
        Some(match group.mode {
            Mode::All => parts.join(self.pick(" et ", " and ")),
            Mode::Any => parts.join(self.pick(", ou ", ", or ")),
        })
    }

    fn test(&self, test: &Test) -> String {
        match test {
            Test::Roles(roles) => {
                let names: Vec<String> = roles
                    .iter()
                    .map(|r| self.label(self.names.roles.get(r)))
                    .collect();
                format!(
                    "{} {}",
                    self.pick("vous avez le rôle", "you have the role"),
                    self.or(&names)
                )
            }
            Test::Groups(groups) => {
                let names: Vec<String> = groups
                    .iter()
                    .map(|g| self.name(self.names.groups.get(g)))
                    .collect();
                format!(
                    "{} {}",
                    self.pick("vous êtes membre du groupe", "you are in the group"),
                    self.or(&names)
                )
            }
            Test::Person { who, is } => self.person(*who, *is),
            Test::Field {
                field,
                operator,
                value,
            } => self.field(*field, *operator, value),
            Test::Subtasks {
                quantifier,
                categories,
            } => self.related(
                *quantifier,
                self.pick("sous-tâche", "sub-task"),
                true,
                "",
                categories,
            ),
            Test::Links {
                relation,
                quantifier,
                categories,
            } => {
                let how = format!(" {}", self.relation(*relation));
                self.related(*quantifier, "ticket", false, &how, categories)
            }
        }
    }

    fn person(&self, who: Person, is: PersonIs) -> String {
        let text = match (who, is) {
            (Person::Assignee, PersonIs::CurrentUser) => {
                self.pick("le ticket vous est assigné", "the ticket is assigned to you")
            }
            (Person::Assignee, PersonIs::NotCurrentUser) => self.pick(
                "le ticket ne vous est pas assigné",
                "the ticket is not assigned to you",
            ),
            (Person::Assignee, PersonIs::Somebody) => {
                self.pick("le ticket est assigné", "the ticket is assigned")
            }
            (Person::Assignee, PersonIs::Nobody) => {
                self.pick("le ticket n'est pas assigné", "the ticket is not assigned")
            }
            (Person::Reporter, PersonIs::CurrentUser) => self.pick(
                "vous êtes le rapporteur du ticket",
                "you are the reporter of the ticket",
            ),
            (Person::Reporter, PersonIs::NotCurrentUser) => self.pick(
                "vous n'êtes pas le rapporteur du ticket",
                "you are not the reporter of the ticket",
            ),
            (Person::Reporter, PersonIs::Somebody) => {
                self.pick("le ticket a un rapporteur", "the ticket has a reporter")
            }
            (Person::Reporter, PersonIs::Nobody) => {
                self.pick("le ticket n'a pas de rapporteur", "the ticket has no reporter")
            }
            (who, PersonIs::Member(member)) => {
                let name = self.name(self.names.members.get(&member));
                return match who {
                    Person::Assignee => format!(
                        "{} {name}",
                        self.pick("le ticket est assigné à", "the ticket is assigned to")
                    ),
                    Person::Reporter => format!(
                        "{} {name}",
                        self.pick("le rapporteur du ticket est", "the reporter of the ticket is")
                    ),
                };
            }
        };
        text.to_owned()
    }

    fn field(&self, id: u128, operator: Operator, value: &Value) -> String {
        let field = self.names.fields.get(&id);
        let label = self.label(field.map(|f| f.labels));
        let subject = format!("{} {label}", self.pick("le champ", "the field"));
        if let Value::Bool(wanted) = value {
            let ticked = *wanted == (operator == Operator::Equals);
            return format!(
                "{subject} {}",
                if ticked {
                    self.pick("est coché", "is ticked")
                } else {
                    self.pick("n'est pas coché", "is not ticked")
                }
            );
        }
        let in_time = field.is_some_and(|f| matches!(f.kind, Kind::Date | Kind::DateTime));
        let verb = match (operator, in_time) {
            (Operator::IsEmpty, _) => self.pick("est vide", "is empty"),
            (Operator::IsNotEmpty, _) => self.pick("est rempli", "holds a value"),
            (Operator::Equals, _) => self.pick("vaut", "is"),
            (Operator::NotEquals, _) => self.pick("ne vaut pas", "is not"),
            (Operator::Contains, _) => self.pick("contient", "contains"),
            (Operator::NotContains, _) => self.pick("ne contient pas", "does not contain"),
            (Operator::LessThan, false) => self.pick("est inférieur à", "is less than"),
            (Operator::AtMost, false) => self.pick("est au plus", "is at most"),
            (Operator::GreaterThan, false) => self.pick("est supérieur à", "is more than"),
            (Operator::AtLeast, false) => self.pick("est au moins", "is at least"),
            (Operator::LessThan, true) => self.pick("est avant le", "is before"),
            (Operator::AtMost, true) => self.pick("est au plus tard le", "is on or before"),
            (Operator::GreaterThan, true) => self.pick("est après le", "is after"),
            (Operator::AtLeast, true) => self.pick("est au plus tôt le", "is on or after"),
        };
        if operator.takes_value() {
            format!("{subject} {verb} {}", self.value(field, value))
        } else {
            format!("{subject} {verb}")
        }
    }

    fn value(&self, field: Option<&FieldName<'_>>, value: &Value) -> String {
        match value {
            Value::Number(number) => {
                let text = number.to_string();
                if self.french { text.replace('.', ",") } else { text }
            }
            Value::Text(text) => {
                let id = parse_uuid(text);
                match field.map(|f| f.kind) {
                    Some(Kind::User) => self.name(id.and_then(|id| self.names.members.get(&id))),
                    Some(Kind::Group) => self.name(id.and_then(|id| self.names.groups.get(&id))),
                    Some(Kind::SingleSelect | Kind::MultiSelect | Kind::CascadingSelect) => self.label(
                        id.and_then(|id| field?.options.value(id))
                            .map(|value| &value.labels),
                    ),
                    Some(Kind::Date | Kind::DateTime) => self.date(text),
                    _ => self.quoted(text),
                }
            }
            Value::Null | Value::Bool(_) | Value::List(_) => String::new(),
        }
    }

    /// A date as the language writes it, the hour of a date-time as given.
    fn date(&self, text: &str) -> String {
        if !self.french {
            return text.to_owned();
        }
        let (date, time) = text.split_once(['T', 't']).unwrap_or((text, ""));
        let day: Vec<&str> = date.split('-').rev().collect();
        if time.is_empty() {
            day.join("/")
        } else {
            format!("{} {time}", day.join("/"))
        }
    }

    fn related(
        &self,
        quantifier: Quantifier,
        what: &str,
        feminine: bool,
        how: &str,
        categories: &[Category],
    ) -> String {
        let states: Vec<String> = categories
            .iter()
            .map(|c| self.quoted(c.label(self.french)))
            .collect();
        let states = self.or(&states);
        if self.french {
            match (quantifier, feminine) {
                (Quantifier::All, _) => format!("chaque {what}{how} est dans l'état {states}"),
                (Quantifier::Any, true) => format!("au moins une {what}{how} est dans l'état {states}"),
                (Quantifier::Any, false) => format!("au moins un {what}{how} est dans l'état {states}"),
                (Quantifier::None, true) => format!("aucune {what}{how} n'est dans l'état {states}"),
                (Quantifier::None, false) => format!("aucun {what}{how} n'est dans l'état {states}"),
            }
        } else {
            match quantifier {
                Quantifier::All => format!("every {what}{how} is {states}"),
                Quantifier::Any => format!("at least one {what}{how} is {states}"),
                Quantifier::None => format!("no {what}{how} is {states}"),
            }
        }
    }

    /// The tickets in this relation with the ticket.
    fn relation(&self, relation: Relation) -> &'static str {
        match relation {
            Relation::Blocks => self.pick("que celui-ci bloque", "this one blocks"),
            Relation::BlockedBy => self.pick("qui bloque celui-ci", "blocking this one"),
            Relation::DependsOn => self.pick("dont celui-ci dépend", "this one depends on"),
            Relation::RequiredBy => self.pick("qui dépend de celui-ci", "depending on this one"),
            Relation::Duplicates => self.pick("que celui-ci duplique", "this one duplicates"),
            Relation::DuplicatedBy => self.pick("qui duplique celui-ci", "duplicating this one"),
            Relation::RelatesTo => self.pick("lié à celui-ci", "related to this one"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fields::{ListValue, format_uuid};

    fn labels(fr: &str, en: &str) -> Labels {
        [("fr".to_owned(), fr.to_owned()), ("en".to_owned(), en.to_owned())].into()
    }

    #[test]
    fn what_is_asked_reads_in_both_languages() {
        let none = Options::default();
        let list = Options {
            values: Some(vec![ListValue {
                id: 30,
                labels: labels("Annuaire", "Directory"),
                active: true,
                children: Vec::new(),
            }]),
            ..Options::default()
        };
        let (cost, application, agreed, due) = (
            labels("Coût", "Cost"),
            labels("Application", "Application"),
            labels("Accord", "Agreed"),
            labels("Échéance", "Deadline"),
        );
        let named = |labels, kind, options| FieldName {
            labels,
            kind,
            options,
        };
        let names = Names {
            roles: [(1, labels("Chef de projet", "Project manager"))].into(),
            groups: [(2, "Quality".to_owned())].into(),
            members: [(3, "Léa Martin".to_owned())].into(),
            fields: [
                (10, named(&cost, Kind::Number, &none)),
                (11, named(&application, Kind::SingleSelect, &list)),
                (12, named(&agreed, Kind::Checkbox, &none)),
                (13, named(&due, Kind::Date, &none)),
            ]
            .into(),
        };
        let field = |field, operator, value| {
            Item::Test(Test::Field {
                field,
                operator,
                value,
            })
        };
        let condition = Condition::new(
            Mode::All,
            vec![
                Item::Test(Test::Roles(vec![1, 99])),
                field(10, Operator::AtLeast, Value::Number(2.5)),
                field(11, Operator::Equals, Value::Text(format_uuid(30))),
                field(12, Operator::Equals, Value::Bool(true)),
                field(13, Operator::LessThan, Value::Text("2027-03-31".to_owned())),
                Item::Group(Condition::new(
                    Mode::Any,
                    vec![
                        Item::Test(Test::Groups(vec![2])),
                        Item::Group(Condition::new(
                            Mode::All,
                            vec![
                                Item::Test(Test::Person {
                                    who: Person::Assignee,
                                    is: PersonIs::Member(3),
                                }),
                                Item::Test(Test::Person {
                                    who: Person::Reporter,
                                    is: PersonIs::NotCurrentUser,
                                }),
                            ],
                        )),
                    ],
                )),
                Item::Test(Test::Subtasks {
                    quantifier: Quantifier::All,
                    categories: vec![Category::Done],
                }),
                Item::Test(Test::Links {
                    relation: Relation::BlockedBy,
                    quantifier: Quantifier::None,
                    categories: vec![Category::Todo, Category::InProgress],
                }),
            ],
        );
        assert_eq!(
            describe(&condition, &names, false),
            [
                "you have the role “Project manager” or (deleted)",
                "the field “Cost” is at least 2.5",
                "the field “Application” is “Directory”",
                "the field “Agreed” is ticked",
                "the field “Deadline” is before 2027-03-31",
                "you are in the group “Quality”, or (the ticket is assigned to “Léa Martin” and you are not the reporter of the ticket)",
                "every sub-task is “Done”",
                "no ticket blocking this one is “To do” or “In progress”",
            ]
        );
        assert_eq!(
            describe(&condition, &names, true),
            [
                "vous avez le rôle « Chef de projet » ou (supprimé)",
                "le champ « Coût » est au moins 2,5",
                "le champ « Application » vaut « Annuaire »",
                "le champ « Accord » est coché",
                "le champ « Échéance » est avant le 31/03/2027",
                "vous êtes membre du groupe « Quality », ou (le ticket est assigné à « Léa Martin » et vous n'êtes pas le rapporteur du ticket)",
                "chaque sous-tâche est dans l'état « Terminé »",
                "aucun ticket qui bloque celui-ci n'est dans l'état « À faire » ou « En cours »",
            ]
        );
    }

    #[test]
    fn an_any_condition_is_one_statement() {
        let condition = Condition::of(vec![1], vec![2]);
        let names = Names {
            roles: [(1, labels("Relecteur", "Reviewer"))].into(),
            groups: [(2, "Quality".to_owned())].into(),
            ..Names::default()
        };
        assert_eq!(
            describe(&condition, &names, false),
            ["you have the role “Reviewer”, or you are in the group “Quality”"]
        );
        assert!(describe(&Condition::default(), &names, false).is_empty());
    }
}
