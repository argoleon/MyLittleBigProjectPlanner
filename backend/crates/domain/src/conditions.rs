//! Conditions of a workflow transition (specification §5, L04-US05 and
//! P02-US02): what must hold for a ticket to take it, as tests combined in
//! nested groups, all of which or any of which must hold.
//!
//! - Tests on whoever takes the transition: one of their roles on the
//!   project, one of their groups.
//! - Tests on the people of the ticket: its assignee or its reporter.
//! - Tests on the ticket: the value of a field, the status category of its
//!   sub-tasks and of the tickets linked to it. Categories, not statuses:
//!   linked tickets may follow other workflows.
//!
//! A group that holds no test, at any depth, asks nothing: it is left out
//! where it stands, and never makes an "any" group hold by itself. The
//! condition of a transition without rules is such a group: open.
//!
//! The first conditions were a list of roles and a list of groups, met by
//! whoever had one of either: [`Condition::of`] reads them as an "any"
//! group, and [`Condition::simple`] gives them back.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use crate::fields::{Kind, Options, Value, ValueError, instant, parse_uuid, validate_value};
use crate::links::Relation;
use crate::transitions::{Actor, FieldRef, References, Ticket};
use crate::validation::Violations;
use crate::workflows::Category;

/// Most tests and groups of a condition, all depths together.
pub const MAX_CONDITIONS: usize = 50;
/// Deepest group, the condition itself being at depth 1.
pub const MAX_CONDITION_DEPTH: usize = 5;

/// Whether all the items of a group must hold, or one of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    All,
    Any,
}

impl Mode {
    pub const ALL: [Self; 2] = [Self::All, Self::Any];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Any => "any",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.as_str() == raw)
    }
}

/// A group of tests and of other groups; the condition of a transition is
/// one.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Condition {
    pub mode: Mode,
    pub items: Vec<Item>,
}

/// What a group holds.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Group(Condition),
    Test(Test),
}

/// Who is tested on the ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Person {
    Assignee,
    Reporter,
}

/// Who they must be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersonIs {
    /// Whoever takes the transition.
    CurrentUser,
    /// Anyone else, or nobody.
    NotCurrentUser,
    /// A chosen member of the organization.
    Member(u128),
    /// Anyone: set.
    Somebody,
    /// Nobody: not set.
    Nobody,
}

/// How the value of a field is compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operator {
    IsEmpty,
    IsNotEmpty,
    Equals,
    NotEquals,
    /// A text holds this text, whatever the case; a field of several values
    /// has this one.
    Contains,
    NotContains,
    LessThan,
    AtMost,
    GreaterThan,
    AtLeast,
}

impl Operator {
    pub const ALL: [Self; 10] = [
        Self::IsEmpty,
        Self::IsNotEmpty,
        Self::Equals,
        Self::NotEquals,
        Self::Contains,
        Self::NotContains,
        Self::LessThan,
        Self::AtMost,
        Self::GreaterThan,
        Self::AtLeast,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::IsEmpty => "is_empty",
            Self::IsNotEmpty => "is_not_empty",
            Self::Equals => "equals",
            Self::NotEquals => "not_equals",
            Self::Contains => "contains",
            Self::NotContains => "not_contains",
            Self::LessThan => "less_than",
            Self::AtMost => "at_most",
            Self::GreaterThan => "greater_than",
            Self::AtLeast => "at_least",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|o| o.as_str() == raw)
    }

    /// Whether it compares with a value.
    pub const fn takes_value(self) -> bool {
        !matches!(self, Self::IsEmpty | Self::IsNotEmpty)
    }

    /// Whether a field of `kind` can be compared so; `multiple`: it holds
    /// several users.
    pub const fn fits(self, kind: Kind, multiple: bool) -> bool {
        match self {
            Self::IsEmpty | Self::IsNotEmpty => !matches!(kind, Kind::Checkbox),
            Self::Equals | Self::NotEquals => match kind {
                Kind::ShortText
                | Kind::Url
                | Kind::Number
                | Kind::Checkbox
                | Kind::Date
                | Kind::DateTime
                | Kind::SingleSelect
                | Kind::Group => true,
                Kind::User => !multiple,
                Kind::RichText
                | Kind::MultiSelect
                | Kind::CascadingSelect
                | Kind::Labels
                | Kind::IssueLink => false,
            },
            Self::Contains | Self::NotContains => match kind {
                Kind::ShortText
                | Kind::RichText
                | Kind::Url
                | Kind::MultiSelect
                | Kind::CascadingSelect
                | Kind::Labels => true,
                Kind::User => multiple,
                _ => false,
            },
            Self::LessThan | Self::AtMost | Self::GreaterThan | Self::AtLeast => {
                matches!(kind, Kind::Number | Kind::Date | Kind::DateTime)
            }
        }
    }
}

/// How many of the related tickets must be in the categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quantifier {
    /// Every one; holds when there is none.
    All,
    /// At least one.
    Any,
    /// Not one.
    None,
}

impl Quantifier {
    pub const ALL: [Self; 3] = [Self::All, Self::Any, Self::None];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Any => "any",
            Self::None => "none",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|q| q.as_str() == raw)
    }

    fn holds(self, mut statuses: impl Iterator<Item = Category>, among: &[Category]) -> bool {
        match self {
            Self::All => statuses.all(|s| among.contains(&s)),
            Self::Any => statuses.any(|s| among.contains(&s)),
            Self::None => !statuses.any(|s| among.contains(&s)),
        }
    }
}

/// One thing that must hold.
#[derive(Debug, Clone, PartialEq)]
pub enum Test {
    /// Whoever takes the transition has one of these roles on the project.
    Roles(Vec<u128>),
    /// Or belongs to one of these groups.
    Groups(Vec<u128>),
    Person {
        who: Person,
        is: PersonIs,
    },
    Field {
        field: u128,
        operator: Operator,
        /// `Null` when the operator takes none.
        value: Value,
    },
    /// The tickets under it.
    Subtasks {
        quantifier: Quantifier,
        categories: Vec<Category>,
    },
    /// The tickets linked to it so.
    Links {
        relation: Relation,
        quantifier: Quantifier,
        categories: Vec<Category>,
    },
}

impl Test {
    /// It asks who takes the transition; a tenant admin meets it.
    const fn about_taker(&self) -> bool {
        matches!(
            self,
            Self::Roles(_)
                | Self::Groups(_)
                | Self::Person {
                    is: PersonIs::CurrentUser | PersonIs::NotCurrentUser,
                    ..
                }
        )
    }

    /// It holds or not whatever the ticket.
    const fn without_ticket(&self) -> bool {
        matches!(self, Self::Roles(_) | Self::Groups(_))
    }

    fn holds(&self, ticket: &Ticket, actor: &Actor) -> bool {
        if actor.admin && self.about_taker() {
            return true;
        }
        match self {
            Self::Roles(roles) => roles.iter().any(|r| actor.roles.contains(r)),
            Self::Groups(groups) => groups.iter().any(|g| actor.groups.contains(g)),
            Self::Person { who, is } => {
                let person = match who {
                    Person::Assignee => ticket.assignee,
                    Person::Reporter => ticket.reporter,
                };
                match is {
                    PersonIs::CurrentUser => person == Some(actor.account),
                    PersonIs::NotCurrentUser => person != Some(actor.account),
                    PersonIs::Member(member) => person == Some(*member),
                    PersonIs::Somebody => person.is_some(),
                    PersonIs::Nobody => person.is_none(),
                }
            }
            Self::Field {
                field,
                operator,
                value,
            } => compare(ticket.fields.get(field).unwrap_or(&Value::Null), *operator, value),
            Self::Subtasks {
                quantifier,
                categories,
            } => quantifier.holds(ticket.subtasks.iter().copied(), categories),
            Self::Links {
                relation,
                quantifier,
                categories,
            } => quantifier.holds(
                ticket
                    .links
                    .iter()
                    .filter(|(r, _)| r == relation)
                    .map(|(_, c)| *c),
                categories,
            ),
        }
    }
}

/// Whether `held` compares so with `value`. A field that holds nothing is
/// equal to nothing, contains nothing and is neither before nor after; a
/// checkbox never ticked is not ticked.
fn compare(held: &Value, operator: Operator, value: &Value) -> bool {
    match operator {
        Operator::IsEmpty => held.is_empty(),
        Operator::IsNotEmpty => !held.is_empty(),
        Operator::Equals => equal(held, value),
        Operator::NotEquals => !equal(held, value),
        Operator::Contains => contains(held, value),
        Operator::NotContains => !contains(held, value),
        Operator::LessThan => order(held, value) == Some(Ordering::Less),
        Operator::AtMost => order(held, value).is_some_and(Ordering::is_le),
        Operator::GreaterThan => order(held, value) == Some(Ordering::Greater),
        Operator::AtLeast => order(held, value).is_some_and(Ordering::is_ge),
    }
}

fn equal(held: &Value, value: &Value) -> bool {
    match (held, value) {
        (Value::Null, Value::Bool(ticked)) => !ticked,
        (Value::Text(a), Value::Text(b)) => match (instant(a), instant(b)) {
            (Some(a), Some(b)) => a == b,
            _ => a == b,
        },
        _ => held == value,
    }
}

fn contains(held: &Value, value: &Value) -> bool {
    match (held, value) {
        (Value::List(items), value) => items.contains(value),
        (Value::Text(text), Value::Text(part)) => text.to_lowercase().contains(&part.to_lowercase()),
        _ => false,
    }
}

/// Numbers by size, dates and instants in time.
fn order(held: &Value, value: &Value) -> Option<Ordering> {
    match (held, value) {
        (Value::Number(a), Value::Number(b)) => a.partial_cmp(b),
        (Value::Text(a), Value::Text(b)) => match (instant(a), instant(b)) {
            (Some(a), Some(b)) => Some(a.cmp(&b)),
            // Calendar dates: year first, they sort as they are written.
            _ if !a.is_empty() => Some(a.cmp(b)),
            _ => None,
        },
        _ => None,
    }
}

impl Condition {
    pub const fn new(mode: Mode, items: Vec<Item>) -> Self {
        Self { mode, items }
    }

    /// The condition met by whoever has one of `roles` or is in one of
    /// `groups`; open when both are empty.
    pub fn of(roles: Vec<u128>, groups: Vec<u128>) -> Self {
        let mut items = Vec::new();
        if !roles.is_empty() {
            items.push(Item::Test(Test::Roles(roles)));
        }
        if !groups.is_empty() {
            items.push(Item::Test(Test::Groups(groups)));
        }
        if items.is_empty() {
            Self::default()
        } else {
            Self::new(Mode::Any, items)
        }
    }

    /// The roles and groups, when it is nothing more than what
    /// [`Condition::of`] makes of them.
    pub fn simple(&self) -> Option<(&[u128], &[u128])> {
        match (self.mode, self.items.as_slice()) {
            (_, []) => Some((&[], &[])),
            (Mode::Any, [Item::Test(Test::Roles(roles))]) if !roles.is_empty() => Some((roles, &[])),
            (Mode::Any, [Item::Test(Test::Groups(groups))]) if !groups.is_empty() => Some((&[], groups)),
            (Mode::Any, [Item::Test(Test::Roles(roles)), Item::Test(Test::Groups(groups))])
                if !roles.is_empty() && !groups.is_empty() =>
            {
                Some((roles, groups))
            }
            _ => None,
        }
    }

    /// Whether it asks nothing: no test at any depth.
    pub fn is_open(&self) -> bool {
        self.items.iter().all(|item| match item {
            Item::Group(group) => group.is_open(),
            Item::Test(_) => false,
        })
    }

    /// Its tests, at every depth.
    pub fn tests(&self) -> Vec<&Test> {
        self.items
            .iter()
            .flat_map(|item| match item {
                Item::Group(group) => group.tests(),
                Item::Test(test) => vec![test],
            })
            .collect()
    }

    /// Whether it reads the sub-tasks or the links of the ticket.
    pub fn reads_related(&self) -> bool {
        self.tests()
            .iter()
            .any(|t| matches!(t, Test::Subtasks { .. } | Test::Links { .. }))
    }

    /// Whether it only asks who takes the transition, by their roles and
    /// groups.
    pub fn only_taker(&self) -> bool {
        self.tests().iter().all(|t| t.without_ticket())
    }

    /// Without the tests on the field `field`, nor the groups this leaves
    /// without any.
    pub fn without_field(&self, field: u128) -> Self {
        let items = self
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Test(Test::Field { field: f, .. }) if *f == field => None,
                Item::Test(_) => Some(item.clone()),
                Item::Group(group) => {
                    let rest = group.without_field(field);
                    (!rest.is_open()).then_some(Item::Group(rest))
                }
            })
            .collect();
        Self {
            mode: self.mode,
            items,
        }
    }

    /// The part of it `holds` refuses: of an "all" group, the items that do
    /// not hold; of an "any" group none of whose items holds, all of them.
    /// None: it is met.
    fn refused(&self, holds: &impl Fn(&Test) -> bool) -> Option<Self> {
        let mut refused = Vec::new();
        for item in &self.items {
            let part = match item {
                Item::Group(group) if group.is_open() => continue,
                Item::Group(group) => group.refused(holds).map(Item::Group),
                Item::Test(test) => (!holds(test)).then(|| item.clone()),
            };
            match (part, self.mode) {
                (Some(part), _) => refused.push(part),
                (None, Mode::Any) => return None,
                (None, Mode::All) => {}
            }
        }
        (!refused.is_empty()).then(|| Self::new(self.mode, refused))
    }

    /// What `actor` does not meet of it on `ticket`; none when they may
    /// take the transition. A tenant admin meets what it asks of whoever
    /// takes it, not what it asks of the ticket. A role or a group deleted
    /// since matches nobody else.
    pub fn unmet(&self, ticket: &Ticket, actor: &Actor) -> Option<Self> {
        self.refused(&|test| test.holds(ticket, actor))
    }

    /// Whether `actor` may take the transition on some ticket: their roles
    /// and groups do not rule it out.
    pub fn possible(&self, actor: &Actor) -> bool {
        self.refused(&|test| !test.without_ticket() || test.holds(&Ticket::default(), actor))
            .is_none()
    }

    /// Every error, by its place: `conditions.roleIds[0]` for what only
    /// names roles and groups, otherwise
    /// `conditions.group.conditions[1].group.conditions[0].value`.
    pub(crate) fn validate(&self, v: &mut Violations, refs: &References<'_>) {
        if let Some((roles, groups)) = self.simple() {
            ids_errors(v, "conditions.roleIds", roles, &refs.roles);
            ids_errors(v, "conditions.groupIds", groups, &refs.groups);
            return;
        }
        let mut count = 0;
        self.validate_group(v, refs, "conditions.group", 1, &mut count);
        if count > MAX_CONDITIONS {
            v.add("conditions.group", "too_many");
        }
    }

    fn validate_group(
        &self,
        v: &mut Violations,
        refs: &References<'_>,
        path: &str,
        depth: usize,
        count: &mut usize,
    ) {
        if depth > MAX_CONDITION_DEPTH {
            v.add(path, "too_deep");
            return;
        }
        if self.items.is_empty() {
            v.add(format!("{path}.conditions"), "required");
        }
        for (i, item) in self.items.iter().enumerate() {
            *count += 1;
            let path = format!("{path}.conditions[{i}]");
            match item {
                Item::Group(group) => {
                    group.validate_group(v, refs, &format!("{path}.group"), depth + 1, count);
                }
                Item::Test(test) => test.validate(v, refs, &path),
            }
        }
    }
}

impl Test {
    fn validate(&self, v: &mut Violations, refs: &References<'_>, path: &str) {
        match self {
            Self::Roles(roles) => {
                if roles.is_empty() {
                    v.add(format!("{path}.roleIds"), "required");
                }
                ids_errors(v, &format!("{path}.roleIds"), roles, &refs.roles);
            }
            Self::Groups(groups) => {
                if groups.is_empty() {
                    v.add(format!("{path}.groupIds"), "required");
                }
                ids_errors(v, &format!("{path}.groupIds"), groups, &refs.groups);
            }
            Self::Person {
                is: PersonIs::Member(member),
                ..
            } if !refs.members.contains(member) => {
                v.add(format!("{path}.accountId"), "unknown_member");
            }
            Self::Person { .. } => {}
            Self::Field {
                field,
                operator,
                value,
            } => match refs.fields.get(field) {
                None => v.add(format!("{path}.fieldId"), "not_found"),
                Some(found) if !operator.fits(found.kind, found.options.multiple == Some(true)) => {
                    v.add(format!("{path}.operator"), "not_applicable");
                }
                Some(_) if !operator.takes_value() => {
                    if *value != Value::Null {
                        v.add(format!("{path}.value"), "not_applicable");
                    }
                }
                Some(_) if value.is_empty() => v.add(format!("{path}.value"), "required"),
                Some(found) => {
                    if let Err(code) = fitting(found, *operator, value, refs) {
                        v.add(format!("{path}.value"), code);
                    }
                }
            },
            Self::Subtasks { categories, .. } | Self::Links { categories, .. } => {
                if categories.is_empty() {
                    v.add(format!("{path}.statusCategories"), "required");
                }
                for (i, category) in categories.iter().enumerate() {
                    if categories[..i].contains(category) {
                        v.add(format!("{path}.statusCategories[{i}]"), "duplicate");
                    }
                }
            }
        }
    }
}

/// Whether `value` is one a field like `found` may be compared with.
fn fitting(
    found: &FieldRef<'_>,
    operator: Operator,
    value: &Value,
    refs: &References<'_>,
) -> Result<(), &'static str> {
    let fits =
        |value: &Value| validate_value(found.kind, found.options, value, None).map_err(ValueError::code);
    let known = |value: &Value, among: &BTreeSet<u128>, code: &'static str| match value {
        Value::Text(text) => match parse_uuid(text) {
            Some(id) if among.contains(&id) => Ok(()),
            Some(_) => Err(code),
            None => Err(ValueError::InvalidId.code()),
        },
        _ => Err(ValueError::WrongType.code()),
    };
    match found.kind {
        Kind::User => known(value, &refs.members, "unknown_member"),
        Kind::Group => known(value, &refs.groups, "unknown_group"),
        // One of its values, at either level.
        Kind::CascadingSelect => {
            let Value::Text(text) = value else {
                return Err(ValueError::WrongType.code());
            };
            let id = parse_uuid(text).ok_or(ValueError::InvalidId.code())?;
            match found.options.value(id) {
                Some(value) if value.active => Ok(()),
                Some(_) => Err(ValueError::InactiveValue.code()),
                None => Err(ValueError::UnknownValue.code()),
            }
        }
        Kind::MultiSelect | Kind::Labels
            if matches!(operator, Operator::Contains | Operator::NotContains) =>
        {
            fits(&Value::List(vec![value.clone()]))
        }
        // A part of a text or of an address, not a whole one; a number any
        // number: its bounds are for what tickets hold.
        Kind::Url if matches!(operator, Operator::Contains | Operator::NotContains) => {
            validate_value(Kind::ShortText, &Options::default(), value, None).map_err(ValueError::code)
        }
        Kind::Number => match value {
            Value::Number(number) if number.is_finite() => Ok(()),
            Value::Number(_) => Err(ValueError::OutOfRange.code()),
            _ => Err(ValueError::WrongType.code()),
        },
        _ => fits(value),
    }
}

/// Each of `ids` must be one of `known`, and named once.
pub(crate) fn ids_errors(v: &mut Violations, path: &str, ids: &[u128], known: &BTreeSet<u128>) {
    let mut seen = BTreeSet::new();
    for (i, id) in ids.iter().enumerate() {
        if !known.contains(id) {
            v.add(format!("{path}[{i}]"), "not_found");
        } else if !seen.insert(*id) {
            v.add(format!("{path}[{i}]"), "duplicate");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fields::{ListValue, format_uuid};
    use crate::validation::FieldError;

    const LEAD: u128 = 1;
    const DEVELOPER: u128 = 2;
    const QUALITY: u128 = 10;
    const ALICE: u128 = 100;
    const BOB: u128 = 101;
    const COST: u128 = 200;
    const TEAM: u128 = 201;
    const AGREED: u128 = 202;
    const DUE: u128 = 203;
    const AT: u128 = 204;
    const TAGS: u128 = 205;
    const NOTE: u128 = 206;
    const OWNERS: u128 = 207;
    const ERP: u128 = 300;
    const OLD: u128 = 301;

    fn actor(roles: &[u128], groups: &[u128]) -> Actor {
        Actor {
            account: ALICE,
            roles: roles.iter().copied().collect(),
            groups: groups.iter().copied().collect(),
            admin: false,
        }
    }

    fn admin() -> Actor {
        Actor {
            admin: true,
            ..actor(&[], &[])
        }
    }

    fn all(items: Vec<Item>) -> Condition {
        Condition::new(Mode::All, items)
    }

    fn any(items: Vec<Item>) -> Condition {
        Condition::new(Mode::Any, items)
    }

    fn roles(ids: &[u128]) -> Item {
        Item::Test(Test::Roles(ids.to_vec()))
    }

    fn field(field: u128, operator: Operator, value: Value) -> Item {
        Item::Test(Test::Field {
            field,
            operator,
            value,
        })
    }

    fn person(who: Person, is: PersonIs) -> Item {
        Item::Test(Test::Person { who, is })
    }

    fn text(text: &str) -> Value {
        Value::Text(text.to_owned())
    }

    fn with(fields: &[(u128, Value)]) -> Ticket {
        Ticket {
            fields: fields.iter().cloned().collect(),
            ..Ticket::default()
        }
    }

    fn met(condition: &Condition, ticket: &Ticket, actor: &Actor) -> bool {
        condition.unmet(ticket, actor).is_none()
    }

    fn holds(item: Item, ticket: &Ticket) -> bool {
        met(&all(vec![item]), ticket, &actor(&[], &[]))
    }

    #[test]
    fn roles_and_groups_convert_without_loss() {
        for (roles, groups) in [
            (vec![], vec![]),
            (vec![LEAD, DEVELOPER], vec![]),
            (vec![], vec![QUALITY]),
            (vec![LEAD], vec![QUALITY]),
        ] {
            let condition = Condition::of(roles.clone(), groups.clone());
            assert_eq!(
                condition.simple(),
                Some((roles.as_slice(), groups.as_slice())),
                "{roles:?} {groups:?}"
            );
            // Met by the same people as before.
            for who in [
                actor(&[], &[]),
                actor(&[LEAD], &[]),
                actor(&[], &[QUALITY]),
                actor(&[DEVELOPER], &[QUALITY]),
            ] {
                let before = (roles.is_empty() && groups.is_empty())
                    || roles.iter().any(|r| who.roles.contains(r))
                    || groups.iter().any(|g| who.groups.contains(g));
                assert_eq!(met(&condition, &Ticket::default(), &who), before);
            }
        }
        // More than that is not simple: nothing would be lost silently.
        assert_eq!(all(vec![roles(&[LEAD])]).simple(), None);
        assert_eq!(any(vec![roles(&[LEAD]), roles(&[DEVELOPER])]).simple(), None);
        assert_eq!(
            any(vec![Item::Group(Condition::of(vec![LEAD], vec![]))]).simple(),
            None
        );
    }

    #[test]
    fn groups_nest_and_tell_what_is_not_met() {
        // A lead, or the assignee once the cost is known; in any case agreed.
        let agreed = field(AGREED, Operator::Equals, Value::Bool(true));
        let mine = person(Person::Assignee, PersonIs::CurrentUser);
        let known = field(COST, Operator::IsNotEmpty, Value::Null);
        let condition = all(vec![
            agreed.clone(),
            Item::Group(any(vec![
                roles(&[LEAD]),
                Item::Group(all(vec![mine.clone(), known.clone()])),
            ])),
        ]);
        let mut ticket = with(&[(AGREED, Value::Bool(true))]);
        assert!(met(&condition, &ticket, &actor(&[LEAD], &[])));
        ticket.assignee = Some(ALICE);
        // Of the "all" group inside, only what misses.
        assert_eq!(
            condition.unmet(&ticket, &actor(&[], &[])),
            Some(all(vec![Item::Group(any(vec![
                roles(&[LEAD]),
                Item::Group(all(vec![known])),
            ]))]))
        );
        ticket.fields.insert(COST, Value::Number(3.0));
        assert!(met(&condition, &ticket, &actor(&[], &[])));
        ticket.fields.remove(&AGREED);
        assert_eq!(
            condition.unmet(&ticket, &actor(&[], &[])),
            Some(all(vec![agreed]))
        );
    }

    #[test]
    fn empty_groups_ask_nothing_and_open_nothing() {
        let empty = || Item::Group(any(vec![Item::Group(all(Vec::new()))]));
        assert!(all(vec![empty()]).is_open());
        assert!(any(Vec::new()).is_open());
        assert!(met(&any(vec![empty()]), &Ticket::default(), &actor(&[], &[])));
        // Beside a test, they do not make an "any" group hold.
        let restricted = any(vec![empty(), roles(&[LEAD])]);
        assert!(!met(&restricted, &Ticket::default(), &actor(&[], &[])));
        assert!(met(&restricted, &Ticket::default(), &actor(&[LEAD], &[])));
    }

    #[test]
    fn people_are_compared_with_whoever_takes_it_or_a_member() {
        let ticket = Ticket {
            assignee: Some(ALICE),
            reporter: Some(BOB),
            ..Ticket::default()
        };
        let nobody = Ticket::default();
        for (who, is, expected, expected_nobody) in [
            (Person::Assignee, PersonIs::CurrentUser, true, false),
            (Person::Assignee, PersonIs::NotCurrentUser, false, true),
            (Person::Reporter, PersonIs::CurrentUser, false, false),
            (Person::Reporter, PersonIs::NotCurrentUser, true, true),
            (Person::Reporter, PersonIs::Member(BOB), true, false),
            (Person::Assignee, PersonIs::Member(BOB), false, false),
            (Person::Assignee, PersonIs::Somebody, true, false),
            (Person::Assignee, PersonIs::Nobody, false, true),
        ] {
            assert_eq!(holds(person(who, is), &ticket), expected, "{who:?} {is:?}");
            assert_eq!(holds(person(who, is), &nobody), expected_nobody, "{who:?} {is:?}");
        }
    }

    #[test]
    fn values_are_compared_by_their_type() {
        use Operator::{
            AtLeast, AtMost, Contains, Equals, GreaterThan, IsEmpty, IsNotEmpty, LessThan, NotContains,
            NotEquals,
        };
        let ticket = with(&[
            (COST, Value::Number(5.0)),
            (DUE, text("2027-03-31")),
            (AT, text("2027-03-31T10:00:00+02:00")),
            (TAGS, Value::List(vec![text("urgent"), text("legal")])),
            (NOTE, text("Signed by the Client")),
        ]);
        for (id, operator, value, expected) in [
            (COST, Equals, Value::Number(5.0), true),
            (COST, NotEquals, Value::Number(5.0), false),
            (COST, LessThan, Value::Number(5.0), false),
            (COST, AtMost, Value::Number(5.0), true),
            (COST, GreaterThan, Value::Number(4.5), true),
            (COST, AtLeast, Value::Number(5.5), false),
            (DUE, LessThan, text("2027-04-01"), true),
            (DUE, AtLeast, text("2027-04-01"), false),
            // The same instant in another offset.
            (AT, Equals, text("2027-03-31T08:00:00Z"), true),
            (AT, GreaterThan, text("2027-03-31T09:00:00Z"), false),
            (TAGS, Contains, text("legal"), true),
            (TAGS, NotContains, text("leg"), true),
            (NOTE, Contains, text("client"), true),
            (NOTE, NotContains, text("client"), false),
            (NOTE, IsEmpty, Value::Null, false),
            (TEAM, IsEmpty, Value::Null, true),
            (TEAM, IsNotEmpty, Value::Null, false),
            // Nothing held: different, without, and neither more nor less.
            (TEAM, Equals, text("x"), false),
            (TEAM, NotEquals, text("x"), true),
            (TEAM, NotContains, text("x"), true),
            (TEAM, LessThan, Value::Number(1.0), false),
            (TEAM, AtLeast, text("2027-01-01"), false),
            // A box never ticked is not ticked.
            (AGREED, Equals, Value::Bool(false), true),
            (AGREED, Equals, Value::Bool(true), false),
            (AGREED, NotEquals, Value::Bool(true), true),
        ] {
            assert_eq!(
                holds(field(id, operator, value.clone()), &ticket),
                expected,
                "{id} {operator:?} {value:?}"
            );
        }
    }

    #[test]
    fn sub_tasks_and_linked_tickets_are_counted_by_category() {
        use Category::{Done, InProgress, Todo};
        let subtasks = |quantifier, categories: &[Category]| {
            Item::Test(Test::Subtasks {
                quantifier,
                categories: categories.to_vec(),
            })
        };
        let blocked_by = |quantifier| {
            Item::Test(Test::Links {
                relation: Relation::BlockedBy,
                quantifier,
                categories: vec![Done],
            })
        };
        let ticket = Ticket {
            subtasks: vec![Done, InProgress],
            links: vec![(Relation::BlockedBy, Done), (Relation::RelatesTo, Todo)],
            ..Ticket::default()
        };
        assert!(!holds(subtasks(Quantifier::All, &[Done]), &ticket));
        assert!(holds(subtasks(Quantifier::All, &[Done, InProgress]), &ticket));
        assert!(holds(subtasks(Quantifier::Any, &[Done]), &ticket));
        assert!(holds(subtasks(Quantifier::None, &[Todo]), &ticket));
        assert!(!holds(subtasks(Quantifier::None, &[InProgress]), &ticket));
        // Only the links of the relation count.
        assert!(holds(blocked_by(Quantifier::All), &ticket));
        assert!(!holds(blocked_by(Quantifier::None), &ticket));
        // Without any: every one is, none is, and there is not one.
        let alone = Ticket::default();
        assert!(holds(subtasks(Quantifier::All, &[Done]), &alone));
        assert!(holds(blocked_by(Quantifier::None), &alone));
        assert!(!holds(blocked_by(Quantifier::Any), &alone));
        assert!(all(vec![blocked_by(Quantifier::Any)]).reads_related());
        assert!(!all(vec![roles(&[LEAD])]).reads_related());
    }

    #[test]
    fn a_tenant_admin_meets_what_is_asked_of_people_not_of_the_ticket() {
        let condition = all(vec![
            roles(&[LEAD]),
            person(Person::Assignee, PersonIs::CurrentUser),
            field(COST, Operator::IsNotEmpty, Value::Null),
        ]);
        assert_eq!(
            condition.unmet(&Ticket::default(), &admin()),
            Some(all(vec![field(COST, Operator::IsNotEmpty, Value::Null)]))
        );
        assert!(met(&condition, &with(&[(COST, Value::Number(1.0))]), &admin()));
    }

    #[test]
    fn without_a_ticket_only_roles_and_groups_rule_it_out() {
        let condition = all(vec![
            roles(&[LEAD]),
            person(Person::Assignee, PersonIs::CurrentUser),
            field(COST, Operator::IsNotEmpty, Value::Null),
        ]);
        assert!(condition.possible(&actor(&[LEAD], &[])));
        assert!(!condition.possible(&actor(&[DEVELOPER], &[])));
        assert!(condition.possible(&admin()));
        assert!(!condition.only_taker());
        assert!(Condition::of(vec![LEAD], vec![QUALITY]).only_taker());
    }

    #[test]
    fn a_removed_field_leaves_no_empty_group() {
        let condition = any(vec![
            roles(&[LEAD]),
            Item::Group(all(vec![Item::Group(any(vec![field(
                COST,
                Operator::IsEmpty,
                Value::Null,
            )]))])),
        ]);
        assert_eq!(condition.without_field(COST), any(vec![roles(&[LEAD])]));
        assert_eq!(condition.without_field(TEAM), condition);
    }

    fn errors(condition: &Condition) -> Vec<(String, &'static str)> {
        let number = Options::default();
        let list = Options {
            values: Some(vec![
                ListValue {
                    id: ERP,
                    labels: [("en".to_owned(), "ERP".to_owned())].into(),
                    active: true,
                    children: Vec::new(),
                },
                ListValue {
                    id: OLD,
                    labels: [("en".to_owned(), "Old".to_owned())].into(),
                    active: false,
                    children: Vec::new(),
                },
            ]),
            ..Options::default()
        };
        let several = Options {
            multiple: Some(true),
            ..Options::default()
        };
        let refs = References {
            roles: [LEAD].into(),
            groups: [QUALITY].into(),
            members: [ALICE].into(),
            fields: [
                (COST, Kind::Number, &number),
                (TEAM, Kind::SingleSelect, &list),
                (AGREED, Kind::Checkbox, &number),
                (DUE, Kind::Date, &number),
                (TAGS, Kind::Labels, &number),
                (NOTE, Kind::RichText, &number),
                (OWNERS, Kind::User, &several),
            ]
            .into_iter()
            .map(|(id, kind, options)| (id, FieldRef { kind, options }))
            .collect(),
        };
        let mut v = Violations::new();
        condition.validate(&mut v, &refs);
        v.into_result()
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|FieldError { field, code }| (field, code))
            .collect()
    }

    #[test]
    fn conditions_name_what_exists_and_compare_fitting_values() {
        let fine = all(vec![
            roles(&[LEAD]),
            person(Person::Reporter, PersonIs::Member(ALICE)),
            field(COST, Operator::AtLeast, Value::Number(1000.5)),
            field(TEAM, Operator::Equals, text(&format_uuid(ERP))),
            field(DUE, Operator::LessThan, text("2027-12-31")),
            field(TAGS, Operator::Contains, text("legal")),
            field(NOTE, Operator::Contains, text("signed")),
            field(OWNERS, Operator::Contains, text(&format_uuid(ALICE))),
        ]);
        assert_eq!(errors(&fine), []);
        let wrong = all(vec![
            roles(&[]),
            Item::Group(any(Vec::new())),
            Item::Group(any(vec![
                person(Person::Reporter, PersonIs::Member(BOB)),
                field(999, Operator::IsEmpty, Value::Null),
                field(AGREED, Operator::IsEmpty, Value::Null),
                field(COST, Operator::IsEmpty, Value::Number(1.0)),
                field(COST, Operator::Equals, Value::Null),
                field(COST, Operator::Equals, text("5")),
                field(TEAM, Operator::Equals, text(&format_uuid(OLD))),
                field(DUE, Operator::LessThan, text("31/12/2027")),
                field(OWNERS, Operator::Contains, text(&format_uuid(BOB))),
                Item::Test(Test::Subtasks {
                    quantifier: Quantifier::All,
                    categories: Vec::new(),
                }),
                Item::Test(Test::Links {
                    relation: Relation::Blocks,
                    quantifier: Quantifier::All,
                    categories: vec![Category::Done, Category::Done],
                }),
            ])),
        ]);
        let inner = |i: usize, property: &str| {
            format!("conditions.group.conditions[2].group.conditions[{i}].{property}")
        };
        assert_eq!(
            errors(&wrong),
            [
                ("conditions.group.conditions[0].roleIds".to_owned(), "required"),
                (
                    "conditions.group.conditions[1].group.conditions".to_owned(),
                    "required"
                ),
                (inner(0, "accountId"), "unknown_member"),
                (inner(1, "fieldId"), "not_found"),
                (inner(2, "operator"), "not_applicable"),
                (inner(3, "value"), "not_applicable"),
                (inner(4, "value"), "required"),
                (inner(5, "value"), "wrong_type"),
                (inner(6, "value"), "inactive_value"),
                (inner(7, "value"), "invalid_date"),
                (inner(8, "value"), "unknown_member"),
                (inner(9, "statusCategories"), "required"),
                (inner(10, "statusCategories[1]"), "duplicate"),
            ]
        );
    }

    #[test]
    fn a_test_naming_no_role_is_refused_not_read_as_open() {
        let nobody = any(vec![roles(&[])]);
        assert!(!nobody.is_open());
        assert_eq!(nobody.simple(), None);
        assert_eq!(
            errors(&nobody),
            [("conditions.group.conditions[0].roleIds".to_owned(), "required")]
        );
    }

    #[test]
    fn conditions_are_bounded() {
        let many = all(vec![roles(&[LEAD]); MAX_CONDITIONS + 1]);
        assert_eq!(errors(&many), [("conditions.group".to_owned(), "too_many")]);
        let mut deep = all(vec![roles(&[LEAD])]);
        for _ in 1..MAX_CONDITION_DEPTH {
            deep = all(vec![Item::Group(deep)]);
        }
        assert_eq!(errors(&deep), []);
        let too_deep = errors(&all(vec![Item::Group(deep)]));
        assert_eq!(too_deep.len(), 1);
        assert_eq!(too_deep[0].1, "too_deep");
    }
}
