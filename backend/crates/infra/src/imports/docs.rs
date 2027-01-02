//! What an import stores as JSON: the catalog of its source, its mapping,
//! the tickets read and its report. The API answers the catalog, the mapping
//! and the report in this form.

use std::collections::BTreeMap;

use domain::fields::Kind;
use domain::import::{
    Catalog, FieldTarget, Finding, Mapping, SourceChoice, SourceField, SourcePerson, SourceStatus,
    SourceType, SourceValue, TypeTarget,
};
use domain::issues::Priority;
use domain::workflows::Category;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportStatus)]
pub struct StatusDoc {
    pub id: String,
    pub name: String,
    pub category: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportType)]
pub struct TypeDoc {
    pub id: String,
    pub name: String,
    pub is_subtask: bool,
    pub statuses: Vec<StatusDoc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportChoice)]
pub struct ChoiceDoc {
    pub name: String,
    #[serde(default)]
    #[schema(required = true)]
    pub children: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportField)]
pub struct FieldDoc {
    pub id: String,
    pub name: String,
    #[schema(required = true)]
    pub kind: Option<String>,
    /// The import can add it to the configuration.
    #[serde(default)]
    #[schema(required = true)]
    pub can_create: bool,
    #[serde(default)]
    #[schema(required = true)]
    pub choices: Vec<ChoiceDoc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportPerson)]
pub struct PersonDoc {
    pub id: String,
    pub name: String,
    #[schema(required = true)]
    pub email: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(as = ImportCatalog)]
pub struct CatalogDoc {
    #[schema(required = true)]
    pub types: Vec<TypeDoc>,
    #[schema(required = true)]
    pub fields: Vec<FieldDoc>,
    #[schema(required = true)]
    pub priorities: Vec<String>,
    #[schema(required = true)]
    pub people: Vec<PersonDoc>,
}

impl From<&Catalog> for CatalogDoc {
    fn from(catalog: &Catalog) -> Self {
        Self {
            types: catalog
                .types
                .iter()
                .map(|t| TypeDoc {
                    id: t.id.clone(),
                    name: t.name.clone(),
                    is_subtask: t.is_subtask,
                    statuses: t
                        .statuses
                        .iter()
                        .map(|s| StatusDoc {
                            id: s.id.clone(),
                            name: s.name.clone(),
                            category: s.category.as_str().to_owned(),
                        })
                        .collect(),
                })
                .collect(),
            fields: catalog
                .fields
                .iter()
                .map(|f| FieldDoc {
                    id: f.id.clone(),
                    name: f.name.clone(),
                    kind: f.kind.map(|k| k.as_str().to_owned()),
                    can_create: domain::import::can_create(f),
                    choices: f
                        .choices
                        .iter()
                        .map(|c| ChoiceDoc {
                            name: c.name.clone(),
                            children: c.children.clone(),
                        })
                        .collect(),
                })
                .collect(),
            priorities: catalog.priorities.clone(),
            people: catalog
                .people
                .iter()
                .map(|p| PersonDoc {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    email: p.email.clone(),
                })
                .collect(),
        }
    }
}

impl From<CatalogDoc> for Catalog {
    fn from(doc: CatalogDoc) -> Self {
        Self {
            types: doc
                .types
                .into_iter()
                .map(|t| SourceType {
                    id: t.id,
                    name: t.name,
                    is_subtask: t.is_subtask,
                    statuses: t
                        .statuses
                        .into_iter()
                        .map(|s| SourceStatus {
                            category: Category::parse(&s.category).unwrap_or(Category::Todo),
                            id: s.id,
                            name: s.name,
                        })
                        .collect(),
                })
                .collect(),
            fields: doc
                .fields
                .into_iter()
                .map(|f| SourceField {
                    id: f.id,
                    name: f.name,
                    kind: f.kind.as_deref().and_then(Kind::parse),
                    choices: f
                        .choices
                        .into_iter()
                        .map(|c| SourceChoice {
                            name: c.name,
                            children: c.children,
                        })
                        .collect(),
                })
                .collect(),
            priorities: doc.priorities,
            people: doc
                .people
                .into_iter()
                .map(|p| SourcePerson {
                    id: p.id,
                    name: p.name,
                    email: p.email,
                })
                .collect(),
        }
    }
}

/// Adds what `page` uses to `catalog`.
pub fn merge(catalog: &mut Catalog, page: Catalog) {
    for new in page.types {
        match catalog.types.iter_mut().find(|t| t.id == new.id) {
            Some(known) => {
                for status in new.statuses {
                    if !known.statuses.iter().any(|s| s.id == status.id) {
                        known.statuses.push(status);
                    }
                }
            }
            None => catalog.types.push(new),
        }
    }
    for new in page.fields {
        match catalog.fields.iter_mut().find(|f| f.id == new.id) {
            Some(known) => {
                for choice in new.choices {
                    match known.choices.iter_mut().find(|c| c.name == choice.name) {
                        Some(same) => {
                            for child in choice.children {
                                if !same.children.contains(&child) {
                                    same.children.push(child);
                                }
                            }
                        }
                        None => known.choices.push(choice),
                    }
                }
            }
            None => catalog.fields.push(new),
        }
    }
    for priority in page.priorities {
        if !catalog.priorities.contains(&priority) {
            catalog.priorities.push(priority);
        }
    }
    for person in page.people {
        if !catalog.people.iter().any(|p| p.id == person.id) {
            catalog.people.push(person);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ImportTypeMapping)]
pub struct TypeTargetDoc {
    #[schema(required = true)]
    pub type_id: Option<Uuid>,
    #[serde(default)]
    #[schema(required = true)]
    pub statuses: BTreeMap<String, Uuid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ImportFieldAction)]
pub enum FieldAction {
    Ignore,
    StartDate,
    Map,
    Create,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ImportFieldMapping)]
pub struct FieldTargetDoc {
    pub action: FieldAction,
    /// With `map`.
    #[serde(default)]
    pub field_id: Option<Uuid>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
#[schema(as = ImportMapping)]
pub struct MappingDoc {
    #[schema(required = true)]
    pub types: BTreeMap<String, TypeTargetDoc>,
    #[schema(required = true)]
    pub fields: BTreeMap<String, FieldTargetDoc>,
    #[schema(required = true)]
    pub priorities: BTreeMap<String, String>,
    #[schema(required = true)]
    pub people: BTreeMap<String, Uuid>,
}

impl From<&Mapping> for MappingDoc {
    fn from(mapping: &Mapping) -> Self {
        let field = |target: &FieldTarget| {
            let (action, field_id) = match target {
                FieldTarget::Ignore => (FieldAction::Ignore, None),
                FieldTarget::StartDate => (FieldAction::StartDate, None),
                FieldTarget::Field(id) => (FieldAction::Map, Some(Uuid::from_u128(*id))),
                FieldTarget::Create => (FieldAction::Create, None),
            };
            FieldTargetDoc { action, field_id }
        };
        Self {
            types: mapping
                .types
                .iter()
                .map(|(id, t)| {
                    let target = TypeTargetDoc {
                        type_id: t.type_id.map(Uuid::from_u128),
                        statuses: t
                            .statuses
                            .iter()
                            .map(|(id, s)| (id.clone(), Uuid::from_u128(*s)))
                            .collect(),
                    };
                    (id.clone(), target)
                })
                .collect(),
            fields: mapping
                .fields
                .iter()
                .map(|(id, t)| (id.clone(), field(t)))
                .collect(),
            priorities: mapping
                .priorities
                .iter()
                .map(|(name, p)| (name.clone(), p.as_str().to_owned()))
                .collect(),
            people: mapping
                .people
                .iter()
                .map(|(id, a)| (id.clone(), Uuid::from_u128(*a)))
                .collect(),
        }
    }
}

impl From<&MappingDoc> for Mapping {
    fn from(doc: &MappingDoc) -> Self {
        Self {
            types: doc
                .types
                .iter()
                .map(|(id, t)| {
                    let target = TypeTarget {
                        type_id: t.type_id.map(|id| id.as_u128()),
                        statuses: t
                            .statuses
                            .iter()
                            .map(|(id, s)| (id.clone(), s.as_u128()))
                            .collect(),
                    };
                    (id.clone(), target)
                })
                .collect(),
            fields: doc
                .fields
                .iter()
                .map(|(id, t)| {
                    let target = match (t.action, t.field_id) {
                        (FieldAction::Ignore, _) => FieldTarget::Ignore,
                        (FieldAction::StartDate, _) => FieldTarget::StartDate,
                        (FieldAction::Create, _) => FieldTarget::Create,
                        // Without a field: one that does not exist, refused.
                        (FieldAction::Map, field) => FieldTarget::Field(field.unwrap_or_default().as_u128()),
                    };
                    (id.clone(), target)
                })
                .collect(),
            priorities: doc
                .priorities
                .iter()
                .filter_map(|(name, p)| Some((name.clone(), Priority::parse(p)?)))
                .collect(),
            people: doc
                .people
                .iter()
                .map(|(id, a)| (id.clone(), a.as_u128()))
                .collect(),
        }
    }
}

/// A value of a field of the source, as stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ValueDoc {
    Text(String),
    Number(f64),
    Date(String),
    DateTime(String),
    Names(Vec<String>),
    Path(Vec<String>),
    People(Vec<String>),
    Flag(bool),
}

impl From<SourceValue> for ValueDoc {
    fn from(value: SourceValue) -> Self {
        match value {
            SourceValue::Text(v) => Self::Text(v),
            SourceValue::Number(v) => Self::Number(v),
            SourceValue::Date(v) => Self::Date(v),
            SourceValue::DateTime(v) => Self::DateTime(v),
            SourceValue::Names(v) => Self::Names(v),
            SourceValue::Path(v) => Self::Path(v),
            SourceValue::People(v) => Self::People(v),
            SourceValue::Flag(v) => Self::Flag(v),
        }
    }
}

impl From<ValueDoc> for SourceValue {
    fn from(value: ValueDoc) -> Self {
        match value {
            ValueDoc::Text(v) => Self::Text(v),
            ValueDoc::Number(v) => Self::Number(v),
            ValueDoc::Date(v) => Self::Date(v),
            ValueDoc::DateTime(v) => Self::DateTime(v),
            ValueDoc::Names(v) => Self::Names(v),
            ValueDoc::Path(v) => Self::Path(v),
            ValueDoc::People(v) => Self::People(v),
            ValueDoc::Flag(v) => Self::Flag(v),
        }
    }
}

mod values {
    use std::collections::BTreeMap;

    use domain::import::SourceValue;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::ValueDoc;

    pub(super) fn serialize<S: Serializer>(
        values: &BTreeMap<String, SourceValue>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let docs: BTreeMap<&String, ValueDoc> = values.iter().map(|(id, v)| (id, v.clone().into())).collect();
        docs.serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<String, SourceValue>, D::Error> {
        let docs = BTreeMap::<String, ValueDoc>::deserialize(deserializer)?;
        Ok(docs.into_iter().map(|(id, v)| (id, v.into())).collect())
    }
}

/// A link of a ticket of the source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkDoc {
    /// Its kind, as the source names it.
    pub kind: String,
    /// Read from this ticket to the other.
    pub outward: bool,
    pub external_id: String,
    pub external_key: String,
    /// Days between the end of one and the start of the other, for a
    /// dependency.
    #[serde(default)]
    pub lag: i32,
}

/// A comment of a ticket of the source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommentDoc {
    pub external_id: String,
    pub author: Option<String>,
    /// A document of the editor, already converted, and its HTML.
    pub content: serde_json::Value,
    pub content_html: String,
    /// Converting it lost some of its form.
    pub simplified: bool,
    /// Shown to the requester at the source; internal otherwise.
    pub public: bool,
    /// Only some of those who see the ticket see it at the source.
    pub restricted: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub edited_at: Option<OffsetDateTime>,
}

/// Time logged on a ticket of the source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkDoc {
    pub external_id: String,
    pub author: Option<String>,
    /// The day it was spent, as the source says it.
    pub date: time::Date,
    pub seconds: i64,
    pub comment: Option<String>,
    pub restricted: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// A file of a ticket of the source: what describes it, not its content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDoc {
    pub external_id: String,
    pub author: Option<String>,
    pub name: String,
    pub size: u64,
    pub media_type: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// A ticket of the source, apart from its place (project, type, parent),
/// which the database needs as columns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TicketDoc {
    pub summary: String,
    pub status_id: String,
    /// A document of the editor, already converted.
    pub description: Option<serde_json::Value>,
    /// Converting it lost some of its form.
    pub simplified: bool,
    pub priority: Option<String>,
    pub reporter: Option<String>,
    pub assignee: Option<String>,
    pub due_date: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    #[serde(with = "values")]
    pub fields: BTreeMap<String, SourceValue>,
    pub links: Vec<LinkDoc>,
    #[serde(default)]
    pub comments: Vec<CommentDoc>,
    #[serde(default)]
    pub work: Vec<WorkDoc>,
    #[serde(default)]
    pub files: Vec<FileDoc>,
    /// Read for its time alone: the source does not date the ticket by it.
    #[serde(default)]
    pub time_changed: bool,
}

/// Tickets that lost the same thing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportFinding)]
pub struct FindingDoc {
    pub loss: String,
    /// The name of a field, of a value or of someone; empty for the ticket.
    pub about: String,
    pub count: i64,
    /// Keys of the first of them.
    pub examples: Vec<String>,
}

/// A ticket changed on both sides since the last import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportConflict)]
pub struct ConflictDoc {
    /// Its key at the source.
    pub external_key: String,
    /// Its key here.
    pub key: String,
}

/// What an import does, foreseen by the dry run then counted for real.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(as = ImportReport)]
pub struct ReportDoc {
    #[schema(required = true)]
    pub created: i64,
    /// Tickets imported earlier whose values are replaced by those of the
    /// source, without a conflict.
    #[schema(required = true)]
    pub updated: i64,
    /// Tickets imported earlier whose values stay: only what was added to
    /// them comes.
    #[schema(required = true)]
    pub unchanged: i64,
    /// Tickets changed on both sides: the rule of the import applies.
    #[schema(required = true)]
    pub conflicts: i64,
    /// The first 500 of them.
    #[schema(required = true)]
    pub conflict_tickets: Vec<ConflictDoc>,
    /// Tickets left out, or as they are.
    #[schema(required = true)]
    pub skipped: i64,
    #[schema(required = true)]
    pub linked: i64,
    #[schema(required = true)]
    pub comments: i64,
    #[schema(required = true)]
    pub time_entries: i64,
    /// Files copied; each then goes through the antivirus.
    #[schema(required = true)]
    pub files: i64,
    /// Files still to copy, once the tickets are created.
    #[schema(required = true)]
    pub files_left: i64,
    /// Names of the fields added to the configuration.
    #[schema(required = true)]
    pub new_fields: Vec<String>,
    #[schema(required = true)]
    pub findings: Vec<FindingDoc>,
}

/// Examples kept per finding.
const EXAMPLES: usize = 10;
/// Conflicts named.
const MAX_CONFLICTS: usize = 500;
/// Most findings told apart; the next ones lose what they are about.
const MAX_FINDINGS: usize = 500;

impl ReportDoc {
    /// The tickets handled.
    pub fn handled(&self) -> i32 {
        let all = self.created + self.updated + self.unchanged + self.conflicts + self.skipped;
        i32::try_from(all).unwrap_or(i32::MAX)
    }

    /// Counts the conflict of the ticket `external_key`, `key` here.
    pub fn add_conflict(&mut self, external_key: &str, key: String) {
        self.conflicts += 1;
        if self.conflict_tickets.len() < MAX_CONFLICTS {
            self.conflict_tickets.push(ConflictDoc {
                external_key: external_key.to_owned(),
                key,
            });
        }
    }

    /// Counts `finding` for the ticket `ticket`.
    pub fn add(&mut self, finding: &Finding, ticket: &str) {
        let loss = finding.loss.as_str();
        let known = self
            .findings
            .iter()
            .position(|f| f.loss == loss && f.about == finding.about);
        let about = if known.is_none() && self.findings.len() >= MAX_FINDINGS {
            ""
        } else {
            &finding.about
        };
        let at = known.or_else(|| {
            self.findings
                .iter()
                .position(|f| f.loss == loss && f.about == about)
        });
        if let Some(found) = at.and_then(|at| self.findings.get_mut(at)) {
            found.count += 1;
            if found.examples.len() < EXAMPLES {
                found.examples.push(ticket.to_owned());
            }
            return;
        }
        self.findings.push(FindingDoc {
            loss: loss.to_owned(),
            about: about.to_owned(),
            count: 1,
            examples: vec![ticket.to_owned()],
        });
    }
}

#[cfg(test)]
mod tests {
    use domain::import::Loss;

    use super::*;

    fn field(id: &str, choices: &[(&str, &[&str])]) -> SourceField {
        SourceField {
            id: id.to_owned(),
            name: id.to_uppercase(),
            kind: Some(Kind::CascadingSelect),
            choices: choices
                .iter()
                .map(|(name, children)| SourceChoice {
                    name: (*name).to_owned(),
                    children: children.iter().map(|c| (*c).to_owned()).collect(),
                })
                .collect(),
        }
    }

    fn page(status: &str, choices: &[(&str, &[&str])]) -> Catalog {
        Catalog {
            types: vec![SourceType {
                id: "1".to_owned(),
                name: "Task".to_owned(),
                is_subtask: false,
                statuses: vec![SourceStatus {
                    id: status.to_owned(),
                    name: status.to_uppercase(),
                    category: Category::Done,
                }],
            }],
            fields: vec![field("zone", choices)],
            priorities: vec!["High".to_owned()],
            people: vec![SourcePerson {
                id: "p".to_owned(),
                name: "P".to_owned(),
                email: None,
            }],
        }
    }

    #[test]
    fn pages_add_up_without_repeating() {
        let mut catalog = Catalog::default();
        merge(&mut catalog, page("a", &[("EU", &["FR"])]));
        merge(&mut catalog, page("b", &[("EU", &["FR", "DE"]), ("US", &[])]));
        assert_eq!(catalog.types[0].statuses.len(), 2);
        assert_eq!(catalog.fields[0].choices[0].children, ["FR", "DE"]);
        assert_eq!(catalog.fields[0].choices.len(), 2);
        assert_eq!((catalog.priorities.len(), catalog.people.len()), (1, 1));
        let stored = serde_json::to_value(CatalogDoc::from(&catalog)).unwrap();
        let read: CatalogDoc = serde_json::from_value(stored).unwrap();
        assert_eq!(Catalog::from(read), catalog);
    }

    #[test]
    fn a_mapping_reads_back() {
        let mapping = Mapping {
            types: BTreeMap::from([(
                "1".to_owned(),
                TypeTarget {
                    type_id: Some(5),
                    statuses: BTreeMap::from([("s".to_owned(), 6)]),
                },
            )]),
            fields: BTreeMap::from([
                ("a".to_owned(), FieldTarget::Ignore),
                ("b".to_owned(), FieldTarget::StartDate),
                ("c".to_owned(), FieldTarget::Field(7)),
                ("d".to_owned(), FieldTarget::Create),
            ]),
            priorities: BTreeMap::from([("Major".to_owned(), Priority::High)]),
            people: BTreeMap::from([("p".to_owned(), 8)]),
        };
        let stored = serde_json::to_value(MappingDoc::from(&mapping)).unwrap();
        assert_eq!(stored["fields"]["c"]["action"], "map");
        let read: MappingDoc = serde_json::from_value(stored).unwrap();
        assert_eq!(Mapping::from(&read), mapping);
    }

    #[test]
    fn a_ticket_reads_back_with_its_values() {
        let ticket = TicketDoc {
            time_changed: false,
            summary: "S".to_owned(),
            status_id: "1".to_owned(),
            description: None,
            simplified: false,
            priority: None,
            reporter: None,
            assignee: None,
            due_date: None,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
            fields: BTreeMap::from([
                ("n".to_owned(), SourceValue::Number(1.5)),
                ("p".to_owned(), SourceValue::People(vec!["x".to_owned()])),
                ("f".to_owned(), SourceValue::Flag(true)),
                ("d".to_owned(), SourceValue::DateTime("t".to_owned())),
            ]),
            links: Vec::new(),
            comments: vec![CommentDoc {
                external_id: "1".to_owned(),
                author: None,
                content: serde_json::json!({"type": "doc"}),
                content_html: "<p>A</p>".to_owned(),
                simplified: false,
                public: true,
                restricted: false,
                created_at: OffsetDateTime::UNIX_EPOCH,
                edited_at: Some(OffsetDateTime::UNIX_EPOCH),
            }],
            work: vec![WorkDoc {
                external_id: "2".to_owned(),
                author: Some("x".to_owned()),
                date: OffsetDateTime::UNIX_EPOCH.date(),
                seconds: 60,
                comment: None,
                restricted: true,
                created_at: OffsetDateTime::UNIX_EPOCH,
            }],
            files: vec![FileDoc {
                external_id: "3".to_owned(),
                author: None,
                name: "a.txt".to_owned(),
                size: 1,
                media_type: None,
                created_at: OffsetDateTime::UNIX_EPOCH,
            }],
        };
        let mut stored = serde_json::to_value(&ticket).unwrap();
        assert_eq!(
            serde_json::from_value::<TicketDoc>(stored.clone()).unwrap(),
            ticket
        );
        // Read before comments, time and files were.
        for added in ["comments", "work", "files"] {
            stored.as_object_mut().unwrap().remove(added);
        }
        let earlier: TicketDoc = serde_json::from_value(stored).unwrap();
        assert!(earlier.comments.is_empty() && earlier.work.is_empty() && earlier.files.is_empty());
    }

    #[test]
    fn findings_are_counted_with_a_few_examples() {
        let mut report = ReportDoc::default();
        for n in 0..15 {
            report.add(&Finding::new(Loss::ValueUnknown, "Team: X"), &format!("A-{n}"));
        }
        assert_eq!(report.findings.len(), 1);
        assert_eq!(report.findings[0].count, 15);
        assert_eq!(report.findings[0].examples.len(), EXAMPLES);
        for n in 0..MAX_FINDINGS + 10 {
            report.add(&Finding::new(Loss::PersonUnknown, n.to_string()), "A-1");
        }
        assert_eq!(report.findings.len(), MAX_FINDINGS + 1);
        assert_eq!(report.findings[MAX_FINDINGS].count, 11);
    }

    #[test]
    fn a_report_counts_every_conflict_and_names_the_first_ones() {
        let mut report = ReportDoc {
            created: 1,
            skipped: 2,
            ..ReportDoc::default()
        };
        for n in 0..=MAX_CONFLICTS {
            report.add_conflict(&format!("SUP-{n}"), format!("OPS-{n}"));
        }
        assert_eq!(report.conflict_tickets.len(), MAX_CONFLICTS);
        assert_eq!(report.conflict_tickets[3].key, "OPS-3");
        assert_eq!(report.handled(), 504);
        // One of before conflicts existed still reads.
        let old: ReportDoc = serde_json::from_str(r#"{"created": 3}"#).unwrap();
        assert_eq!((old.created, old.conflicts), (3, 0));
    }
}
