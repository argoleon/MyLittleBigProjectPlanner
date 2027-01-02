//! Automation rules of a project configuration (P02-US03, specification §5):
//! when something happens to a ticket ([`Trigger`]) or at a set time
//! ([`Schedule`]), the actions of the rule run if the ticket meets its
//! condition, written in the query language.
//!
//! Rules run no script: their actions are the six of [`Action`]. A change a
//! rule makes may trigger others; the chain stops after [`MAX_DEPTH`]
//! changes ([`verdict`]), so that rules triggering one another never loop.

use std::collections::{BTreeMap, BTreeSet};

use crate::dates::Date;
use crate::fields::{Kind, Options, Value, ValueError, validate_value};
use crate::i18n::validate_translations;
use crate::issues::{Priority, SUMMARY_MAX_CHARS};
use crate::notifications::{RecipientKind, Rule as Recipients};
use crate::query::{Condition, Expr, Field as QueryField, Function, Query, Value as QueryValue};
use crate::transitions::COMMENT_MAX_CHARS;
use crate::validation::{FieldError, Violations};

/// Most rules of a configuration.
pub const MAX_RULES: usize = 50;
/// Most actions of a rule.
pub const MAX_ACTIONS: usize = 10;
/// Longest name, in characters, per language.
pub const NAME_MAX_CHARS: usize = 100;
/// Longest condition, in characters.
pub const CONDITION_MAX_CHARS: usize = 2_000;
/// Longest message of a notification, in characters.
pub const MESSAGE_MAX_CHARS: usize = 500;
/// How far from the day of the run a date may be set.
pub const MAX_IN_DAYS: i32 = 3_650;
/// How many changes may follow one another, each made by a rule the one
/// before triggered: the next one is not run.
pub const MAX_DEPTH: i32 = 5;
/// Most tickets a scheduled rule runs on at a time.
pub const MAX_SCHEDULED_TICKETS: usize = 500;
/// Runs a tenant gets in an hour, unless the installation says otherwise.
pub const DEFAULT_RUNS_PER_HOUR: u32 = 2_000;
/// How long the log keeps a run, in days.
pub const LOG_DAYS: i32 = 30;

/// A field of a ticket a rule watches or sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TicketField {
    Summary,
    Description,
    Priority,
    Assignee,
    StartDate,
    DueDate,
    /// A field of the configuration.
    Custom(u128),
}

impl TicketField {
    /// The fields every ticket has.
    pub const SYSTEM: [Self; 6] = [
        Self::Summary,
        Self::Description,
        Self::Priority,
        Self::Assignee,
        Self::StartDate,
        Self::DueDate,
    ];

    /// The name of a field every ticket has, as in the outbox; none for a
    /// field of the configuration.
    pub const fn name(self) -> Option<&'static str> {
        match self {
            Self::Summary => Some("summary"),
            Self::Description => Some("description"),
            Self::Priority => Some("priority"),
            Self::Assignee => Some("assigneeId"),
            Self::StartDate => Some("startDate"),
            Self::DueDate => Some("dueDate"),
            Self::Custom(_) => None,
        }
    }

    pub fn of_name(raw: &str) -> Option<Self> {
        Self::SYSTEM.into_iter().find(|f| f.name() == Some(raw))
    }
}

/// How often a scheduled rule runs; in the time zone of the tenant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frequency {
    Daily,
    /// On these days, from 1 (Monday) to 7 (Sunday).
    Weekly(Vec<u8>),
    /// On this day of the month, its last day in a shorter month.
    Monthly(u8),
}

/// When a scheduled rule runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    pub frequency: Frequency,
    /// Minutes after midnight.
    pub minute: u16,
}

impl Schedule {
    /// Whether it runs on `date`.
    pub fn falls_on(&self, date: Date) -> bool {
        match &self.frequency {
            Frequency::Daily => true,
            Frequency::Weekly(days) => days
                .iter()
                .any(|day| usize::from(*day) == date.weekday().index() + 1),
            Frequency::Monthly(day) => {
                let (_, _, today) = date.ymd();
                let (_, _, tomorrow) = date.add_days(1).ymd();
                let last = tomorrow == 1;
                today == u32::from(*day) || (last && today < u32::from(*day))
            }
        }
    }

    /// The day whose run is due at `minute` of `today`, if any: today once
    /// its time came, else yesterday (a worker stopped around midnight).
    pub fn due(&self, today: Date, minute: u16) -> Option<Date> {
        if self.falls_on(today) && minute >= self.minute {
            return Some(today);
        }
        let yesterday = today.add_days(-1);
        self.falls_on(yesterday).then_some(yesterday)
    }
}

/// What starts a rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trigger {
    Created,
    /// One of these fields changed; any when empty.
    FieldChanged(Vec<TicketField>),
    /// A transition led to one of these statuses; any when empty.
    Transitioned(Vec<u128>),
    Commented,
    Scheduled(Schedule),
}

impl Trigger {
    pub const fn kind(&self) -> TriggerKind {
        match self {
            Self::Created => TriggerKind::Created,
            Self::FieldChanged(_) => TriggerKind::FieldChanged,
            Self::Transitioned(_) => TriggerKind::Transitioned,
            Self::Commented => TriggerKind::Commented,
            Self::Scheduled(_) => TriggerKind::Scheduled,
        }
    }

    /// Whether `happened` starts it.
    pub fn matches(&self, happened: &Happened) -> bool {
        match (self, happened) {
            (Self::Created, Happened::Created) | (Self::Commented, Happened::Commented) => true,
            (Self::FieldChanged(watched), Happened::Changed { fields, .. }) => {
                !fields.is_empty() && (watched.is_empty() || watched.iter().any(|f| fields.contains(f)))
            }
            (
                Self::Transitioned(to),
                Happened::Changed {
                    status: Some(status), ..
                },
            ) => to.is_empty() || to.contains(status),
            _ => false,
        }
    }
}

/// The kind of a trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerKind {
    Created,
    FieldChanged,
    Transitioned,
    Commented,
    Scheduled,
}

impl TriggerKind {
    pub const ALL: [Self; 5] = [
        Self::Created,
        Self::FieldChanged,
        Self::Transitioned,
        Self::Commented,
        Self::Scheduled,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::FieldChanged => "field_changed",
            Self::Transitioned => "transitioned",
            Self::Commented => "commented",
            Self::Scheduled => "scheduled",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == raw)
    }
}

/// What happened to a ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Happened {
    Created,
    /// These fields changed, and its status if a transition did it.
    Changed {
        fields: Vec<TicketField>,
        status: Option<u128>,
    },
    Commented,
}

/// Whom a rule assigns a ticket to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Assignee {
    /// Whoever made the change that started the rule.
    Author,
    Reporter,
    Member(u128),
    Nobody,
}

/// What a field is given.
#[derive(Debug, Clone, PartialEq)]
pub enum NewValue {
    Clear,
    Value(Value),
    /// A date, this many days from the day of the run.
    InDays(i32),
}

/// Where a ticket a rule creates goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Under the ticket of the rule.
    Under,
    /// In its project, linked to it (relates to).
    Linked,
    /// In its project, on its own.
    Alone,
}

/// What a rule does.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    SetField {
        field: TicketField,
        value: NewValue,
    },
    /// Takes the transition that leads to this status.
    Transition {
        to: u128,
    },
    Assign(Assignee),
    Comment {
        text: String,
        public: bool,
    },
    CreateTicket {
        issue_type: u128,
        summary: String,
        description: Option<String>,
        place: Place,
    },
    Notify {
        recipients: Recipients,
        message: String,
    },
}

impl Action {
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::SetField {
                value: NewValue::Clear,
                ..
            } => "clear_field",
            Self::SetField { .. } => "set_field",
            Self::Transition { .. } => "transition",
            Self::Assign(_) => "assign",
            Self::Comment { .. } => "comment",
            Self::CreateTicket { .. } => "create_ticket",
            Self::Notify { .. } => "notify",
        }
    }
}

/// A rule.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub name: BTreeMap<String, String>,
    pub trigger: Trigger,
    /// A filter of the query language the ticket must match; empty: none.
    pub condition: String,
    /// In the order they run.
    pub actions: Vec<Action>,
}

/// A field of the configuration, as a rule may name it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FieldRef<'a> {
    /// Its name in the query language.
    pub name: &'a str,
    pub kind: Kind,
    pub options: &'a Options,
}

/// What the rules may name, in the configuration and the tenant.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct References<'a> {
    pub fields: BTreeMap<u128, FieldRef<'a>>,
    pub statuses: BTreeSet<u128>,
    /// The issue types, and whether each is a sub-task.
    pub types: BTreeMap<u128, bool>,
    pub roles: BTreeSet<u128>,
    pub groups: BTreeSet<u128>,
    /// Active members.
    pub members: BTreeSet<u128>,
}

/// `rule` checked against `refs`: every error at once, by its path in the
/// request. Checked again when its configuration is published, whose
/// fields, statuses and types may have changed since.
pub fn validate(rule: &Rule, refs: &References<'_>) -> Result<(), Vec<FieldError>> {
    let mut v = Violations::new();
    if let Err(errors) = validate_translations("nameTranslations", &rule.name, NAME_MAX_CHARS) {
        for e in errors {
            v.add(e.field, e.code);
        }
    }
    trigger_errors(&mut v, &rule.trigger, refs);
    let scheduled = rule.trigger.kind() == TriggerKind::Scheduled;
    if scheduled && rule.condition.trim().is_empty() {
        // It would run on every ticket, every time.
        v.add("condition", "required");
    }
    if let Some(code) = condition_error(&rule.condition, refs) {
        v.add("condition", code);
    }
    if rule.actions.is_empty() {
        v.add("actions", "required");
    } else if rule.actions.len() > MAX_ACTIONS {
        v.add("actions", "too_many");
    }
    for (i, action) in rule.actions.iter().enumerate() {
        action_errors(&mut v, &format!("actions[{i}]"), action, scheduled, refs);
    }
    v.into_result()
}

fn trigger_errors(v: &mut Violations, trigger: &Trigger, refs: &References<'_>) {
    match trigger {
        Trigger::Created | Trigger::Commented => {}
        Trigger::FieldChanged(fields) => {
            for (i, field) in fields.iter().enumerate() {
                let TicketField::Custom(id) = field else {
                    continue;
                };
                match refs.fields.get(id) {
                    None => v.add(format!("trigger.fields[{i}]"), "not_found"),
                    // Nobody changes it: what it is calculated from changes.
                    Some(field) if field.options.is_calculated() => {
                        v.add(format!("trigger.fields[{i}]"), ValueError::Calculated.code());
                    }
                    Some(_) => {}
                }
            }
        }
        Trigger::Transitioned(statuses) => {
            for (i, status) in statuses.iter().enumerate() {
                if !refs.statuses.contains(status) {
                    v.add(format!("trigger.statusIds[{i}]"), "not_found");
                }
            }
        }
        Trigger::Scheduled(schedule) => {
            if schedule.minute >= 24 * 60 {
                v.add("trigger.time", "invalid");
            }
            match &schedule.frequency {
                Frequency::Daily => {}
                Frequency::Weekly(days) if days.is_empty() => v.add("trigger.weekdays", "required"),
                Frequency::Weekly(days) => {
                    if days.iter().any(|d| !(1..=7).contains(d)) {
                        v.add("trigger.weekdays", "out_of_range");
                    }
                }
                Frequency::Monthly(day) => {
                    if !(1..=31).contains(day) {
                        v.add("trigger.day", "out_of_range");
                    }
                }
            }
        }
    }
}

/// Why `text` is no condition of a rule, if so: not a query, naming the
/// member who runs it (nobody does) or a field the configuration lacks.
pub fn condition_error(text: &str, refs: &References<'_>) -> Option<&'static str> {
    if text.trim().is_empty() {
        return None;
    }
    if text.chars().count() > CONDITION_MAX_CHARS {
        return Some("too_long");
    }
    let Ok(query) = crate::query::parse(text) else {
        return Some("invalid_query");
    };
    let named = named_in(&query);
    if named.current_user {
        return Some("current_user");
    }
    let known: BTreeSet<&str> = refs.fields.values().map(|f| f.name).collect();
    named
        .fields
        .iter()
        .any(|name| !known.contains(name.as_str()))
        .then_some("unknown_field")
}

/// What a query names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Named {
    /// `currentUser()`.
    pub current_user: bool,
    /// The fields of the configuration.
    pub fields: BTreeSet<String>,
}

/// What the filter of `query` names.
pub fn named_in(query: &Query) -> Named {
    fn walk(expr: &Expr, named: &mut Named) {
        match expr {
            Expr::And(left, right) | Expr::Or(left, right) => {
                walk(left, named);
                walk(right, named);
            }
            Expr::Not(inner) => walk(inner, named),
            Expr::Clause(clause) => {
                if let QueryField::Custom(name) = &clause.field {
                    named.fields.insert(name.clone());
                }
                let values: &[QueryValue] = match &clause.condition {
                    Condition::Compare(_, value) => std::slice::from_ref(value),
                    Condition::In { values, .. } => values,
                    Condition::Contains { .. } | Condition::Empty { .. } => &[],
                };
                named.current_user |= values
                    .iter()
                    .any(|value| matches!(value, QueryValue::Function(Function::CurrentUser)));
            }
        }
    }
    let mut named = Named::default();
    if let Some(filter) = &query.filter {
        walk(filter, &mut named);
    }
    named
}

fn action_errors(v: &mut Violations, path: &str, action: &Action, scheduled: bool, refs: &References<'_>) {
    match action {
        Action::SetField { field, value } => set_errors(v, path, *field, value, refs),
        Action::Transition { to } => {
            if !refs.statuses.contains(to) {
                v.add(format!("{path}.statusId"), "not_found");
            }
        }
        // Nobody made a change.
        Action::Assign(Assignee::Author) if scheduled => {
            v.add(format!("{path}.assignTo"), "not_applicable");
        }
        Action::Assign(Assignee::Member(member)) => {
            if !refs.members.contains(member) {
                v.add(format!("{path}.accountId"), "unknown_member");
            }
        }
        Action::Assign(_) => {}
        Action::Comment { text, .. } => text_error(v, format!("{path}.text"), text, COMMENT_MAX_CHARS),
        Action::CreateTicket {
            issue_type,
            summary,
            description,
            place,
        } => {
            match refs.types.get(issue_type) {
                None => v.add(format!("{path}.typeId"), "not_found"),
                // A sub-task sits under a ticket.
                Some(true) if *place != Place::Under => v.add(format!("{path}.place"), "not_applicable"),
                Some(_) => {}
            }
            text_error(v, format!("{path}.summary"), summary, SUMMARY_MAX_CHARS);
            if let Some(description) = description
                && description.chars().count() > COMMENT_MAX_CHARS
            {
                v.add(format!("{path}.description"), "too_long");
            }
        }
        Action::Notify { recipients, message } => {
            if recipients.is_off() {
                v.add(format!("{path}.recipients"), "required");
            }
            for (i, kind) in recipients.kinds.iter().enumerate() {
                if *kind == RecipientKind::Mentioned {
                    v.add(format!("{path}.recipients.recipientKinds[{i}]"), "not_applicable");
                }
            }
            let mut unknown = |name: &str, ids: &[u128], known: &BTreeSet<u128>, code| {
                for (i, id) in ids.iter().enumerate() {
                    if !known.contains(id) {
                        v.add(format!("{path}.recipients.{name}[{i}]"), code);
                    }
                }
            };
            unknown("roleIds", &recipients.roles, &refs.roles, "not_found");
            unknown("groupIds", &recipients.groups, &refs.groups, "not_found");
            unknown(
                "accountIds",
                &recipients.accounts,
                &refs.members,
                "unknown_member",
            );
            text_error(v, format!("{path}.message"), message, MESSAGE_MAX_CHARS);
        }
    }
}

fn text_error(v: &mut Violations, path: String, text: &str, max: usize) {
    if text.trim().is_empty() {
        v.add(path, "required");
    } else if text.trim().chars().count() > max {
        v.add(path, "too_long");
    }
}

fn set_errors(v: &mut Violations, path: &str, field: TicketField, value: &NewValue, refs: &References<'_>) {
    let custom = match field {
        // Texts are the members'; people are assigned (`Action::Assign`).
        TicketField::Summary | TicketField::Description | TicketField::Assignee => {
            v.add(format!("{path}.field"), "not_applicable");
            return;
        }
        TicketField::Priority => {
            let known =
                matches!(value, NewValue::Value(Value::Text(text)) if Priority::parse(text).is_some());
            if !known {
                v.add(format!("{path}.value"), "invalid");
            }
            return;
        }
        TicketField::StartDate | TicketField::DueDate => None,
        TicketField::Custom(id) => match refs.fields.get(&id) {
            None => {
                v.add(format!("{path}.field"), "not_found");
                return;
            }
            Some(field) if field.options.is_calculated() => {
                v.add(format!("{path}.field"), ValueError::Calculated.code());
                return;
            }
            Some(field) => Some(field),
        },
    };
    match value {
        NewValue::Clear => {}
        NewValue::InDays(days) => {
            if custom.is_some_and(|f| f.kind != Kind::Date) {
                v.add(format!("{path}.inDays"), "not_applicable");
            } else if days.abs() > MAX_IN_DAYS {
                v.add(format!("{path}.inDays"), "out_of_range");
            }
        }
        NewValue::Value(value) if value.is_empty() => v.add(format!("{path}.value"), "required"),
        NewValue::Value(value) => {
            let options = Options::default();
            let (kind, options) = custom.map_or((Kind::Date, &options), |f| (f.kind, f.options));
            if let Err(error) = validate_value(kind, options, value, None) {
                v.add(format!("{path}.value"), error.code());
            }
        }
    }
}

/// `text` with what it names of the ticket: `{ticket}` its key, `{title}`
/// its summary. Anything else stays as written.
pub fn fill(text: &str, ticket: &str, title: &str) -> String {
    // One pass: a summary holding `{ticket}` is not filled again.
    let mut filled = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('{') {
        let (before, from) = rest.split_at(at);
        filled.push_str(before);
        if let Some(after) = from.strip_prefix("{ticket}") {
            filled.push_str(ticket);
            rest = after;
        } else if let Some(after) = from.strip_prefix("{title}") {
            filled.push_str(title);
            rest = after;
        } else {
            filled.push('{');
            rest = from.strip_prefix('{').unwrap_or_default();
        }
    }
    filled.push_str(rest);
    filled
}

/// Whether a rule whose condition holds runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Run,
    /// The change came at the end of a chain of rules: a likely loop.
    Looping,
    /// The tenant had all its runs of the hour.
    OverLimit,
}

/// What to do of a rule started by a change `depth` rules away from the one
/// a person made (0: that one), in a tenant that had `runs` of its `limit`
/// runs in the last hour.
pub const fn verdict(depth: i32, runs: i64, limit: u32) -> Verdict {
    if depth >= MAX_DEPTH {
        Verdict::Looping
    } else if runs >= limit as i64 {
        Verdict::OverLimit
    } else {
        Verdict::Run
    }
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Done,
    /// An action could not be done: none of them was.
    Failed,
    /// Not run: [`Verdict::Looping`].
    Stopped,
    /// Not run: [`Verdict::OverLimit`].
    Limited,
}

impl Status {
    pub const ALL: [Self; 4] = [Self::Done, Self::Failed, Self::Stopped, Self::Limited];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
            Self::Limited => "limited",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCORE: u128 = 1;
    const DAY: u128 = 2;
    const DONE: u128 = 10;
    const TASK: u128 = 20;
    const SUBTASK: u128 = 21;
    const ANA: u128 = 30;

    fn refs(options: &Options) -> References<'_> {
        let field = |name, kind| FieldRef { name, kind, options };
        References {
            fields: BTreeMap::from([
                (SCORE, field("score", Kind::Number)),
                (DAY, field("day", Kind::Date)),
            ]),
            statuses: BTreeSet::from([DONE]),
            types: BTreeMap::from([(TASK, false), (SUBTASK, true)]),
            roles: BTreeSet::from([40]),
            groups: BTreeSet::from([50]),
            members: BTreeSet::from([ANA]),
        }
    }

    fn rule(trigger: Trigger, condition: &str, actions: Vec<Action>) -> Rule {
        Rule {
            name: BTreeMap::from([("en".to_owned(), "Close".to_owned())]),
            trigger,
            condition: condition.to_owned(),
            actions,
        }
    }

    fn comment(text: &str) -> Action {
        Action::Comment {
            text: text.to_owned(),
            public: false,
        }
    }

    fn errors(rule: &Rule) -> Vec<(String, &'static str)> {
        let options = Options::default();
        validate(rule, &refs(&options))
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|e| (e.field, e.code))
            .collect()
    }

    fn of_actions(actions: Vec<Action>) -> Vec<(String, &'static str)> {
        errors(&rule(Trigger::Created, "", actions))
    }

    fn named(path: &str, code: &'static str) -> Vec<(String, &'static str)> {
        vec![(path.to_owned(), code)]
    }

    #[test]
    fn a_rule_naming_what_exists_is_accepted() {
        let set = |field, value| Action::SetField { field, value };
        let create = |issue_type, place| Action::CreateTicket {
            issue_type,
            summary: "Check {ticket}".to_owned(),
            description: None,
            place,
        };
        let accepted = rule(
            Trigger::FieldChanged(vec![TicketField::Priority, TicketField::Custom(SCORE)]),
            "score > 3 AND status = done",
            vec![
                set(
                    TicketField::Priority,
                    NewValue::Value(Value::Text("high".to_owned())),
                ),
                set(TicketField::Custom(SCORE), NewValue::Value(Value::Number(4.0))),
                set(TicketField::DueDate, NewValue::InDays(7)),
                set(TicketField::Custom(DAY), NewValue::InDays(-1)),
                set(TicketField::StartDate, NewValue::Clear),
                Action::Transition { to: DONE },
                Action::Assign(Assignee::Author),
                create(SUBTASK, Place::Under),
                create(TASK, Place::Linked),
                Action::Notify {
                    recipients: Recipients {
                        kinds: vec![RecipientKind::Reporter],
                        accounts: vec![ANA],
                        ..Recipients::default()
                    },
                    message: "Look".to_owned(),
                },
            ],
        );
        assert_eq!(errors(&accepted), []);
    }

    #[test]
    fn a_rule_needs_a_name_and_actions_within_bounds() {
        let mut empty = rule(Trigger::Created, "", Vec::new());
        empty.name.clear();
        assert_eq!(
            errors(&empty),
            [
                ("nameTranslations".to_owned(), "required"),
                ("actions".to_owned(), "required")
            ]
        );
        let many = vec![comment("x"); MAX_ACTIONS + 1];
        assert_eq!(of_actions(many), named("actions", "too_many"));
    }

    #[test]
    fn a_trigger_names_what_the_configuration_has() {
        let of = |trigger| errors(&rule(trigger, "", vec![comment("x")]));
        assert_eq!(
            of(Trigger::FieldChanged(vec![
                TicketField::Summary,
                TicketField::Custom(9)
            ])),
            named("trigger.fields[1]", "not_found")
        );
        assert_eq!(
            of(Trigger::Transitioned(vec![DONE, 11])),
            named("trigger.statusIds[1]", "not_found")
        );
        let at = |frequency, minute| {
            errors(&rule(
                Trigger::Scheduled(Schedule { frequency, minute }),
                "status = done",
                vec![comment("x")],
            ))
        };
        assert_eq!(at(Frequency::Daily, 1_439), []);
        assert_eq!(at(Frequency::Daily, 1_440), named("trigger.time", "invalid"));
        assert_eq!(
            at(Frequency::Weekly(Vec::new()), 0),
            named("trigger.weekdays", "required")
        );
        assert_eq!(
            at(Frequency::Weekly(vec![1, 8]), 0),
            named("trigger.weekdays", "out_of_range")
        );
        assert_eq!(at(Frequency::Monthly(0), 0), named("trigger.day", "out_of_range"));
    }

    #[test]
    fn a_calculated_field_is_read_but_neither_watched_nor_set() {
        let options = Options {
            formula: Some("1".to_owned()),
            ..Options::default()
        };
        let field = TicketField::Custom(SCORE);
        let set = Action::SetField {
            field,
            value: NewValue::Clear,
        };
        let refused = validate(
            &rule(Trigger::FieldChanged(vec![field]), "score > 3", vec![set]),
            &refs(&options),
        )
        .expect_err("refused");
        let refused: Vec<_> = refused.into_iter().map(|e| (e.field, e.code)).collect();
        assert_eq!(
            refused,
            [
                named("trigger.fields[0]", "calculated"),
                named("actions[0].field", "calculated")
            ]
            .concat()
        );
    }

    #[test]
    fn a_condition_is_a_query_nobody_runs() {
        let options = Options::default();
        let refs = refs(&options);
        let error = |text: &str| condition_error(text, &refs);
        assert_eq!(error("  "), None);
        assert_eq!(error("NOT (priority = high OR score IN (1, 2))"), None);
        assert_eq!(error("priority ="), Some("invalid_query"));
        assert_eq!(error("assignee = currentUser()"), Some("current_user"));
        assert_eq!(
            error("status = done OR NOT reporter = currentUser()"),
            Some("current_user")
        );
        assert_eq!(error("weight > 3"), Some("unknown_field"));
        assert_eq!(
            error(&format!("text ~ \"{}\"", "a".repeat(2_000))),
            Some("too_long")
        );
    }

    #[test]
    fn an_action_names_what_exists_and_gives_what_fits() {
        let set = |field, value| of_actions(vec![Action::SetField { field, value }]);
        let text = |text: &str| NewValue::Value(Value::Text(text.to_owned()));
        assert_eq!(
            set(TicketField::Summary, text("x")),
            named("actions[0].field", "not_applicable")
        );
        assert_eq!(
            set(TicketField::Custom(9), NewValue::Clear),
            named("actions[0].field", "not_found")
        );
        assert_eq!(
            set(TicketField::Priority, text("urgent")),
            named("actions[0].value", "invalid")
        );
        // A ticket always has a priority.
        assert_eq!(
            set(TicketField::Priority, NewValue::Clear),
            named("actions[0].value", "invalid")
        );
        assert_eq!(
            set(TicketField::Custom(SCORE), text("much"))
                .first()
                .map(|e| e.0.as_str()),
            Some("actions[0].value")
        );
        assert_eq!(
            set(TicketField::Custom(SCORE), NewValue::InDays(1)),
            named("actions[0].inDays", "not_applicable")
        );
        assert_eq!(
            set(TicketField::DueDate, NewValue::InDays(MAX_IN_DAYS + 1)),
            named("actions[0].inDays", "out_of_range")
        );
        assert_eq!(
            set(TicketField::Custom(SCORE), NewValue::Value(Value::Null)),
            named("actions[0].value", "required")
        );
    }

    #[test]
    fn every_wrong_action_is_named() {
        let create = |issue_type, summary: &str, description, place| Action::CreateTicket {
            issue_type,
            summary: summary.to_owned(),
            description,
            place,
        };
        let long = "d".repeat(COMMENT_MAX_CHARS + 1);
        assert_eq!(
            of_actions(vec![
                Action::Transition { to: 11 },
                Action::Assign(Assignee::Member(31)),
                comment(" "),
                create(SUBTASK, "", Some(long), Place::Alone),
                create(22, "x", None, Place::Alone),
            ]),
            [
                ("actions[0].statusId".to_owned(), "not_found"),
                ("actions[1].accountId".to_owned(), "unknown_member"),
                ("actions[2].text".to_owned(), "required"),
                ("actions[3].place".to_owned(), "not_applicable"),
                ("actions[3].summary".to_owned(), "required"),
                ("actions[3].description".to_owned(), "too_long"),
                ("actions[4].typeId".to_owned(), "not_found"),
            ]
        );
    }

    #[test]
    fn a_notification_goes_to_someone_who_exists() {
        let notify = |recipients| {
            of_actions(vec![Action::Notify {
                recipients,
                message: "Look".to_owned(),
            }])
        };
        assert_eq!(
            notify(Recipients::default()),
            named("actions[0].recipients", "required")
        );
        assert_eq!(
            notify(Recipients {
                kinds: vec![RecipientKind::Mentioned],
                roles: vec![40, 41],
                groups: vec![51],
                accounts: vec![31],
            }),
            [
                (
                    "actions[0].recipients.recipientKinds[0]".to_owned(),
                    "not_applicable"
                ),
                ("actions[0].recipients.roleIds[1]".to_owned(), "not_found"),
                ("actions[0].recipients.groupIds[0]".to_owned(), "not_found"),
                ("actions[0].recipients.accountIds[0]".to_owned(), "unknown_member"),
            ]
        );
    }

    #[test]
    fn nobody_made_a_change_on_a_schedule() {
        let daily = Trigger::Scheduled(Schedule {
            frequency: Frequency::Daily,
            minute: 480,
        });
        assert_eq!(
            errors(&rule(
                daily.clone(),
                "status = done",
                vec![Action::Assign(Assignee::Author)]
            )),
            named("actions[0].assignTo", "not_applicable")
        );
        // Nor is there a ticket: it needs to be told which.
        assert_eq!(
            errors(&rule(daily, " ", vec![comment("x")])),
            named("condition", "required")
        );
    }

    #[test]
    fn a_trigger_answers_to_its_change_only() {
        let changed = |fields: &[TicketField], status| Happened::Changed {
            fields: fields.to_vec(),
            status,
        };
        let any = Trigger::FieldChanged(Vec::new());
        let priority = Trigger::FieldChanged(vec![TicketField::Priority]);
        assert!(any.matches(&changed(&[TicketField::Summary], None)));
        // A transition alone changes no field; one that assigns does.
        assert!(!any.matches(&changed(&[], Some(DONE))));
        assert!(any.matches(&changed(&[TicketField::Assignee], Some(DONE))));
        assert!(priority.matches(&changed(&[TicketField::Summary, TicketField::Priority], None)));
        assert!(!priority.matches(&changed(&[TicketField::Summary], None)));
        assert!(!priority.matches(&Happened::Created));

        let to_done = Trigger::Transitioned(vec![DONE]);
        assert!(Trigger::Transitioned(Vec::new()).matches(&changed(&[], Some(DONE))));
        assert!(to_done.matches(&changed(&[TicketField::Assignee], Some(DONE))));
        assert!(!to_done.matches(&changed(&[], Some(11))));
        assert!(!to_done.matches(&changed(&[TicketField::Assignee], None)));

        assert!(Trigger::Created.matches(&Happened::Created));
        assert!(Trigger::Commented.matches(&Happened::Commented));
        assert!(!Trigger::Commented.matches(&Happened::Created));
    }

    #[test]
    fn a_schedule_is_due_once_its_time_came() {
        let date = |text: &str| Date::parse(text).unwrap();
        // 2027-01-04 is a Monday.
        let mondays = Schedule {
            frequency: Frequency::Weekly(vec![1]),
            minute: 480,
        };
        assert_eq!(mondays.due(date("2027-01-04"), 479), None);
        assert_eq!(mondays.due(date("2027-01-04"), 480), Some(date("2027-01-04")));
        // A worker stopped since catches up the day after, no later.
        assert_eq!(mondays.due(date("2027-01-05"), 10), Some(date("2027-01-04")));
        assert_eq!(mondays.due(date("2027-01-06"), 10), None);

        let last = Schedule {
            frequency: Frequency::Monthly(31),
            minute: 0,
        };
        assert!(last.falls_on(date("2027-02-28")));
        assert!(!last.falls_on(date("2027-02-27")));
        assert!(last.falls_on(date("2027-03-31")));
        assert!(!last.falls_on(date("2027-03-30")));
        let daily = Schedule {
            frequency: Frequency::Daily,
            minute: 60,
        };
        assert_eq!(daily.due(date("2027-01-04"), 59), Some(date("2027-01-03")));
    }

    #[test]
    fn a_text_names_its_ticket() {
        assert_eq!(fill("{ticket}: {title}", "PLAT-1", "Door"), "PLAT-1: Door");
        // Only once, whatever the summary holds.
        assert_eq!(fill("{title}!", "PLAT-1", "{ticket}"), "{ticket}!");
        assert_eq!(fill("{other} {", "PLAT-1", "Door"), "{other} {");
    }

    #[test]
    fn a_chain_of_rules_stops_and_the_tenant_has_a_limit() {
        assert_eq!(verdict(0, 0, 10), Verdict::Run);
        assert_eq!(verdict(MAX_DEPTH - 1, 9, 10), Verdict::Run);
        assert_eq!(verdict(MAX_DEPTH, 0, 10), Verdict::Looping);
        assert_eq!(verdict(0, 10, 10), Verdict::OverLimit);
    }

    #[test]
    fn names_read_back() {
        for kind in TriggerKind::ALL {
            assert_eq!(TriggerKind::parse(kind.as_str()), Some(kind));
        }
        for status in Status::ALL {
            assert_eq!(Status::parse(status.as_str()), Some(status));
        }
        for field in TicketField::SYSTEM {
            assert_eq!(field.name().and_then(TicketField::of_name), Some(field));
        }
    }
}
