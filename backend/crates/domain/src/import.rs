//! Imports from another tool, Jira or OpenProject (specification §21, P01): the
//! source-neutral description of what a source holds, the mapping of its
//! types, statuses, fields, priorities and people to those of a project
//! configuration, and what each ticket becomes with it.
//!
//! A reader (one per source, in `infra`) turns the source's answers into
//! this model; everything after it is shared. [`propose`] suggests a
//! mapping, [`validate`] checks the one the admin chose, and [`prepare`]
//! gives the ticket to create, with what could not be kept. The dry run and
//! the import both go through [`prepare`]: the report says what will happen.

use std::collections::{BTreeMap, BTreeSet};

use crate::fields::{self, FIELD_LABEL_MAX_CHARS, Kind, ListValue, MAX_VALUES, Options, Value};
use crate::issue_types::{TypeNode, is_key};
use crate::issues::{Parent, Priority, SUMMARY_MAX_CHARS};
use crate::links::{NewParent, ParentError, Relation, validate_parent};
use crate::validation::{FieldError, Violations};
use crate::workflows::Category;

/// Most projects read by one import.
pub const MAX_PROJECTS: usize = 20;

/// A connection to a source, as an admin writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionInput {
    pub name: String,
    /// Address of the site, without a final slash.
    pub site: String,
    pub login: String,
    pub token: Option<String>,
}

impl ConnectionInput {
    /// Checks it. `needs_token`: on creation, or for another site or login.
    /// `allow_http`: plain-HTTP sites, for development and tests only.
    pub fn validate(&self, needs_token: bool, allow_http: bool) -> Result<(), Vec<FieldError>> {
        let mut v = Violations::new();
        for (field, text, max) in [("name", &self.name, 100), ("login", &self.login, 320)] {
            if text.trim().is_empty() {
                v.add(field, "required");
            } else if text.chars().count() > max {
                v.add(field, "too_long");
            }
        }
        // A colon would end the login in the credentials sent.
        if self.login.contains(':') || self.login.contains(char::is_control) {
            v.add("login", "format");
        }
        if self.site.is_empty() {
            v.add("site", "required");
        } else if self.site.len() > 500 || !crate::oidc::is_issuer_url(&self.site, allow_http) {
            v.add("site", "format");
        }
        match self.token.as_deref() {
            None if needs_token => v.add("token", "required"),
            Some("") => v.add("token", "required"),
            Some(token) if token.len() > 4000 || token.contains(char::is_control) => {
                v.add("token", "format");
            }
            _ => {}
        }
        v.into_result()
    }
}

/// Labels by language, as configurations hold them.
pub type Labels = BTreeMap<String, String>;

// --- The source ------------------------------------------------------------

/// A status of the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceStatus {
    pub id: String,
    pub name: String,
    pub category: Category,
}

/// A type of ticket of the source, with the statuses its tickets have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceType {
    pub id: String,
    pub name: String,
    pub is_subtask: bool,
    pub statuses: Vec<SourceStatus>,
}

/// A value of a list of the source, with those under it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceChoice {
    pub name: String,
    pub children: Vec<String>,
}

/// A field that tickets of the source fill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceField {
    pub id: String,
    pub name: String,
    /// The type of field that holds its values; none when this version has
    /// no such type.
    pub kind: Option<Kind>,
    /// The values its tickets have, for a list.
    pub choices: Vec<SourceChoice>,
}

/// Someone the tickets of the source name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcePerson {
    pub id: String,
    pub name: String,
    /// Sources may hide it.
    pub email: Option<String>,
}

/// What the tickets read use: the mapping covers it, nothing more.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    pub types: Vec<SourceType>,
    pub fields: Vec<SourceField>,
    pub priorities: Vec<String>,
    pub people: Vec<SourcePerson>,
}

/// The value of a field of the source.
#[derive(Debug, Clone, PartialEq)]
pub enum SourceValue {
    Text(String),
    Number(f64),
    /// `2027-01-31`.
    Date(String),
    /// RFC 3339.
    DateTime(String),
    /// The names of list values or labels.
    Names(Vec<String>),
    /// A value of a list and the one under it.
    Path(Vec<String>),
    /// Identifiers of people of the source.
    People(Vec<String>),
    /// Ticked or not.
    Flag(bool),
}

/// A ticket of the source.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceTicket<'a> {
    pub type_id: &'a str,
    pub status_id: &'a str,
    pub summary: &'a str,
    pub priority: Option<&'a str>,
    pub reporter: Option<&'a str>,
    pub assignee: Option<&'a str>,
    pub due_date: Option<&'a str>,
    pub fields: &'a BTreeMap<String, SourceValue>,
    /// It has a parent at the source.
    pub has_parent: bool,
    /// That parent here, when it is imported.
    pub parent: Option<Parent>,
}

// --- The target configuration ----------------------------------------------

/// A status of the target configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetStatus<'a> {
    pub id: u128,
    pub key: &'a str,
    pub labels: &'a Labels,
    pub category: Category,
}

/// A type of the target configuration, with the statuses of its workflow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetType<'a> {
    pub id: u128,
    pub key: &'a str,
    pub labels: &'a Labels,
    pub is_subtask: bool,
    pub statuses: Vec<TargetStatus<'a>>,
}

/// A field of the target configuration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TargetField<'a> {
    pub id: u128,
    pub key: &'a str,
    pub labels: &'a Labels,
    pub kind: Kind,
    pub options: &'a Options,
}

// --- The mapping -----------------------------------------------------------

/// Where the values of a field of the source go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldTarget {
    /// Nowhere: the report says so.
    Ignore,
    /// The start date of the ticket.
    StartDate,
    /// The field of the configuration.
    Field(u128),
    /// A field of this name and type, added to the configuration when the
    /// import starts.
    Create,
}

/// The type a type of the source becomes, and its statuses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TypeTarget {
    /// None until chosen.
    pub type_id: Option<u128>,
    pub statuses: BTreeMap<String, u128>,
}

/// How the source translates, by identifier of the source.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mapping {
    pub types: BTreeMap<String, TypeTarget>,
    pub fields: BTreeMap<String, FieldTarget>,
    /// By name: sources have no other stable identity for them.
    pub priorities: BTreeMap<String, Priority>,
    /// Those with an account; the others are left out of it.
    pub people: BTreeMap<String, u128>,
}

/// `name` as names are compared: lowercase, words apart by one space.
pub fn normalized(name: &str) -> String {
    name.split(|c: char| c.is_whitespace() || c == '-' || c == '_')
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_named(name: &str, key: &str, labels: &Labels) -> bool {
    let name = normalized(name);
    normalized(key) == name || labels.values().any(|label| normalized(label) == name)
}

fn propose_type<'a, 'b>(source: &SourceType, targets: &'b [TargetType<'a>]) -> Option<&'b TargetType<'a>> {
    let same = targets
        .iter()
        .find(|t| t.is_subtask == source.is_subtask && is_named(&source.name, t.key, t.labels));
    if same.is_some() {
        return same;
    }
    if source.is_subtask {
        return targets.iter().find(|t| t.is_subtask);
    }
    let key = match normalized(&source.name).as_str() {
        "new feature" | "feature" | "user story" | "nouvelle fonctionnalité" => "story",
        "defect" | "incident" | "anomalie" => "bug",
        // What OpenProject groups work under.
        "phase" | "summary task" => "epic",
        _ => "task",
    };
    targets.iter().find(|t| !t.is_subtask && t.key == key)
}

fn propose_status(source: &SourceStatus, targets: &[TargetStatus<'_>]) -> Option<u128> {
    targets
        .iter()
        .find(|t| is_named(&source.name, t.key, t.labels))
        .or_else(|| targets.iter().find(|t| t.category == source.category))
        .or_else(|| targets.first())
        .map(|t| t.id)
}

/// Whether a field of type `target` can hold the values of a field of the
/// source of type `source`.
pub fn is_compatible(source: Kind, target: Kind) -> bool {
    source == target
        || matches!(
            (source, target),
            (
                Kind::SingleSelect,
                Kind::MultiSelect | Kind::Labels | Kind::ShortText
            ) | (Kind::MultiSelect, Kind::Labels)
                | (Kind::Labels, Kind::MultiSelect)
                | (Kind::ShortText | Kind::Url, Kind::RichText)
                | (Kind::Url, Kind::ShortText)
                | (Kind::DateTime, Kind::Date)
        )
}

/// Whether the import can add a field for `source`.
pub fn can_create(source: &SourceField) -> bool {
    match source.kind {
        None => false,
        Some(kind) if kind.has_values() => {
            let count: usize = source.choices.iter().map(|c| 1 + c.children.len()).sum();
            (1..=MAX_VALUES).contains(&count)
        }
        Some(_) => true,
    }
}

fn propose_field(source: &SourceField, targets: &[TargetField<'_>], taken: &BTreeSet<u128>) -> FieldTarget {
    let Some(kind) = source.kind else {
        return FieldTarget::Ignore;
    };
    let name = normalized(&source.name);
    if kind == Kind::Date && ["start date", "date de début", "target start"].contains(&name.as_str()) {
        return FieldTarget::StartDate;
    }
    let estimates = ["story points", "story point estimate"].contains(&name.as_str());
    let found = targets.iter().find(|t| {
        !taken.contains(&t.id)
            && is_compatible(kind, t.kind)
            && ((estimates && t.key == "story_points") || is_named(&source.name, t.key, t.labels))
    });
    match found {
        Some(field) => FieldTarget::Field(field.id),
        None if can_create(source) => FieldTarget::Create,
        None => FieldTarget::Ignore,
    }
}

/// The priority a priority of the source reads as.
pub fn propose_priority(name: &str) -> Priority {
    match normalized(name).as_str() {
        "highest" | "blocker" | "critical" | "immediate" | "la plus haute" | "critique" => Priority::Highest,
        "high" | "major" | "urgent" | "haute" | "élevée" | "majeure" => Priority::High,
        "low" | "minor" | "basse" | "faible" | "mineure" => Priority::Low,
        "lowest" | "trivial" | "la plus basse" => Priority::Lowest,
        _ => Priority::Medium,
    }
}

/// A member people of the source may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Member<'a> {
    pub id: u128,
    pub name: &'a str,
    pub email: &'a str,
}

/// The member with the email of `person`; without an email, the only one of
/// that name.
fn propose_person(person: &SourcePerson, members: &[Member<'_>]) -> Option<u128> {
    if let Some(email) = &person.email {
        return members
            .iter()
            .find(|m| m.email.eq_ignore_ascii_case(email.trim()))
            .map(|m| m.id);
    }
    let name = normalized(&person.name);
    let mut same = members.iter().filter(|m| normalized(m.name) == name);
    match (same.next(), same.next()) {
        (Some(only), None) => Some(only.id),
        _ => None,
    }
}

/// The mapping suggested for `catalog`: same names first, then the closest.
/// A type nothing suggests is left to choose.
pub fn propose(
    catalog: &Catalog,
    types: &[TargetType<'_>],
    fields: &[TargetField<'_>],
    members: &[Member<'_>],
) -> Mapping {
    let mut mapping = Mapping::default();
    for source in &catalog.types {
        let target = propose_type(source, types);
        let statuses = target
            .map(|t| {
                source
                    .statuses
                    .iter()
                    .filter_map(|s| Some((s.id.clone(), propose_status(s, &t.statuses)?)))
                    .collect()
            })
            .unwrap_or_default();
        mapping.types.insert(
            source.id.clone(),
            TypeTarget {
                type_id: target.map(|t| t.id),
                statuses,
            },
        );
    }
    let mut taken = BTreeSet::new();
    let mut start_taken = false;
    for source in &catalog.fields {
        let mut target = propose_field(source, fields, &taken);
        match target {
            FieldTarget::Field(id) => {
                taken.insert(id);
            }
            FieldTarget::StartDate if start_taken => target = FieldTarget::Create,
            FieldTarget::StartDate => start_taken = true,
            FieldTarget::Create | FieldTarget::Ignore => {}
        }
        mapping.fields.insert(source.id.clone(), target);
    }
    mapping.priorities = catalog
        .priorities
        .iter()
        .map(|name| (name.clone(), propose_priority(name)))
        .collect();
    mapping.people = catalog
        .people
        .iter()
        .filter_map(|p| Some((p.id.clone(), propose_person(p, members)?)))
        .collect();
    mapping
}

/// Checks `mapping` against the source and the configuration, all errors at
/// once: every type and status must be mapped. That people exist is the
/// caller's.
pub fn validate(
    mapping: &Mapping,
    catalog: &Catalog,
    types: &[TargetType<'_>],
    fields: &[TargetField<'_>],
) -> Result<(), Vec<FieldError>> {
    let mut v = Violations::new();
    for source in &catalog.types {
        let path = format!("types.{}", source.id);
        let chosen = mapping.types.get(&source.id);
        let Some(type_id) = chosen.and_then(|t| t.type_id) else {
            v.add(path, "required");
            continue;
        };
        let Some(target) = types.iter().find(|t| t.id == type_id) else {
            v.add(path, "not_a_target");
            continue;
        };
        for status in &source.statuses {
            let path = format!("{path}.statuses.{}", status.id);
            match chosen.and_then(|t| t.statuses.get(&status.id)) {
                None => v.add(path, "required"),
                Some(id) if !target.statuses.iter().any(|s| s.id == *id) => v.add(path, "not_a_target"),
                Some(_) => {}
            }
        }
    }
    for id in mapping.types.keys() {
        if !catalog.types.iter().any(|t| t.id == *id) {
            v.add(format!("types.{id}"), "unexpected");
        }
    }
    validate_fields(&mut v, mapping, catalog, fields);
    for id in mapping.people.keys() {
        if !catalog.people.iter().any(|p| p.id == *id) {
            v.add(format!("people.{id}"), "unexpected");
        }
    }
    v.into_result()
}

fn validate_fields(v: &mut Violations, mapping: &Mapping, catalog: &Catalog, fields: &[TargetField<'_>]) {
    let mut used = BTreeSet::new();
    let mut start_used = false;
    for (id, target) in &mapping.fields {
        let path = format!("fields.{id}");
        let Some(source) = catalog.fields.iter().find(|f| f.id == *id) else {
            v.add(path, "unexpected");
            continue;
        };
        match target {
            FieldTarget::StartDate if !matches!(source.kind, Some(Kind::Date | Kind::DateTime)) => {
                v.add(path, "incompatible");
            }
            FieldTarget::StartDate if start_used => v.add(path, "duplicate"),
            FieldTarget::StartDate => start_used = true,
            FieldTarget::Create if !can_create(source) => v.add(path, "cannot_create"),
            FieldTarget::Ignore | FieldTarget::Create => {}
            FieldTarget::Field(field) => match fields.iter().find(|f| f.id == *field) {
                None => v.add(path, "not_a_target"),
                Some(f) if !source.kind.is_some_and(|kind| is_compatible(kind, f.kind)) => {
                    v.add(path, "incompatible");
                }
                Some(_) if !used.insert(*field) => v.add(path, "duplicate"),
                Some(_) => {}
            },
        }
    }
}

// --- Fields to add ---------------------------------------------------------

/// A field the import adds to the configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct NewField {
    pub key: String,
    pub labels: Labels,
    pub kind: Kind,
    pub options: Options,
}

/// The identifier of a field named `name`, unlike those of `taken`.
fn field_key(name: &str, taken: &BTreeSet<String>) -> String {
    let mut base: String = normalized(name)
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('_'),
            'à' | 'â' | 'ä' => Some('a'),
            'é' | 'è' | 'ê' | 'ë' => Some('e'),
            'î' | 'ï' => Some('i'),
            'ô' | 'ö' => Some('o'),
            'ù' | 'û' | 'ü' => Some('u'),
            'ç' => Some('c'),
            c if c.is_ascii_alphanumeric() => Some(c),
            _ => None,
        })
        .take(30)
        .collect();
    if !is_key(&base) {
        base = format!("field_{base}").trim_end_matches('_').to_owned();
    }
    let free = |key: &String| !taken.contains(key) && !fields::is_system_key(key);
    if free(&base) {
        return base;
    }
    (2_u32..)
        .map(|n| format!("{base}_{n}"))
        .find(free)
        .unwrap_or(base)
}

fn cut(text: &str, max: usize) -> String {
    text.trim()
        .chars()
        .take(max)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// The field to add for `source`, its identifier unlike those of `taken`,
/// its name in every language of `locales`. `new_id` gives the identifiers
/// of its list values.
pub fn new_field(
    source: &SourceField,
    taken: &BTreeSet<String>,
    locales: &[&str],
    mut new_id: impl FnMut() -> u128,
) -> Option<NewField> {
    if !can_create(source) {
        return None;
    }
    let kind = source.kind?;
    let labels = |name: &str| -> Labels {
        let name = cut(name, FIELD_LABEL_MAX_CHARS);
        locales.iter().map(|l| ((*l).to_owned(), name.clone())).collect()
    };
    let mut value = |name: &str, children: Vec<ListValue>| ListValue {
        id: new_id(),
        labels: labels(name),
        active: true,
        children,
    };
    let mut values = Vec::new();
    for choice in &source.choices {
        let children = choice.children.iter().map(|c| value(c, Vec::new())).collect();
        values.push(value(&choice.name, children));
    }
    Some(NewField {
        key: field_key(&source.name, taken),
        labels: labels(&source.name),
        kind,
        options: Options {
            decimals: (kind == Kind::Number).then_some(fields::MAX_DECIMALS),
            multiple: (kind == Kind::User).then_some(true),
            values: kind.has_values().then_some(values),
            ..Options::default()
        },
    })
}

// --- Running an import again -----------------------------------------------

/// What an import run again does of a ticket changed on both sides since the
/// last one. All three are reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConflictRule {
    /// The values here stay, and those of the source are forgotten until it
    /// changes again.
    Keep,
    /// The values of the source replace those here.
    Overwrite,
    /// The values here stay, and the next run reports the ticket again.
    #[default]
    Report,
}

impl ConflictRule {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Keep => "keep",
            Self::Overwrite => "overwrite",
            Self::Report => "report",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        [Self::Keep, Self::Overwrite, Self::Report]
            .into_iter()
            .find(|rule| rule.as_str() == raw)
    }
}

/// How a ticket imported earlier stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Compared {
    /// Its values changed at the source since the last import.
    pub source_changed: bool,
    /// It changed here since the last import.
    pub changed_here: bool,
    /// What the source holds now is not what it holds here.
    pub differs: bool,
}

/// What an import does of the values of a ticket imported earlier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settled {
    /// Nothing: there is nothing new at the source, or both sides agree.
    Same,
    /// Takes those of the source.
    Update,
    /// Both sides changed: as the rule says.
    Conflict(ConflictRule),
}

pub const fn settle(ticket: Compared, rule: ConflictRule) -> Settled {
    if !ticket.source_changed || !ticket.differs {
        Settled::Same
    } else if ticket.changed_here {
        Settled::Conflict(rule)
    } else {
        Settled::Update
    }
}

/// `proposed` with what the admin chose for an earlier import, `saved`, as
/// far as the configuration still has it.
pub fn carry_over(
    proposed: Mapping,
    saved: &Mapping,
    types: &[TargetType<'_>],
    fields: &[TargetField<'_>],
) -> Mapping {
    let mut mapping = proposed;
    for (source, chosen) in &saved.types {
        let Some(target) = types.iter().find(|t| Some(t.id) == chosen.type_id) else {
            continue;
        };
        let Some(current) = mapping.types.get_mut(source) else {
            continue;
        };
        let known = |id: &u128| target.statuses.iter().any(|s| s.id == *id);
        if current.type_id != chosen.type_id {
            // Statuses proposed for another type may not exist in this one.
            current.type_id = chosen.type_id;
            current.statuses.retain(|_, status| known(status));
        }
        for (status, chosen) in chosen.statuses.iter().filter(|(_, id)| known(id)) {
            current.statuses.insert(status.clone(), *chosen);
        }
    }
    let mut taken = BTreeSet::new();
    for (source, chosen) in &saved.fields {
        let exists = match chosen {
            FieldTarget::Field(id) => fields.iter().any(|f| f.id == *id),
            FieldTarget::Ignore | FieldTarget::StartDate => true,
            FieldTarget::Create => false,
        };
        if exists && mapping.fields.contains_key(source) {
            mapping.fields.insert(source.clone(), *chosen);
            taken.insert(source.clone());
        }
    }
    // One new since gives way to what was chosen.
    let used: Vec<FieldTarget> = taken
        .iter()
        .filter_map(|source| mapping.fields.get(source).copied())
        .filter(|target| matches!(target, FieldTarget::Field(_) | FieldTarget::StartDate))
        .collect();
    for (source, target) in &mut mapping.fields {
        if !taken.contains(source) && used.contains(target) {
            *target = FieldTarget::Ignore;
        }
    }
    for (name, priority) in &saved.priorities {
        mapping.priorities.insert(name.clone(), *priority);
    }
    for (person, account) in &saved.people {
        mapping.people.insert(person.clone(), *account);
    }
    mapping
}

// --- What a ticket becomes -------------------------------------------------

/// Something a ticket loses, or why it is not created.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Loss {
    /// Not created: a sub-task whose parent is not imported, or may not
    /// hold it.
    SubtaskWithoutParent,
    /// Not created: an earlier import did it.
    AlreadyImported,
    /// Not created: its type or status is not mapped.
    Unmapped,
    /// Its parent is not imported, or goes to another project.
    ParentMissing,
    /// The configuration does not allow this type under that parent.
    ParentNotAllowed,
    /// A field left out by the mapping.
    FieldIgnored,
    /// A field the type does not have here.
    FieldNotApplicable,
    /// A value the list does not have.
    ValueUnknown,
    /// A value the field refuses (too long, out of range…).
    ValueInvalid,
    /// Someone without an account.
    PersonUnknown,
    /// A start date after the due date, or a date out of the calendar.
    DateDropped,
    SummaryCut,
    /// A text whose formatting does not exist here, or too long.
    TextSimplified,
    /// A link of a kind that does not exist here, kept as "relates to".
    LinkKindChanged,
    /// A link to a ticket that is not imported.
    LinkOutside,
    /// A dependency that would close a cycle.
    LinkCycle,
    /// The author of a comment, a file or some time without an account:
    /// their name is shown.
    AuthorUnknown,
    /// A comment whose formatting does not exist here, or too long.
    CommentSimplified,
    /// A comment or some time only some people see at the source: everyone
    /// who sees the ticket sees it here.
    RestrictionLost,
    /// Time logged at once for more than a day, kept as several entries.
    TimeSplit,
    /// The comment of some time, cut.
    TimeCommentCut,
    /// A file larger than what may be attached here.
    FileTooLarge,
    /// A file beyond the storage quota of the organization.
    FileOverQuota,
    /// An empty file, or one the source no longer gives.
    FileUnavailable,
    /// A new ticket whose number at the source is taken here: it comes after
    /// the last one.
    NumberTaken,
    /// Not updated: it went to another project here.
    MovedHere,
    /// Not updated: its sub-tasks could not stay under its new type.
    TypeKept,
}

impl Loss {
    pub const ALL: [Self; 27] = [
        Self::SubtaskWithoutParent,
        Self::AlreadyImported,
        Self::Unmapped,
        Self::ParentMissing,
        Self::ParentNotAllowed,
        Self::FieldIgnored,
        Self::FieldNotApplicable,
        Self::ValueUnknown,
        Self::ValueInvalid,
        Self::PersonUnknown,
        Self::DateDropped,
        Self::SummaryCut,
        Self::TextSimplified,
        Self::LinkKindChanged,
        Self::LinkOutside,
        Self::LinkCycle,
        Self::AuthorUnknown,
        Self::CommentSimplified,
        Self::RestrictionLost,
        Self::TimeSplit,
        Self::TimeCommentCut,
        Self::FileTooLarge,
        Self::FileOverQuota,
        Self::FileUnavailable,
        Self::NumberTaken,
        Self::MovedHere,
        Self::TypeKept,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SubtaskWithoutParent => "subtask_without_parent",
            Self::AlreadyImported => "already_imported",
            Self::Unmapped => "unmapped",
            Self::ParentMissing => "parent_missing",
            Self::ParentNotAllowed => "parent_not_allowed",
            Self::FieldIgnored => "field_ignored",
            Self::FieldNotApplicable => "field_not_applicable",
            Self::ValueUnknown => "value_unknown",
            Self::ValueInvalid => "value_invalid",
            Self::PersonUnknown => "person_unknown",
            Self::DateDropped => "date_dropped",
            Self::SummaryCut => "summary_cut",
            Self::TextSimplified => "text_simplified",
            Self::LinkKindChanged => "link_kind_changed",
            Self::LinkOutside => "link_outside",
            Self::LinkCycle => "link_cycle",
            Self::AuthorUnknown => "author_unknown",
            Self::CommentSimplified => "comment_simplified",
            Self::RestrictionLost => "restriction_lost",
            Self::TimeSplit => "time_split",
            Self::TimeCommentCut => "time_comment_cut",
            Self::FileTooLarge => "file_too_large",
            Self::FileOverQuota => "file_over_quota",
            Self::FileUnavailable => "file_unavailable",
            Self::NumberTaken => "number_taken",
            Self::MovedHere => "moved_here",
            Self::TypeKept => "type_kept",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|loss| loss.as_str() == raw)
    }

    /// The ticket is left as it is: not created, or not updated.
    pub const fn is_refusal(self) -> bool {
        matches!(
            self,
            Self::SubtaskWithoutParent
                | Self::AlreadyImported
                | Self::Unmapped
                | Self::MovedHere
                | Self::TypeKept
        )
    }
}

/// A loss and what it is about: the name of a field or of someone, empty
/// for the ticket itself.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    pub loss: Loss,
    pub about: String,
}

impl Finding {
    pub fn new(loss: Loss, about: impl Into<String>) -> Self {
        Self {
            loss,
            about: about.into(),
        }
    }
}

/// Longest name kept of an author without an account.
pub const AUTHOR_MAX_CHARS: usize = 255;

/// Who wrote something at the source, here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Author {
    Member(u128),
    /// Without an account: their name.
    Named(String),
    /// The source does not say.
    Nobody,
}

/// The author here of what `person` of the source wrote: the member they
/// are mapped to, else their name.
pub fn author(person: Option<&str>, mapping: &Mapping, catalog: &Catalog) -> Author {
    let Some(person) = person else {
        return Author::Nobody;
    };
    if let Some(member) = mapping.people.get(person) {
        return Author::Member(*member);
    }
    let name = catalog
        .people
        .iter()
        .find(|p| p.id == person)
        .map(|p| cut(&p.name, AUTHOR_MAX_CHARS))
        .filter(|name| !name.is_empty());
    name.map_or(Author::Nobody, Author::Named)
}

/// The minutes of the entries that hold `seconds` logged at once: rounded
/// up, a day at most each. None for no time at all.
pub fn entries_of(seconds: i64) -> Vec<i32> {
    let day = i64::from(crate::time_tracking::DAY_MINUTES);
    let mut left = seconds.max(0).saturating_add(59) / 60;
    // Ten years logged at once are a mistake of the source.
    left = left.min(day * 3650);
    let mut entries = Vec::new();
    while left > 0 {
        let taken = left.min(day);
        entries.extend(i32::try_from(taken));
        left -= taken;
    }
    entries
}

/// Why a file of `size` bytes does not come, if so: the largest accepted
/// being `max`, `used` bytes of the `quota` (none: unlimited) being taken.
pub fn file_loss(size: u64, max: u64, used: u64, quota: Option<u64>) -> Option<Loss> {
    use crate::attachments::{UploadRefusal, check_upload};
    check_upload(size, max, used, quota)
        .err()
        .map(|refusal| match refusal {
            UploadRefusal::Empty => Loss::FileUnavailable,
            UploadRefusal::TooLarge => Loss::FileTooLarge,
            UploadRefusal::QuotaExceeded => Loss::FileOverQuota,
        })
}

/// A ticket ready to create.
#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    pub type_id: u128,
    pub status_id: u128,
    pub summary: String,
    pub priority: Priority,
    pub reporter: Option<u128>,
    pub assignee: Option<u128>,
    pub start_date: Option<String>,
    pub due_date: Option<String>,
    /// Put under its parent.
    pub keeps_parent: bool,
    pub fields: BTreeMap<u128, Value>,
}

/// A field of the configuration, and the types that have it (`None`: all).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FieldOfTypes<'a> {
    pub field: TargetField<'a>,
    pub types: Option<&'a [u128]>,
}

/// What [`prepare`] needs besides the ticket: the mapping, its
/// [`FieldTarget::Create`] already replaced by the fields added, and the
/// configuration with them.
#[derive(Debug, Clone, Copy)]
pub struct Plan<'a> {
    pub mapping: &'a Mapping,
    pub catalog: &'a Catalog,
    pub types: &'a [TypeNode],
    pub fields: &'a [FieldOfTypes<'a>],
}

impl Plan<'_> {
    fn person(&self, id: Option<&str>, findings: &mut Vec<Finding>) -> Option<u128> {
        let id = id?;
        let found = self.mapping.people.get(id).copied();
        if found.is_none() {
            let name = self
                .catalog
                .people
                .iter()
                .find(|p| p.id == id)
                .map_or(id, |p| &p.name);
            findings.push(Finding::new(Loss::PersonUnknown, name));
        }
        found
    }

    /// `value` as `target` holds it, none when nothing of it is kept.
    fn value(
        &self,
        target: &TargetField<'_>,
        value: &SourceValue,
        name: &str,
        findings: &mut Vec<Finding>,
    ) -> Option<Value> {
        let converted = match (target.kind, value) {
            (Kind::Number, SourceValue::Number(number)) => {
                // Sources compute with more decimals than a field keeps.
                let scale = 10f64.powi(i32::from(target.options.decimals.unwrap_or(0)));
                Value::Number((number * scale).round() / scale)
            }
            (Kind::ShortText, SourceValue::Text(t)) => {
                Value::Text(t.split_whitespace().collect::<Vec<_>>().join(" "))
            }
            (Kind::RichText | Kind::Url, SourceValue::Text(t)) => Value::Text(t.clone()),
            (Kind::ShortText, SourceValue::Names(names)) => Value::Text(names.join(", ")),
            (Kind::Date, SourceValue::Date(at) | SourceValue::DateTime(at)) => {
                Value::Text(at.get(..10).unwrap_or(at).to_owned())
            }
            (Kind::DateTime, SourceValue::DateTime(at)) => Value::Text(at.clone()),
            (Kind::Labels, SourceValue::Names(names)) => labels(names),
            (Kind::SingleSelect | Kind::MultiSelect, SourceValue::Names(names)) => {
                select(target, names, name, findings)
            }
            (Kind::CascadingSelect, SourceValue::Path(path)) => cascade(target, path, name, findings),
            (Kind::Checkbox, SourceValue::Flag(ticked)) => Value::Bool(*ticked),
            (Kind::User, SourceValue::People(people)) => {
                let mut found: Vec<u128> = Vec::new();
                for person in people {
                    if let Some(account) = self.person(Some(person), findings)
                        && !found.contains(&account)
                    {
                        found.push(account);
                    }
                }
                one_or_all(&found, target.options.multiple == Some(true))
            }
            _ => {
                findings.push(Finding::new(Loss::ValueInvalid, name));
                return None;
            }
        };
        if converted.is_empty() {
            return None;
        }
        if fields::validate_value(target.kind, target.options, &converted, None).is_err() {
            findings.push(Finding::new(Loss::ValueInvalid, name));
            return None;
        }
        Some(converted)
    }
}

/// The identifiers `found` as a field of several values or of one holds them.
fn one_or_all(found: &[u128], several: bool) -> Value {
    let id = |id: &u128| Value::Text(fields::format_uuid(*id));
    match found {
        [] => Value::Null,
        all if several => Value::List(all.iter().map(id).collect()),
        [first, ..] => id(first),
    }
}

/// Labels hold no space.
fn labels(names: &[String]) -> Value {
    let mut seen = BTreeSet::new();
    Value::List(
        names
            .iter()
            .map(|name| name.split_whitespace().collect::<Vec<_>>().join("-"))
            .filter(|name| seen.insert(name.clone()))
            .map(Value::Text)
            .collect(),
    )
}

fn choice<'v>(values: &'v [ListValue], name: &str) -> Option<&'v ListValue> {
    let name = normalized(&cut(name, FIELD_LABEL_MAX_CHARS));
    values
        .iter()
        .find(|v| v.active && v.labels.values().any(|label| normalized(label) == name))
}

fn select(target: &TargetField<'_>, names: &[String], field: &str, findings: &mut Vec<Finding>) -> Value {
    let values = target.options.values.as_deref().unwrap_or_default();
    let mut found: Vec<u128> = Vec::new();
    for name in names {
        match choice(values, name) {
            Some(v) if !found.contains(&v.id) => found.push(v.id),
            Some(_) => {}
            None => findings.push(Finding::new(Loss::ValueUnknown, format!("{field}: {name}"))),
        }
    }
    one_or_all(&found, target.kind == Kind::MultiSelect)
}

fn cascade(target: &TargetField<'_>, path: &[String], field: &str, findings: &mut Vec<Finding>) -> Value {
    let mut values = target.options.values.as_deref().unwrap_or_default();
    let mut found = Vec::new();
    for name in path.iter().take(2) {
        let Some(v) = choice(values, name) else {
            findings.push(Finding::new(Loss::ValueUnknown, format!("{field}: {name}")));
            break;
        };
        found.push(v.id);
        values = &v.children;
    }
    one_or_all(&found, true)
}

/// What `ticket` becomes, with what it loses; [`Loss::is_refusal`] findings
/// come with `None`. The ticket keeps its state: neither the rules of its
/// type nor the transitions of its workflow stop an import.
pub fn prepare(ticket: &SourceTicket<'_>, plan: &Plan<'_>) -> (Option<Prepared>, Vec<Finding>) {
    let mut findings = Vec::new();
    let target = plan
        .mapping
        .types
        .get(ticket.type_id)
        .and_then(|t| Some((t.type_id?, *t.statuses.get(ticket.status_id)?)));
    let Some((type_id, status_id)) = target else {
        return (None, vec![Finding::new(Loss::Unmapped, "")]);
    };

    // That it is not under itself is the source's business.
    let under = ticket.parent.map(|p| NewParent {
        id: 1,
        type_id: p.type_id,
        same_project: p.same_project,
        is_below_ticket: false,
    });
    let keeps_parent = match validate_parent(0, type_id, under.as_ref(), plan.types) {
        Ok(()) => under.is_some(),
        Err(_) if plan.types.iter().any(|t| t.id == type_id && t.is_subtask) => {
            return (None, vec![Finding::new(Loss::SubtaskWithoutParent, "")]);
        }
        Err(ParentError::NotAllowed) => {
            findings.push(Finding::new(Loss::ParentNotAllowed, ""));
            false
        }
        Err(_) => false,
    };
    if ticket.has_parent && !ticket.parent.is_some_and(|p| p.same_project) {
        findings.push(Finding::new(Loss::ParentMissing, ""));
    }

    let mut summary = ticket.summary.split_whitespace().collect::<Vec<_>>().join(" ");
    if summary.chars().count() > SUMMARY_MAX_CHARS {
        summary = cut(&summary, SUMMARY_MAX_CHARS);
        findings.push(Finding::new(Loss::SummaryCut, ""));
    }
    if summary.is_empty() {
        "-".clone_into(&mut summary);
    }

    let (start_date, fields) = field_values(ticket, plan, type_id, &mut findings);
    let (start_date, due_date) = dates(start_date, ticket.due_date.map(str::to_owned), &mut findings);
    let prepared = Prepared {
        type_id,
        status_id,
        summary,
        priority: ticket.priority.map_or(Priority::default(), |name| {
            plan.mapping
                .priorities
                .get(name)
                .copied()
                .unwrap_or_else(|| propose_priority(name))
        }),
        reporter: plan.person(ticket.reporter, &mut findings),
        assignee: plan.person(ticket.assignee, &mut findings),
        start_date,
        due_date,
        keeps_parent,
        fields,
    };
    findings.sort();
    findings.dedup();
    (Some(prepared), findings)
}

/// The start date and the custom field values of `ticket`.
fn field_values(
    ticket: &SourceTicket<'_>,
    plan: &Plan<'_>,
    type_id: u128,
    findings: &mut Vec<Finding>,
) -> (Option<String>, BTreeMap<u128, Value>) {
    let mut start_date = None;
    let mut values = BTreeMap::new();
    for (id, value) in ticket.fields {
        let name = plan
            .catalog
            .fields
            .iter()
            .find(|f| f.id == *id)
            .map_or(id.as_str(), |f| f.name.as_str());
        match plan.mapping.fields.get(id) {
            None | Some(FieldTarget::Ignore | FieldTarget::Create) => {
                findings.push(Finding::new(Loss::FieldIgnored, name));
            }
            Some(FieldTarget::StartDate) => match value {
                SourceValue::Date(date) | SourceValue::DateTime(date) => {
                    start_date = date.get(..10).map(str::to_owned);
                }
                _ => findings.push(Finding::new(Loss::ValueInvalid, name)),
            },
            Some(FieldTarget::Field(field)) => match plan.fields.iter().find(|f| f.field.id == *field) {
                Some(f) if f.types.is_none_or(|types| types.contains(&type_id)) => {
                    if let Some(value) = plan.value(&f.field, value, name, findings) {
                        values.insert(*field, value);
                    }
                }
                _ => findings.push(Finding::new(Loss::FieldNotApplicable, name)),
            },
        }
    }
    (start_date, values)
}

/// The dates kept: real ones, in order.
fn dates(
    mut start: Option<String>,
    mut due: Option<String>,
    findings: &mut Vec<Finding>,
) -> (Option<String>, Option<String>) {
    for date in [&mut start, &mut due] {
        if date.as_deref().is_some_and(|d| !fields::is_date(d)) {
            *date = None;
            findings.push(Finding::new(Loss::DateDropped, ""));
        }
    }
    // Written alike, dates compare as texts.
    if matches!((&start, &due), (Some(s), Some(d)) if s > d) {
        start = None;
        findings.push(Finding::new(Loss::DateDropped, ""));
    }
    (start, due)
}

/// The relation a link named `name` by the source reads as, from the ticket
/// whose side `outward` says; whether that name is one this version knows.
pub fn relation(name: &str, outward: bool) -> (Relation, bool) {
    let (from, to) = match normalized(name).as_str() {
        "blocks" => (Relation::Blocks, Relation::BlockedBy),
        "blocked" => (Relation::BlockedBy, Relation::Blocks),
        "duplicate" | "duplicates" => (Relation::Duplicates, Relation::DuplicatedBy),
        "duplicated" => (Relation::DuplicatedBy, Relation::Duplicates),
        // What follows a ticket starts once it ends, as what depends on it.
        "depends" | "depends on" | "dependency" | "dependent" | "requires" | "follows" => {
            (Relation::DependsOn, Relation::RequiredBy)
        }
        "required" | "precedes" => (Relation::RequiredBy, Relation::DependsOn),
        "relates" | "relates to" | "related" => (Relation::RelatesTo, Relation::RelatesTo),
        _ => return (Relation::RelatesTo, false),
    };
    (if outward { from } else { to }, true)
}

/// How deep each ticket sits under the others, given the parent of each (by
/// place in the list): parents are created first. A cycle, which no sound
/// source has, stops at the first ticket met again.
pub fn depths(parents: &[Option<usize>]) -> Vec<i32> {
    (0..parents.len())
        .map(|start| {
            let mut depth = 0;
            let mut at = start;
            let mut seen = BTreeSet::from([start]);
            while let Some(parent) = parents.get(at).copied().flatten() {
                if !seen.insert(parent) {
                    break;
                }
                depth += 1;
                at = parent;
            }
            depth
        })
        .collect()
}

// --- The run ---------------------------------------------------------------

/// Where an import stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// The worker reads the tickets of the source.
    Reading,
    /// The admin maps what they use.
    Mapping,
    /// The worker works out the report of the dry run.
    Checking,
    /// The report waits for the admin.
    Checked,
    /// The worker creates the tickets.
    Writing,
    Completed,
}

impl State {
    pub const ALL: [Self; 6] = [
        Self::Reading,
        Self::Mapping,
        Self::Checking,
        Self::Checked,
        Self::Writing,
        Self::Completed,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Reading => "reading",
            Self::Mapping => "mapping",
            Self::Checking => "checking",
            Self::Checked => "checked",
            Self::Writing => "writing",
            Self::Completed => "completed",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == raw)
    }

    /// The worker has it.
    pub const fn is_running(self) -> bool {
        matches!(self, Self::Reading | Self::Checking | Self::Writing)
    }

    /// The mapping may change: nothing is written yet.
    pub const fn can_map(self) -> bool {
        matches!(self, Self::Mapping | Self::Checked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_needs_an_https_site_and_its_token() {
        let input = ConnectionInput {
            name: "Jira".to_owned(),
            site: "https://example.atlassian.net".to_owned(),
            login: "ana@example.test".to_owned(),
            token: Some("secret".to_owned()),
        };
        assert_eq!(input.validate(true, false), Ok(()));
        let codes = |input: &ConnectionInput, needs_token, allow_http| {
            input
                .validate(needs_token, allow_http)
                .err()
                .unwrap_or_default()
                .into_iter()
                .map(|e| (e.field, e.code))
                .collect::<Vec<_>>()
        };
        let kept = ConnectionInput {
            token: None,
            ..input.clone()
        };
        assert!(codes(&kept, false, false).is_empty());
        assert_eq!(codes(&kept, true, false), [("token".to_owned(), "required")]);
        for site in [
            "http://example.test",
            "example.test",
            "https://a@b.test",
            "https://x.test?a",
        ] {
            let other = ConnectionInput {
                site: site.to_owned(),
                ..input.clone()
            };
            assert_eq!(
                codes(&other, true, false),
                [("site".to_owned(), "format")],
                "{site}"
            );
        }
        let local = ConnectionInput {
            site: "http://jira:8080".to_owned(),
            ..input.clone()
        };
        assert!(codes(&local, true, true).is_empty());
        let wrong = ConnectionInput {
            name: " ".to_owned(),
            login: "a:b".to_owned(),
            ..input
        };
        assert_eq!(
            codes(&wrong, true, false),
            [("name".to_owned(), "required"), ("login".to_owned(), "format")]
        );
    }

    const EPIC: u128 = 1;
    const TASK: u128 = 2;
    const BUG: u128 = 3;
    const SUB: u128 = 4;
    const TODO: u128 = 10;
    const DOING: u128 = 11;
    const DONE: u128 = 12;
    const POINTS: u128 = 20;
    const TEAM: u128 = 21;
    const RED: u128 = 30;
    const BLUE: u128 = 31;
    const ANA: u128 = 40;

    fn named(name: &str) -> Labels {
        Labels::from([("en".to_owned(), name.to_owned())])
    }

    /// A configuration: its labels and options, which the targets borrow.
    struct Config {
        labels: Vec<Labels>,
        points: Options,
        team: Options,
    }

    impl Config {
        fn new() -> Self {
            let names = [
                "Epic",
                "Task",
                "Bug",
                "Sub-task",
                "To do",
                "In progress",
                "Done",
                "Points",
                "Team",
            ];
            let value = |id, name: &str| ListValue {
                id,
                labels: named(name),
                active: true,
                children: Vec::new(),
            };
            Self {
                labels: names.into_iter().map(named).collect(),
                points: Options {
                    decimals: Some(1),
                    ..Options::default()
                },
                team: Options {
                    values: Some(vec![value(RED, "Red"), value(BLUE, "Blue")]),
                    ..Options::default()
                },
            }
        }

        fn types(&self) -> Vec<TargetType<'_>> {
            let status = |id, key, label: usize, category| TargetStatus {
                id,
                key,
                labels: &self.labels[label],
                category,
            };
            let statuses = vec![
                status(TODO, "todo", 4, Category::Todo),
                status(DOING, "in_progress", 5, Category::InProgress),
                status(DONE, "done", 6, Category::Done),
            ];
            [
                (EPIC, "epic", 0, false),
                (TASK, "task", 1, false),
                (BUG, "bug", 2, false),
                (SUB, "subtask", 3, true),
            ]
            .into_iter()
            .map(|(id, key, label, is_subtask)| TargetType {
                id,
                key,
                labels: &self.labels[label],
                is_subtask,
                statuses: statuses.clone(),
            })
            .collect()
        }

        fn fields(&self) -> Vec<TargetField<'_>> {
            vec![
                TargetField {
                    id: POINTS,
                    key: "story_points",
                    labels: &self.labels[7],
                    kind: Kind::Number,
                    options: &self.points,
                },
                TargetField {
                    id: TEAM,
                    key: "team",
                    labels: &self.labels[8],
                    kind: Kind::MultiSelect,
                    options: &self.team,
                },
            ]
        }
    }

    fn nodes() -> Vec<TypeNode> {
        let node = |id, is_subtask, parents: &[u128]| TypeNode {
            id,
            is_subtask,
            parents: parents.to_vec(),
        };
        vec![
            node(EPIC, false, &[]),
            node(TASK, false, &[EPIC]),
            node(BUG, false, &[EPIC]),
            node(SUB, true, &[TASK, BUG]),
        ]
    }

    fn source_type(id: &str, name: &str, is_subtask: bool) -> SourceType {
        SourceType {
            id: id.to_owned(),
            name: name.to_owned(),
            is_subtask,
            statuses: vec![
                SourceStatus {
                    id: "s1".to_owned(),
                    name: "To Do".to_owned(),
                    category: Category::Todo,
                },
                SourceStatus {
                    id: "s2".to_owned(),
                    name: "In Review".to_owned(),
                    category: Category::InProgress,
                },
            ],
        }
    }

    fn source_field(id: &str, name: &str, kind: Option<Kind>, choices: &[&str]) -> SourceField {
        SourceField {
            id: id.to_owned(),
            name: name.to_owned(),
            kind,
            choices: choices
                .iter()
                .map(|c| SourceChoice {
                    name: (*c).to_owned(),
                    children: Vec::new(),
                })
                .collect(),
        }
    }

    fn person(id: &str, name: &str, email: Option<&str>) -> SourcePerson {
        SourcePerson {
            id: id.to_owned(),
            name: name.to_owned(),
            email: email.map(str::to_owned),
        }
    }

    fn catalog() -> Catalog {
        Catalog {
            types: vec![
                source_type("t", "Task", false),
                source_type("i", "Improvement", false),
                source_type("d", "Defect", false),
                source_type("u", "Sous-tâche", true),
            ],
            fields: vec![
                source_field("f1", "Story point estimate", Some(Kind::Number), &[]),
                source_field("f2", "Team", Some(Kind::SingleSelect), &["Red", "Green"]),
                source_field("f3", "Start date", Some(Kind::Date), &[]),
                source_field("f4", "Environnement d'été", Some(Kind::ShortText), &[]),
                source_field("f5", "Rank", None, &[]),
            ],
            priorities: vec!["Major".to_owned()],
            people: vec![
                person("p1", "Ana", Some("ANA@example.test")),
                person("p2", "Bob", Some("bob@elsewhere.test")),
                person("p3", "Zoé Hidden", None),
            ],
        }
    }

    const MEMBERS: [Member<'static>; 4] = [
        Member {
            id: ANA,
            name: "Ana A",
            email: "ana@example.test",
        },
        Member {
            id: 41,
            name: "Bob",
            email: "bob@example.test",
        },
        Member {
            id: 42,
            name: "zoé  hidden",
            email: "zoe@example.test",
        },
        Member {
            id: 43,
            name: "Twin",
            email: "twin@example.test",
        },
    ];

    fn proposed() -> Mapping {
        let config = Config::new();
        propose(&catalog(), &config.types(), &config.fields(), &MEMBERS)
    }

    #[test]
    fn same_names_then_the_closest_are_proposed() {
        let mapping = proposed();
        let type_of = |id: &str| mapping.types[id].type_id;
        assert_eq!(type_of("t"), Some(TASK), "same name");
        assert_eq!(type_of("i"), Some(TASK), "a task rather than an epic");
        assert_eq!(type_of("d"), Some(BUG), "another word for it");
        assert_eq!(type_of("u"), Some(SUB), "a sub-task stays one");
        assert_eq!(
            mapping.types["t"].statuses,
            BTreeMap::from([("s1".to_owned(), TODO), ("s2".to_owned(), DOING)]),
            "by name, then by category"
        );
        assert_eq!(mapping.fields["f1"], FieldTarget::Field(POINTS));
        assert_eq!(mapping.fields["f2"], FieldTarget::Field(TEAM));
        assert_eq!(mapping.fields["f3"], FieldTarget::StartDate);
        assert_eq!(mapping.fields["f4"], FieldTarget::Create, "missing here");
        assert_eq!(mapping.fields["f5"], FieldTarget::Ignore, "no such type of field");
        assert_eq!(mapping.priorities["Major"], Priority::High);
    }

    #[test]
    fn people_are_matched_by_email_then_by_a_unique_name() {
        let mapping = proposed();
        assert_eq!(mapping.people.get("p1"), Some(&ANA), "whatever the case");
        assert_eq!(
            mapping.people.get("p2"),
            None,
            "a known email that is no member's is someone else"
        );
        assert_eq!(mapping.people.get("p3"), Some(&42));
        let twins = [MEMBERS[3], Member { id: 44, ..MEMBERS[3] }];
        assert_eq!(propose_person(&person("x", "Twin", None), &twins), None);
    }

    #[test]
    fn two_fields_never_share_a_proposed_target() {
        let config = Config::new();
        let mut catalog = catalog();
        catalog
            .fields
            .push(source_field("f6", "Story Points", Some(Kind::Number), &[]));
        catalog
            .fields
            .push(source_field("f7", "Target start", Some(Kind::Date), &[]));
        let mapping = propose(&catalog, &config.types(), &config.fields(), &[]);
        assert_eq!(mapping.fields["f6"], FieldTarget::Create);
        assert_eq!(mapping.fields["f7"], FieldTarget::Create);
        assert_eq!(
            validate(&mapping, &catalog, &config.types(), &config.fields()),
            Ok(())
        );
    }

    #[test]
    fn priorities_read_in_both_languages_and_default_to_medium() {
        for (name, expected) in [
            ("Blocker", Priority::Highest),
            ("Haute", Priority::High),
            ("Medium", Priority::Medium),
            ("P3", Priority::Medium),
            ("minor", Priority::Low),
            ("Trivial", Priority::Lowest),
        ] {
            assert_eq!(propose_priority(name), expected, "{name}");
        }
    }

    #[test]
    fn a_mapping_covers_every_type_and_status() {
        let config = Config::new();
        let (types, fields) = (config.types(), config.fields());
        let mut mapping = proposed();
        assert_eq!(validate(&mapping, &catalog(), &types, &fields), Ok(()));

        mapping.types.remove("t");
        mapping.types.get_mut("i").unwrap().statuses.remove("s2");
        mapping
            .types
            .get_mut("d")
            .unwrap()
            .statuses
            .insert("s1".to_owned(), 99);
        mapping.types.get_mut("u").unwrap().type_id = Some(99);
        mapping.types.insert("gone".to_owned(), TypeTarget::default());
        mapping.people.insert("nobody".to_owned(), ANA);
        let errors = validate(&mapping, &catalog(), &types, &fields).unwrap_err();
        let found: Vec<(&str, &str)> = errors.iter().map(|e| (e.field.as_str(), e.code)).collect();
        assert_eq!(
            found,
            [
                ("types.t", "required"),
                ("types.i.statuses.s2", "required"),
                ("types.d.statuses.s1", "not_a_target"),
                ("types.u", "not_a_target"),
                ("types.gone", "unexpected"),
                ("people.nobody", "unexpected"),
            ]
        );
    }

    #[test]
    fn a_field_goes_to_one_that_can_hold_it_and_alone() {
        let config = Config::new();
        let mut mapping = proposed();
        mapping.fields.insert("f1".to_owned(), FieldTarget::Field(TEAM));
        mapping.fields.insert("f2".to_owned(), FieldTarget::StartDate);
        mapping.fields.insert("f4".to_owned(), FieldTarget::Field(99));
        mapping.fields.insert("f5".to_owned(), FieldTarget::Create);
        mapping.fields.insert("f9".to_owned(), FieldTarget::Ignore);
        let errors = validate(&mapping, &catalog(), &config.types(), &config.fields()).unwrap_err();
        let found: Vec<(&str, &str)> = errors.iter().map(|e| (e.field.as_str(), e.code)).collect();
        assert_eq!(
            found,
            [
                ("fields.f1", "incompatible"),
                ("fields.f2", "incompatible"),
                ("fields.f4", "not_a_target"),
                ("fields.f5", "cannot_create"),
                ("fields.f9", "unexpected"),
            ]
        );

        let mut twice = catalog();
        twice
            .fields
            .push(source_field("f6", "Squad", Some(Kind::MultiSelect), &["Red"]));
        let mut mapping = proposed();
        mapping.fields.insert("f6".to_owned(), FieldTarget::Field(TEAM));
        let errors = validate(&mapping, &twice, &config.types(), &config.fields()).unwrap_err();
        assert_eq!(
            (errors[0].field.as_str(), errors[0].code),
            ("fields.f6", "duplicate")
        );
    }

    #[test]
    fn a_field_to_add_has_a_free_identifier_and_the_values_used() {
        let taken = BTreeSet::from(["environnement_dete".to_owned()]);
        let mut next = 100;
        let mut id = || {
            next += 1;
            next
        };
        let field = new_field(&catalog().fields[3], &taken, &["fr", "en"], &mut id).unwrap();
        assert_eq!(field.key, "environnement_dete_2");
        assert_eq!(field.labels.len(), 2, "in both languages");

        let mut cascade = source_field("c", "42 % Zone", Some(Kind::CascadingSelect), &["EU"]);
        cascade.choices[0].children = vec!["FR".to_owned()];
        let field = new_field(&cascade, &taken, &["en"], &mut id).unwrap();
        assert!(is_key(&field.key), "{}", field.key);
        let values = field.options.values.unwrap();
        assert_eq!(values[0].children[0].labels["en"], "FR");

        let system = source_field("s", "Remaining", Some(Kind::Number), &[]);
        let field = new_field(&system, &taken, &["en"], &mut id).unwrap();
        assert_eq!(
            field.key, "remaining_2",
            "the identifier of a system field is never taken"
        );

        let empty = source_field("e", "Empty", Some(Kind::SingleSelect), &[]);
        assert_eq!(new_field(&empty, &taken, &["en"], &mut id), None);
        let many: Vec<String> = (0..=MAX_VALUES).map(|n| n.to_string()).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert!(!can_create(&source_field(
            "m",
            "Many",
            Some(Kind::MultiSelect),
            &many
        )));
    }

    /// A ticket of type `t` in status `s1`, holding `fields`.
    fn ticket(fields: &BTreeMap<String, SourceValue>) -> SourceTicket<'_> {
        SourceTicket {
            type_id: "t",
            status_id: "s1",
            summary: "  Pay \n the bill ",
            priority: Some("Major"),
            reporter: Some("p1"),
            assignee: None,
            due_date: Some("2027-02-10"),
            fields,
            has_parent: false,
            parent: None,
        }
    }

    fn prepared(ticket: &SourceTicket<'_>) -> (Option<Prepared>, Vec<(Loss, String)>) {
        let config = Config::new();
        let fields: Vec<FieldOfTypes<'_>> = config
            .fields()
            .into_iter()
            .map(|field| FieldOfTypes {
                types: (field.id == POINTS).then_some(&[TASK][..]),
                field,
            })
            .collect();
        let (ticket, findings) = prepare(
            ticket,
            &Plan {
                mapping: &proposed(),
                catalog: &catalog(),
                types: &nodes(),
                fields: &fields,
            },
        );
        (ticket, findings.into_iter().map(|f| (f.loss, f.about)).collect())
    }

    fn names(names: &[&str]) -> SourceValue {
        SourceValue::Names(names.iter().map(|n| (*n).to_owned()).collect())
    }

    #[test]
    fn a_ticket_takes_its_mapped_state_and_values() {
        let fields = BTreeMap::from([
            ("f1".to_owned(), SourceValue::Number(2.549)),
            ("f2".to_owned(), names(&["red"])),
            ("f3".to_owned(), SourceValue::Date("2027-02-01".to_owned())),
        ]);
        let (created, losses) = prepared(&ticket(&fields));
        let created = created.unwrap();
        assert_eq!(losses, []);
        assert_eq!((created.type_id, created.status_id), (TASK, TODO));
        assert_eq!(created.summary, "Pay the bill");
        assert_eq!(created.priority, Priority::High);
        assert_eq!(created.reporter, Some(ANA));
        assert_eq!(created.start_date.as_deref(), Some("2027-02-01"));
        assert_eq!(
            created.fields[&POINTS],
            Value::Number(2.5),
            "to the decimals of the field"
        );
        assert_eq!(
            created.fields[&TEAM],
            Value::List(vec![Value::Text(
                "00000000-0000-0000-0000-00000000001e".to_owned()
            )])
        );
    }

    #[test]
    fn what_cannot_be_kept_is_reported() {
        let long = "x".repeat(300);
        let fields = BTreeMap::from([
            ("f1".to_owned(), SourceValue::Text("?".to_owned())),
            ("f2".to_owned(), names(&["Green"])),
            ("f3".to_owned(), SourceValue::Date("2027-03-01".to_owned())),
            ("f4".to_owned(), SourceValue::Text("prod".to_owned())),
        ]);
        let mut source = ticket(&fields);
        source.summary = &long;
        source.assignee = Some("p2");
        source.has_parent = true;
        let (created, losses) = prepared(&source);
        let created = created.unwrap();
        assert_eq!(created.summary.chars().count(), SUMMARY_MAX_CHARS);
        assert_eq!(
            created.due_date.as_deref(),
            Some("2027-02-10"),
            "the due date wins over a start after it"
        );
        assert_eq!(created.start_date, None);
        assert!(created.fields.is_empty());
        let none = String::new;
        assert_eq!(
            losses,
            [
                (Loss::ParentMissing, none()),
                (Loss::FieldIgnored, "Environnement d'été".to_owned()),
                (Loss::ValueUnknown, "Team: Green".to_owned()),
                (Loss::ValueInvalid, "Story point estimate".to_owned()),
                (Loss::PersonUnknown, "Bob".to_owned()),
                (Loss::DateDropped, none()),
                (Loss::SummaryCut, none()),
            ]
        );
    }

    #[test]
    fn a_field_its_type_does_not_have_is_left_out() {
        let fields = BTreeMap::from([("f1".to_owned(), SourceValue::Number(1.0))]);
        let mut source = ticket(&fields);
        source.type_id = "d";
        let (created, losses) = prepared(&source);
        assert!(created.unwrap().fields.is_empty());
        assert_eq!(losses[0].0, Loss::FieldNotApplicable);
    }

    #[test]
    fn a_subtask_needs_its_parent_and_others_lose_it() {
        let fields = BTreeMap::new();
        let under = |type_id, same_project| {
            Some(Parent {
                type_id,
                same_project,
            })
        };
        let run = |type_id, parent| {
            let (created, losses) = prepared(&SourceTicket {
                type_id,
                has_parent: true,
                parent,
                ..ticket(&fields)
            });
            (
                created.map(|c| c.keeps_parent),
                losses.into_iter().map(|l| l.0).collect::<Vec<_>>(),
            )
        };
        assert_eq!(run("u", under(TASK, true)), (Some(true), vec![]));
        for orphan in [None, under(TASK, false), under(EPIC, true)] {
            assert_eq!(run("u", orphan), (None, vec![Loss::SubtaskWithoutParent]));
        }
        assert_eq!(run("t", under(EPIC, true)), (Some(true), vec![]));
        assert_eq!(
            run("t", under(BUG, true)),
            (Some(false), vec![Loss::ParentNotAllowed])
        );
        assert_eq!(
            run("t", under(EPIC, false)),
            (Some(false), vec![Loss::ParentMissing])
        );
    }

    #[test]
    fn an_unmapped_type_creates_nothing() {
        let fields = BTreeMap::new();
        let mut source = ticket(&fields);
        source.type_id = "new";
        assert_eq!(prepared(&source), (None, vec![(Loss::Unmapped, String::new())]));
    }

    #[test]
    fn links_read_from_either_side_and_unknown_kinds_relate() {
        assert_eq!(relation("Blocks", true), (Relation::Blocks, true));
        assert_eq!(relation("Blocks", false), (Relation::BlockedBy, true));
        assert_eq!(relation("Duplicate", false), (Relation::DuplicatedBy, true));
        assert_eq!(relation("Cloners", true), (Relation::RelatesTo, false));
        // Of OpenProject, read either way.
        for (kind, reverse, expected) in [
            ("blocks", "blocked", Relation::Blocks),
            ("duplicates", "duplicated", Relation::Duplicates),
            ("requires", "required", Relation::DependsOn),
            ("follows", "precedes", Relation::DependsOn),
        ] {
            assert_eq!(relation(kind, true), (expected, true), "{kind}");
            assert_eq!(relation(reverse, false), (expected, true), "{reverse}");
            assert_eq!(relation(kind, false), relation(reverse, true), "{kind}");
        }
        for unknown in ["includes", "partof"] {
            assert_eq!(relation(unknown, true), (Relation::RelatesTo, false));
        }
    }

    #[test]
    fn parents_come_before_their_children() {
        assert_eq!(depths(&[Some(1), Some(2), None, None]), [2, 1, 0, 0]);
        assert_eq!(depths(&[Some(1), Some(0)]), [1, 1], "a cycle ends");
    }

    #[test]
    fn states_and_losses_round_trip() {
        for state in State::ALL {
            assert_eq!(State::parse(state.as_str()), Some(state));
            assert!(!(state.is_running() && state.can_map()));
        }
        for loss in Loss::ALL {
            assert_eq!(Loss::parse(loss.as_str()), Some(loss));
        }
        assert_eq!(State::parse("?"), None);
    }

    #[test]
    fn an_author_is_the_member_mapped_else_a_name() {
        let person = |id: &str, name: &str| SourcePerson {
            id: id.to_owned(),
            name: name.to_owned(),
            email: None,
        };
        let catalog = Catalog {
            people: vec![person("a", "Ana"), person("b", "  Bob  "), person("c", " ")],
            ..Catalog::default()
        };
        let mapping = Mapping {
            people: BTreeMap::from([("a".to_owned(), 7)]),
            ..Mapping::default()
        };
        let of = |id| author(id, &mapping, &catalog);
        assert_eq!(of(Some("a")), Author::Member(7));
        assert_eq!(of(Some("b")), Author::Named("Bob".to_owned()));
        assert_eq!(of(Some("c")), Author::Nobody);
        assert_eq!(of(Some("unread")), Author::Nobody);
        assert_eq!(of(None), Author::Nobody);
    }

    #[test]
    fn time_logged_at_once_fits_in_days() {
        assert_eq!(entries_of(0), [0_i32; 0]);
        assert_eq!(entries_of(-60), [0_i32; 0]);
        assert_eq!(entries_of(1), [1]);
        assert_eq!(entries_of(5400), [90]);
        assert_eq!(entries_of(24 * 3600), [1440]);
        assert_eq!(entries_of(40 * 3600), [1440, 960]);
        assert_eq!(entries_of(i64::MAX).len(), 3650);
    }

    #[test]
    fn a_file_comes_within_the_limits_of_uploads() {
        assert_eq!(file_loss(5, 10, 0, None), None);
        assert_eq!(file_loss(0, 10, 0, None), Some(Loss::FileUnavailable));
        assert_eq!(file_loss(11, 10, 0, None), Some(Loss::FileTooLarge));
        assert_eq!(file_loss(5, 10, 6, Some(10)), Some(Loss::FileOverQuota));
        assert_eq!(file_loss(5, 10, 5, Some(10)), None);
    }

    #[test]
    fn a_change_is_settled_by_who_changed_what() {
        let ticket = |source_changed, changed_here, differs| Compared {
            source_changed,
            changed_here,
            differs,
        };
        for rule in [ConflictRule::Keep, ConflictRule::Overwrite, ConflictRule::Report] {
            assert_eq!(ConflictRule::parse(rule.as_str()), Some(rule));
            // No change, at the source, here, on both sides.
            assert_eq!(settle(ticket(false, false, false), rule), Settled::Same);
            assert_eq!(settle(ticket(true, false, true), rule), Settled::Update);
            assert_eq!(settle(ticket(false, true, true), rule), Settled::Same);
            assert_eq!(settle(ticket(true, true, true), rule), Settled::Conflict(rule));
            // The same change on both sides.
            assert_eq!(settle(ticket(true, true, false), rule), Settled::Same);
        }
        assert_eq!(ConflictRule::parse("?"), None);
        assert_eq!(ConflictRule::default(), ConflictRule::Report);
    }

    #[test]
    fn what_was_chosen_carries_over_as_far_as_it_exists() {
        let labels = Labels::new();
        let status = |id| TargetStatus {
            id,
            key: "s",
            labels: &labels,
            category: Category::Todo,
        };
        let kind = |id, statuses| TargetType {
            id,
            key: "t",
            labels: &labels,
            is_subtask: false,
            statuses,
        };
        let types = [
            kind(1, vec![status(11), status(12)]),
            kind(2, vec![status(12), status(21)]),
        ];
        let options = Options::default();
        let field = |id| TargetField {
            id,
            key: "f",
            labels: &labels,
            kind: Kind::Date,
            options: &options,
        };
        let fields = [field(51), field(52)];
        let type_to = |id, statuses: &[(&str, u128)]| TypeTarget {
            type_id: Some(id),
            statuses: statuses.iter().map(|(s, id)| ((*s).to_owned(), *id)).collect(),
        };
        let of = |fields: &[(&str, FieldTarget)]| -> BTreeMap<String, FieldTarget> {
            fields.iter().map(|(id, t)| ((*id).to_owned(), *t)).collect()
        };
        let proposed = Mapping {
            types: BTreeMap::from([
                (
                    "bug".to_owned(),
                    type_to(1, &[("open", 11), ("new", 12), ("old", 11)]),
                ),
                ("task".to_owned(), type_to(1, &[("open", 11)])),
            ]),
            fields: of(&[
                ("start", FieldTarget::Create),
                ("end", FieldTarget::Field(51)),
                ("new", FieldTarget::Field(52)),
                ("gone", FieldTarget::Create),
            ]),
            priorities: BTreeMap::from([("High".to_owned(), Priority::High)]),
            people: BTreeMap::from([("bob".to_owned(), 91), ("new".to_owned(), 92)]),
        };
        let saved = Mapping {
            types: BTreeMap::from([
                // A status of it no longer exists.
                ("bug".to_owned(), type_to(2, &[("open", 21), ("old", 99)])),
                // Nor does this type.
                ("task".to_owned(), type_to(3, &[("open", 31)])),
            ]),
            fields: of(&[
                ("start", FieldTarget::StartDate),
                ("end", FieldTarget::Field(52)),
                ("gone", FieldTarget::Field(59)),
            ]),
            priorities: BTreeMap::from([("High".to_owned(), Priority::Low)]),
            people: BTreeMap::from([("bob".to_owned(), 93)]),
        };
        let mapping = carry_over(proposed, &saved, &types, &fields);
        assert_eq!(mapping.types["bug"], type_to(2, &[("open", 21), ("new", 12)]));
        assert_eq!(mapping.types["task"], type_to(1, &[("open", 11)]));
        assert_eq!(
            mapping.fields,
            of(&[
                ("start", FieldTarget::StartDate),
                ("end", FieldTarget::Field(52)),
                // Its place was taken by what was chosen.
                ("new", FieldTarget::Ignore),
                ("gone", FieldTarget::Create),
            ])
        );
        assert_eq!(mapping.priorities["High"], Priority::Low);
        assert_eq!(
            mapping.people,
            BTreeMap::from([("bob".to_owned(), 93), ("new".to_owned(), 92)])
        );
    }
}
