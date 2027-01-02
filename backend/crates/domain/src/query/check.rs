//! What each field of the language accepts: operators, values, sorting.
//!
//! Custom fields are checked against their kind when the query runs (the
//! configurations know it); here they take any operator and any value but
//! the hierarchy and sprint functions.
//!
//! `WAS` and `CHANGED` need a field whose changes the history records; the
//! fields searched by words (`summary`, `description`) only say that they
//! changed, not from what to what.

use super::{
    Changed, Clause, CompareOp, Condition, Expr, Field, Function, OrderKey, Query, QueryError,
    QueryErrorKind, SystemField, Value,
};
use crate::issues::Priority;
use crate::workflows::Category;

/// Checks every condition and sort key of `query`; the first problem, with
/// its span.
pub fn check(query: &Query) -> Result<(), QueryError> {
    if let Some(filter) = &query.filter {
        check_expr(filter)?;
    }
    query.order_by.iter().try_for_each(check_order)
}

fn check_expr(expr: &Expr) -> Result<(), QueryError> {
    match expr {
        Expr::And(left, right) | Expr::Or(left, right) => {
            check_expr(left)?;
            check_expr(right)
        }
        Expr::Not(inner) => check_expr(inner),
        Expr::Clause(clause) => check_clause(clause),
        // Read whole by the parser.
        Expr::Links(_) => Ok(()),
    }
}

/// The values a field takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Values {
    /// Stable identifiers or names: words and strings.
    Identifiers,
    /// One of the five priorities.
    Priorities,
    /// One of the three status categories.
    StatusCategories,
    /// Email addresses, or `currentUser()`.
    People,
    /// Dates (`2026-11-20`, `2026-11-20 09:30`), durations from now, and
    /// `now()`, `startOf…()`, `endOf…()`.
    Instants,
    /// Project keys, or `descendantsOf(…)` in a list.
    Projects,
    /// Sprint names or ids, or `openSprints()`.
    Sprints,
    /// Version names (`"2.1"`, `2.1`).
    Versions,
    /// Text only (`~`).
    Text,
    /// `true` or `false`.
    Booleans,
    /// Anything but the hierarchy and sprint functions: the kind of a
    /// custom field decides when the query runs.
    Any,
}

/// What a field takes.
struct Rule {
    compare: &'static [CompareOp],
    list: bool,
    contains: bool,
    empty: bool,
    values: Values,
    sortable: bool,
}

const EQUALITY: &[CompareOp] = &[CompareOp::Eq, CompareOp::NotEq];
const ALL: &[CompareOp] = &CompareOp::ALL;
const NONE: &[CompareOp] = &[];

const fn rule(field: SystemField) -> Rule {
    let identifiers = Rule {
        compare: EQUALITY,
        list: true,
        contains: false,
        empty: false,
        values: Values::Identifiers,
        sortable: true,
    };
    let instants = Rule {
        compare: ALL,
        list: false,
        contains: false,
        empty: false,
        values: Values::Instants,
        sortable: true,
    };
    let text = Rule {
        compare: NONE,
        list: false,
        contains: true,
        empty: false,
        values: Values::Text,
        sortable: false,
    };
    match field {
        SystemField::Key | SystemField::Type | SystemField::Status => identifiers,
        SystemField::StatusCategory => Rule {
            values: Values::StatusCategories,
            ..identifiers
        },
        SystemField::Parent => Rule {
            empty: true,
            ..identifiers
        },
        SystemField::Project => Rule {
            values: Values::Projects,
            ..identifiers
        },
        SystemField::Priority => Rule {
            compare: ALL,
            values: Values::Priorities,
            ..identifiers
        },
        SystemField::Assignee | SystemField::Reporter => Rule {
            empty: true,
            values: Values::People,
            ..identifiers
        },
        SystemField::Sprint => Rule {
            empty: true,
            values: Values::Sprints,
            ..identifiers
        },
        SystemField::FixVersion => Rule {
            empty: true,
            values: Values::Versions,
            ..identifiers
        },
        SystemField::Summary => Rule {
            sortable: true,
            ..text
        },
        SystemField::Description => Rule { empty: true, ..text },
        SystemField::Text => text,
        SystemField::Created | SystemField::Updated => instants,
        SystemField::Due | SystemField::Start => Rule {
            empty: true,
            ..instants
        },
        SystemField::Late => Rule {
            compare: EQUALITY,
            list: false,
            contains: false,
            empty: false,
            values: Values::Booleans,
            sortable: false,
        },
    }
}

const CUSTOM: Rule = Rule {
    compare: ALL,
    list: true,
    contains: true,
    empty: true,
    values: Values::Any,
    sortable: true,
};

/// Whether the history records the changes of `field`. A custom field: yes,
/// but for the calculated ones, known when the query runs.
fn is_recorded(field: &Field) -> bool {
    match field {
        Field::System(field) => field.recorded().is_some(),
        Field::Custom(_) => true,
    }
}

fn rule_of(field: &Field) -> Rule {
    match field {
        Field::System(field) => rule(*field),
        Field::Custom(_) => CUSTOM,
    }
}

/// The operators `field` takes, as written (`=`, `NOT IN`, `IS EMPTY`…).
/// A custom field takes them all here; its kind decides when the query runs.
pub fn operators_of(field: &Field) -> Vec<String> {
    let rule = rule_of(field);
    let mut operators: Vec<String> = rule.compare.iter().map(|op| op.as_str().to_owned()).collect();
    if rule.list {
        operators.extend(["IN".to_owned(), "NOT IN".to_owned()]);
    }
    if rule.contains {
        operators.extend(["~".to_owned(), "!~".to_owned()]);
    }
    if rule.empty {
        operators.extend(["IS EMPTY".to_owned(), "IS NOT EMPTY".to_owned()]);
    }
    if is_recorded(field) {
        if rule.values != Values::Text {
            operators.extend(["WAS".to_owned(), "WAS IN".to_owned()]);
        }
        operators.push("CHANGED".to_owned());
    }
    operators
}

fn check_clause(clause: &Clause) -> Result<(), QueryError> {
    let rule = rule_of(&clause.field);
    let field = clause.field.name().to_owned();
    let refuse = |kind| Err(QueryError::new(clause.span, kind));
    let of_history = matches!(clause.condition, Condition::Was { .. } | Condition::Changed(_));
    if of_history && !is_recorded(&clause.field) {
        return refuse(QueryErrorKind::NoHistory(field));
    }
    let allowed_here = match &clause.condition {
        Condition::Compare(op, _) => rule.compare.contains(op),
        Condition::In { .. } => rule.list,
        Condition::Contains { .. } => rule.contains,
        Condition::Empty { .. } => rule.empty,
        Condition::Was { .. } => rule.values != Values::Text,
        Condition::Changed(_) => true,
    };
    if !allowed_here {
        return refuse(QueryErrorKind::OperatorNotAllowed {
            field,
            operator: clause.condition.operator().to_owned(),
            allowed: operators_of(&clause.field),
        });
    }
    let in_list = matches!(clause.condition, Condition::In { .. });
    let values: &[Value] = match &clause.condition {
        Condition::Compare(_, value) => std::slice::from_ref(value),
        Condition::In { values, .. } | Condition::Was { values } => values,
        Condition::Contains { .. } | Condition::Empty { .. } => &[],
        Condition::Changed(changed) => return check_changed(changed, rule.values, &field).or_else(refuse),
    };
    for value in values {
        if let Err(kind) = check_value(rule.values, value, in_list, &field) {
            return refuse(kind);
        }
    }
    Ok(())
}

/// The qualifiers of `CHANGED`: values of the field, people and instants.
fn check_changed(changed: &Changed, values: Values, field: &str) -> Result<(), QueryErrorKind> {
    for (qualifier, given) in changed.qualifiers() {
        let (takes, named) = match qualifier {
            "FROM" | "TO" => (values, field),
            "BY" => (Values::People, qualifier),
            _ => (Values::Instants, qualifier),
        };
        for value in given {
            check_value(takes, value, false, named)?;
        }
    }
    Ok(())
}

/// Whether a field taking `values` takes `value`.
fn check_value(values: Values, value: &Value, in_list: bool, field: &str) -> Result<(), QueryErrorKind> {
    let not_allowed = || QueryErrorKind::ValueNotAllowed {
        field: field.to_owned(),
        value: value.to_string(),
    };
    match (values, value) {
        (Values::Priorities, Value::Text(text)) => {
            return Priority::parse(&text.to_ascii_lowercase())
                .map(|_| ())
                .ok_or_else(|| QueryErrorKind::UnknownPriority(text.clone()));
        }
        (Values::StatusCategories, Value::Text(text)) => {
            return Category::parse(&text.to_ascii_lowercase())
                .map(|_| ())
                .ok_or_else(not_allowed);
        }
        (Values::Instants, Value::Text(text)) if !super::is_date_literal(text) => {
            return Err(QueryErrorKind::InvalidDate(text.clone()));
        }
        (Values::Booleans, Value::Text(text)) => {
            return super::boolean_of(text).map(|_| ()).ok_or_else(not_allowed);
        }
        // Searched by words, never compared whole.
        (Values::Text, _) => return Err(not_allowed()),
        _ => {}
    }
    let hierarchy_or_sprints =
        |function: &Function| matches!(function, Function::DescendantsOf(_) | Function::OpenSprints);
    let ok = match value {
        Value::Function(function) => match values {
            Values::Instants => function.is_instant(),
            Values::People => *function == Function::CurrentUser,
            Values::Projects => in_list && matches!(function, Function::DescendantsOf(_)),
            Values::Sprints => in_list && *function == Function::OpenSprints,
            Values::Any => !hierarchy_or_sprints(function),
            Values::Identifiers
            | Values::Priorities
            | Values::StatusCategories
            | Values::Versions
            | Values::Text
            | Values::Booleans => false,
        },
        Value::Text(_) => true,
        Value::Number(_) => matches!(values, Values::Sprints | Values::Versions | Values::Any),
        Value::Relative(_) => matches!(values, Values::Instants | Values::Any),
    };
    if ok { Ok(()) } else { Err(not_allowed()) }
}

/// Whether tickets can be sorted by `field`.
pub fn is_sortable(field: &Field) -> bool {
    rule_of(field).sortable
}

fn check_order(key: &OrderKey) -> Result<(), QueryError> {
    if rule_of(&key.field).sortable {
        Ok(())
    } else {
        Err(QueryError::new(
            key.span,
            QueryErrorKind::NotSortable(key.field.name().to_owned()),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Span, parse};
    use super::*;

    fn refusal(query: &str) -> QueryErrorKind {
        parse(query).unwrap_err().kind
    }

    #[test]
    fn the_queries_of_the_specification_pass() {
        for query in [
            "assignee = currentUser() AND status IN (todo, in_progress) ORDER BY priority DESC",
            "project IN descendantsOf(\"PORTF-HR\")",
            "created > -7d AND due < endOfWeek()",
            "priority = high",
            "points > 3",
            "status IN (todo, in_progress)",
            "assignee IS EMPTY",
            "text ~ \"outage\"",
            "sprint IN openSprints()",
            "fixVersion = \"2.1\"",
            "fixVersion = 2.1",
            "ORDER BY priority DESC, due ASC",
            "due <= \"2026-11-20\" AND updated >= \"2026-11-20 09:30\"",
            "priority > Medium AND reporter IN (\"lucas@acme.example\", currentUser())",
            "parent = PLAT-12 OR parent IS EMPTY",
            "labels ~ urgent AND points IS NOT EMPTY AND points IN (1, 2, 3)",
            "description IS EMPTY ORDER BY summary, key DESC",
            "late = true AND assignee = currentUser()",
            "late != TRUE OR late = false",
            "assignee = currentUser() AND statusCategory != done",
            "statusCategory IN (todo, IN_PROGRESS) ORDER BY statusCategory DESC",
            "status WAS in_review AND NOT status WAS IN (done, cancelled)",
            "status CHANGED AFTER -7d BY currentUser()",
            "assignee WAS currentUser() OR assignee CHANGED FROM \"lucas@acme.example\"",
            "priority CHANGED TO (high, highest) DURING (startOfMonth(), now())",
            "due CHANGED FROM \"2026-11-20\" AND points WAS 3 AND fixVersion WAS 2.1",
            "description CHANGED BEFORE \"2026-11-20 09:30\" AND summary CHANGED",
            "linkedTo(\"PROJ-12\", blocks) AND NOT hasLink()",
        ] {
            assert!(parse(query).is_ok(), "{query}: {:?}", parse(query));
        }
    }

    #[test]
    fn a_status_category_is_one_of_the_three_compared_for_equality() {
        assert_eq!(
            refusal("statusCategory = closed"),
            QueryErrorKind::ValueNotAllowed {
                field: "statusCategory".to_owned(),
                value: "closed".to_owned(),
            }
        );
        assert!(matches!(
            refusal("statusCategory = currentUser()"),
            QueryErrorKind::ValueNotAllowed { .. }
        ));
        assert!(matches!(
            refusal("statusCategory = 2"),
            QueryErrorKind::ValueNotAllowed { .. }
        ));
        assert!(matches!(
            refusal("statusCategory > todo"),
            QueryErrorKind::OperatorNotAllowed { .. }
        ));
        assert!(matches!(
            refusal("statusCategory IS EMPTY"),
            QueryErrorKind::OperatorNotAllowed { .. }
        ));
    }

    #[test]
    fn a_field_refuses_the_operators_it_has_no_meaning_for() {
        assert_eq!(
            refusal("text = \"outage\""),
            QueryErrorKind::OperatorNotAllowed {
                field: "text".to_owned(),
                operator: "=".to_owned(),
                allowed: vec!["~".to_owned(), "!~".to_owned()],
            }
        );
        assert_eq!(
            refusal("status > todo"),
            QueryErrorKind::OperatorNotAllowed {
                field: "status".to_owned(),
                operator: ">".to_owned(),
                allowed: vec!["=", "!=", "IN", "NOT IN", "WAS", "WAS IN", "CHANGED"]
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            }
        );
        for query in [
            "status IS EMPTY",
            "created IS EMPTY",
            "summary = x",
            "key ~ PLAT",
            "due IN (\"2026-11-20\")",
            "late IN (true)",
            "late IS EMPTY",
            "late > false",
            "late ~ true",
        ] {
            assert!(
                matches!(refusal(query), QueryErrorKind::OperatorNotAllowed { .. }),
                "{query}"
            );
        }
    }

    #[test]
    fn a_field_refuses_values_of_another_kind() {
        assert_eq!(
            refusal("due = currentUser()"),
            QueryErrorKind::ValueNotAllowed {
                field: "due".to_owned(),
                value: "currentUser()".to_owned()
            }
        );
        assert_eq!(
            refusal("due < tomorrow"),
            QueryErrorKind::InvalidDate("tomorrow".to_owned())
        );
        assert_eq!(
            refusal("due < \"2026-02-30\""),
            QueryErrorKind::InvalidDate("2026-02-30".to_owned())
        );
        assert_eq!(
            refusal("priority = urgent"),
            QueryErrorKind::UnknownPriority("urgent".to_owned())
        );
        for query in [
            "assignee = -7d",
            "status = now()",
            "project = descendantsOf(\"PORTF-HR\")",
            "status IN descendantsOf(\"PORTF-HR\")",
            "points IN descendantsOf(\"PORTF-HR\")",
            "sprint = openSprints()",
            "key = 12",
            "created > 3",
        ] {
            assert!(
                matches!(refusal(query), QueryErrorKind::ValueNotAllowed { .. }),
                "{query}: {:?}",
                parse(query)
            );
        }
    }

    #[test]
    fn a_field_without_history_says_so() {
        for field in [
            "key",
            "project",
            "statusCategory",
            "text",
            "created",
            "updated",
            "sprint",
            "late",
        ] {
            for condition in ["WAS x", "WAS IN (x, y)", "CHANGED", "CHANGED TO x AFTER -7d"] {
                assert_eq!(
                    refusal(&format!("{field} {condition}")),
                    QueryErrorKind::NoHistory(field.to_owned()),
                    "{field} {condition}"
                );
            }
            let operators = operators_of(&Field::parse(field).unwrap());
            assert!(
                !operators.iter().any(|op| op == "CHANGED" || op == "WAS"),
                "{field}"
            );
        }
    }

    #[test]
    fn the_past_takes_the_values_of_the_field_people_and_dates() {
        assert_eq!(
            refusal("priority WAS urgent"),
            QueryErrorKind::UnknownPriority("urgent".to_owned())
        );
        assert_eq!(
            refusal("due CHANGED TO tomorrow"),
            QueryErrorKind::InvalidDate("tomorrow".to_owned())
        );
        assert_eq!(
            refusal("status CHANGED AFTER yesterday"),
            QueryErrorKind::InvalidDate("yesterday".to_owned())
        );
        let not_allowed = |field: &str, value: &str| QueryErrorKind::ValueNotAllowed {
            field: field.to_owned(),
            value: value.to_owned(),
        };
        assert_eq!(refusal("status CHANGED BY -7d"), not_allowed("BY", "-7d"));
        assert_eq!(
            refusal("status CHANGED BEFORE currentUser()"),
            not_allowed("BEFORE", "currentUser()")
        );
        assert_eq!(
            refusal("status CHANGED DURING (-7d, 3)"),
            not_allowed("DURING", "3")
        );
        assert_eq!(refusal("status WAS now()"), not_allowed("status", "now()"));
        // Words are searched, not compared: these fields only changed or not.
        assert_eq!(refusal("summary CHANGED TO x"), not_allowed("summary", "x"));
        assert_eq!(
            refusal("summary WAS x"),
            QueryErrorKind::OperatorNotAllowed {
                field: "summary".to_owned(),
                operator: "WAS".to_owned(),
                allowed: vec!["~".to_owned(), "!~".to_owned(), "CHANGED".to_owned()],
            }
        );
    }

    #[test]
    fn errors_point_at_the_condition_or_sort_key() {
        let error = parse("status = todo AND text = x").unwrap_err();
        assert_eq!(error.span, Span::new(18, 8));
        let error = parse("status = todo ORDER BY text").unwrap_err();
        assert_eq!(
            (error.span, error.kind),
            (Span::new(23, 4), QueryErrorKind::NotSortable("text".to_owned()))
        );
        assert!(parse("ORDER BY description").is_err());
        assert!(parse("ORDER BY points DESC, summary").is_ok());
    }
}
