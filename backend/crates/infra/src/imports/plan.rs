//! What the tickets read become: the mapping of an import applied to the
//! configuration its projects use, the dry run, then the creation of the
//! fields, the projects, the tickets and their links.

use std::collections::BTreeSet;

use domain::audit::{Action, Origin};
use domain::configuration::{Item as ChangedItem, ItemKind};
use domain::dependencies::MAX_LAG_DAYS;
use domain::hierarchy::{Health, NodeType, is_project_key};
use domain::import::{
    Catalog, FieldOfTypes, FieldTarget, Finding, Loss, Mapping, Member, Plan, Prepared, SourceTicket,
    TargetField, TargetStatus, TargetType,
};
use domain::issues::Parent;
use domain::links::{Link, validate_link};
use domain::validation::FieldError;
use domain::workflows::Category;
use sqlx::postgres::PgConnection;
use time::Date;
use time::format_description::well_known::Iso8601;
use uuid::Uuid;

use super::docs::{MappingDoc, ReportDoc};
use super::{Import, ImportProject, Item, Part, ProjectTarget, ToLink};
use crate::audit::{Author, Entry};
use crate::fields::{Field, FieldFields};
use crate::tickets::content::{Content, ContentError, type_ids_of};

/// Languages a field added by an import is named in.
const LOCALES: [&str; 2] = ["fr", "en"];

/// Why an import cannot go on without an admin.
#[derive(Debug)]
pub enum PlanError {
    Database(sqlx::Error),
    /// The configuration is gone, changed, or being edited; a project or its
    /// key is no longer free… A stable code.
    Stopped(&'static str),
    /// Another import created the same ticket meanwhile: to try again.
    Raced,
}

impl From<sqlx::Error> for PlanError {
    fn from(err: sqlx::Error) -> Self {
        Self::Database(err)
    }
}

impl From<ContentError> for PlanError {
    fn from(err: ContentError) -> Self {
        match err {
            ContentError::NotFound => Self::Stopped("config_missing"),
            ContentError::Database(err) => Self::Database(err),
        }
    }
}

/// The types of `content` as targets of a mapping.
pub fn target_types(content: &Content) -> Vec<TargetType<'_>> {
    content
        .types
        .iter()
        .map(|t| TargetType {
            id: t.item_id.as_u128(),
            key: &t.key,
            labels: &t.label_translations,
            is_subtask: t.is_subtask,
            statuses: t
                .workflow_id
                .into_iter()
                .flat_map(|w| content.workflows.statuses_of(w))
                .map(|s| TargetStatus {
                    id: s.item_id.as_u128(),
                    key: &s.key,
                    labels: &s.label_translations,
                    category: Category::parse(&s.category).unwrap_or(Category::Todo),
                })
                .collect(),
        })
        .collect()
}

fn target_field(field: &Field) -> TargetField<'_> {
    TargetField {
        id: field.item_id.as_u128(),
        key: &field.key,
        labels: &field.label_translations,
        kind: field.kind,
        options: &field.options,
    }
}

/// The fields of `content` as targets of a mapping: not the calculated
/// ones, which take no value.
pub fn target_fields(content: &Content) -> Vec<TargetField<'_>> {
    content
        .fields
        .iter()
        .filter(|f| !f.options.is_calculated())
        .map(target_field)
        .collect()
}

/// The mapping suggested for `catalog` with the configuration `content`.
pub async fn propose(
    conn: &mut PgConnection,
    catalog: &Catalog,
    content: &Content,
) -> Result<Mapping, sqlx::Error> {
    let members = sqlx::query!(
        r#"
        SELECT a.id, a.display_name, a.email
        FROM membership m JOIN account a ON a.id = m.account_id
        WHERE m.status = 'active'
        "#
    )
    .fetch_all(conn)
    .await?;
    let members: Vec<Member<'_>> = members
        .iter()
        .map(|m| Member {
            id: m.id.as_u128(),
            name: &m.display_name,
            email: &m.email,
        })
        .collect();
    Ok(domain::import::propose(
        catalog,
        &target_types(content),
        &target_fields(content),
        &members,
    ))
}

/// `proposed` with what was `saved` for an earlier import, as far as it
/// still holds.
pub async fn carry_over(
    conn: &mut PgConnection,
    proposed: Mapping,
    saved: &Mapping,
    content: &Content,
) -> Result<Mapping, sqlx::Error> {
    let mut mapping =
        domain::import::carry_over(proposed, saved, &target_types(content), &target_fields(content));
    let ids: Vec<Uuid> = mapping.people.values().map(|id| Uuid::from_u128(*id)).collect();
    let members = crate::rule_references::members(conn, &ids).await?;
    mapping
        .people
        .retain(|_, account| members.iter().any(|(id, _)| id.as_u128() == *account));
    Ok(mapping)
}

/// The errors of a mapping: what `domain` checks, and the members that do
/// not exist.
pub async fn validate(
    conn: &mut PgConnection,
    mapping: &Mapping,
    catalog: &Catalog,
    content: &Content,
) -> Result<Vec<FieldError>, sqlx::Error> {
    let mut errors =
        domain::import::validate(mapping, catalog, &target_types(content), &target_fields(content))
            .err()
            .unwrap_or_default();
    let ids: Vec<Uuid> = mapping.people.values().map(|id| Uuid::from_u128(*id)).collect();
    let known: BTreeSet<u128> = crate::rule_references::members(conn, &ids)
        .await?
        .into_iter()
        .map(|(id, _)| id.as_u128())
        .collect();
    errors.extend(
        mapping
            .people
            .iter()
            .filter(|(_, id)| !known.contains(id))
            .map(|(person, _)| FieldError::new(format!("people.{person}"), "unknown_member")),
    );
    Ok(errors)
}

/// Whether the key `key` may be given to a project: no project has it, and
/// no ticket is still found under it.
async fn is_key_free(conn: &mut PgConnection, key: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"
        SELECT NOT EXISTS (SELECT 1 FROM node WHERE key = $1)
           AND NOT EXISTS (SELECT 1 FROM issue_key_alias WHERE starts_with(key, $1 || '-')) AS "free!"
        "#,
        key
    )
    .fetch_one(conn)
    .await
}

/// The errors of where the projects go: each to its own, a new one with a
/// free key, or an existing one of the configuration `config`.
pub async fn validate_targets(
    conn: &mut PgConnection,
    config: Uuid,
    projects: &[ImportProject],
    targets: &[(String, ProjectTarget)],
) -> Result<Vec<FieldError>, sqlx::Error> {
    let mut errors = Vec::new();
    let mut keys = BTreeSet::new();
    let mut existing = BTreeSet::new();
    for project in projects {
        let path = format!("projects.{}", project.external_id);
        let Some((_, target)) = targets.iter().find(|(id, _)| *id == project.external_id) else {
            errors.push(FieldError::new(path, "required"));
            continue;
        };
        match target {
            ProjectTarget::New { .. } if project.since.is_some() && project.project_id.is_some() => {
                errors.push(FieldError::new(format!("{path}.projectId"), "immutable"));
            }
            ProjectTarget::New { key, name } => {
                if name.trim().is_empty() || name.trim().chars().count() > domain::hierarchy::NAME_MAX_CHARS {
                    errors.push(FieldError::new(format!("{path}.name"), "length"));
                }
                if !is_project_key(key) {
                    errors.push(FieldError::new(format!("{path}.key"), "format"));
                } else if !keys.insert(key.as_str()) {
                    errors.push(FieldError::new(format!("{path}.key"), "duplicate"));
                } else if !is_key_free(conn, key).await? {
                    errors.push(FieldError::new(format!("{path}.key"), "taken"));
                }
            }
            ProjectTarget::Existing(id) => {
                let path = format!("{path}.projectId");
                // Its tickets already are in the other one.
                if project.since.is_some() && project.project_id.is_some_and(|known| known != *id) {
                    errors.push(FieldError::new(path, "immutable"));
                    continue;
                }
                match crate::nodes::find(conn, *id).await? {
                    Some(node) if node.node_type == NodeType::Project => {
                        if node.archived {
                            errors.push(FieldError::new(path, "archived"));
                        } else if crate::configs::of_project(conn, *id).await? != Some(config) {
                            errors.push(FieldError::new(path, "other_configuration"));
                        } else if !existing.insert(*id) {
                            errors.push(FieldError::new(path, "duplicate"));
                        }
                    }
                    _ => errors.push(FieldError::new(path, "not_found")),
                }
            }
        }
    }
    for (id, _) in targets {
        if !projects.iter().any(|p| p.external_id == *id) {
            errors.push(FieldError::new(format!("projects.{id}"), "unexpected"));
        }
    }
    Ok(errors)
}

/// The mapping of an import on the configuration of its projects, the
/// fields to add already in it.
#[derive(Debug)]
pub struct Planner {
    content: Content,
    catalog: Catalog,
    mapping: Mapping,
    /// How many of the last fields of `content` are still to add.
    added: usize,
    projects: Vec<ImportProject>,
    /// Run again: the tickets already here are updated, not left alone.
    again: bool,
}

impl Planner {
    /// Loads the plan of `import`, checked again: the configuration, the
    /// projects and the members may have changed since it was saved.
    pub async fn load(conn: &mut PgConnection, import: &Import) -> Result<Self, PlanError> {
        let config = import.config_id.ok_or(PlanError::Stopped("config_missing"))?;
        let contents = super::contents(conn, import.id)
            .await?
            .ok_or(PlanError::Stopped("interrupted"))?;
        let catalog = Catalog::from(contents.catalog);
        let mapping = Mapping::from(&contents.mapping.unwrap_or_default());
        let projects = super::projects(conn, import.id).await?;
        let mut content = Content::of_config(conn, config).await?;
        let errors = validate(conn, &mapping, &catalog, &content).await?;
        // Someone who left since is left out; the rest needs the admin.
        if errors.iter().any(|e| e.code != "unknown_member") {
            return Err(PlanError::Stopped("mapping_outdated"));
        }
        let mut mapping = mapping;
        for error in errors {
            if let Some(person) = error.field.strip_prefix("people.") {
                mapping.people.remove(person);
            }
        }
        let added = Self::add_fields(&mut content, &catalog, &mut mapping);
        Ok(Self {
            content,
            catalog,
            mapping,
            added,
            projects,
            again: import.previous_id.is_some(),
        })
    }

    /// Adds the missing fields of `mapping` to `content`, and maps to them;
    /// how many.
    fn add_fields(content: &mut Content, catalog: &Catalog, mapping: &mut Mapping) -> usize {
        let mut taken: BTreeSet<String> = content.fields.iter().map(|f| f.key.clone()).collect();
        let before = content.fields.len();
        for source in &catalog.fields {
            let Some(target) = mapping.fields.get_mut(&source.id) else {
                continue;
            };
            if *target != FieldTarget::Create {
                continue;
            }
            let Some(new) =
                domain::import::new_field(source, &taken, &LOCALES, || crate::id::new_id().as_u128())
            else {
                continue;
            };
            let item_id = crate::id::new_id();
            *target = FieldTarget::Field(item_id.as_u128());
            taken.insert(new.key.clone());
            content.fields.push(Field {
                item_id,
                key: new.key,
                label_translations: new.labels,
                kind: new.kind,
                options: new.options,
                is_system: false,
                all_types: true,
                issue_type_ids: Vec::new(),
                rules: Vec::new(),
                position: 0,
                version: 1,
            });
        }
        content.fields.len() - before
    }

    fn new_fields(&self) -> &[Field] {
        &self.content.fields[self.content.fields.len() - self.added..]
    }

    /// The names of the fields to add.
    pub fn new_field_names(&self) -> Vec<String> {
        self.new_fields()
            .iter()
            .filter_map(|f| f.label_translations.values().next().cloned())
            .collect()
    }

    /// Who the person `person` of the source is here.
    pub fn author(&self, person: Option<&str>) -> domain::import::Author {
        domain::import::author(person, &self.mapping, &self.catalog)
    }

    pub(super) const fn content(&self) -> &Content {
        &self.content
    }

    /// The fields here the import fills, whatever a ticket has of them.
    pub(super) fn filled(&self) -> impl Iterator<Item = Uuid> {
        self.mapping.fields.values().filter_map(|target| match target {
            FieldTarget::Field(id) => Some(Uuid::from_u128(*id)),
            _ => None,
        })
    }

    pub(super) fn fills_start_date(&self) -> bool {
        self.mapping.fields.values().any(|t| *t == FieldTarget::StartDate)
    }

    pub(super) fn project(&self, external_id: &str) -> Option<&ImportProject> {
        self.projects.iter().find(|p| p.external_id == external_id)
    }

    /// What each of `items` becomes when written: a parent not here by now
    /// never will be, parents come first.
    pub fn prepare_to_write(&self, items: &[Item]) -> Vec<(Option<Prepared>, Vec<Finding>)> {
        let mut missing = items
            .iter()
            .filter(|i| i.parent_here.is_none())
            .filter_map(|i| i.parent_external_id.clone())
            .collect();
        self.prepare(items, &mut missing)
    }

    /// What each of `items` becomes. `refused`: the tickets already refused
    /// by the dry run, which their children cannot sit under; those of
    /// `items` join them.
    pub fn prepare(
        &self,
        items: &[Item],
        refused: &mut BTreeSet<String>,
    ) -> Vec<(Option<Prepared>, Vec<Finding>)> {
        let nodes = self.content.type_nodes();
        let type_ids = type_ids_of(&self.content.fields);
        let fields: Vec<FieldOfTypes<'_>> = self
            .content
            .fields
            .iter()
            .zip(&type_ids)
            .map(|(field, types)| FieldOfTypes {
                field: target_field(field),
                types: (!field.all_types).then_some(types.as_slice()),
            })
            .collect();
        let plan = Plan {
            mapping: &self.mapping,
            catalog: &self.catalog,
            types: &nodes,
            fields: &fields,
        };
        items
            .iter()
            .map(|item| {
                let (prepared, mut findings) = if item.existing.is_some() && !self.again {
                    (None, vec![Finding::new(Loss::AlreadyImported, "")])
                } else {
                    let doc = &item.doc;
                    domain::import::prepare(
                        &SourceTicket {
                            type_id: &item.type_external_id,
                            status_id: &doc.status_id,
                            summary: &doc.summary,
                            priority: doc.priority.as_deref(),
                            reporter: doc.reporter.as_deref(),
                            assignee: doc.assignee.as_deref(),
                            due_date: doc.due_date.as_deref(),
                            fields: &doc.fields,
                            has_parent: item.parent_external_id.is_some(),
                            parent: self.parent(item, refused),
                        },
                        &plan,
                    )
                };
                if prepared.is_some() && item.doc.simplified {
                    findings.push(Finding::new(Loss::TextSimplified, ""));
                }
                // Nothing goes under a ticket refused; one imported earlier
                // is there.
                if prepared.is_none() && item.existing.is_none() {
                    refused.insert(item.external_id.clone());
                }
                (prepared, findings)
            })
            .collect()
    }

    fn parent(&self, item: &Item, refused: &BTreeSet<String>) -> Option<Parent> {
        if let Some((_, type_id, project)) = item.parent_here {
            let own = self.project(&item.project_external_id)?.project_id;
            return Some(Parent {
                type_id: type_id.as_u128(),
                same_project: own == Some(project),
            });
        }
        let (type_id, project) = item.parent_read.as_ref()?;
        if refused.contains(item.parent_external_id.as_ref()?) {
            return None;
        }
        Some(Parent {
            type_id: self.mapping.types.get(type_id)?.type_id?,
            same_project: *project == item.project_external_id,
        })
    }

    /// Adds the fields to the configuration and creates the projects, once,
    /// on behalf of who asked for the import.
    pub async fn set_up(&mut self, conn: &mut PgConnection, import: &Import) -> Result<(), PlanError> {
        let config = import.config_id.ok_or(PlanError::Stopped("config_missing"))?;
        let author = import
            .requested_by
            .ok_or(PlanError::Stopped("requester_missing"))?;
        // The targets, for the projects may have changed since.
        let targets: Vec<(String, ProjectTarget)> = self
            .projects
            .iter()
            .filter_map(|p| {
                let target = if p.creates_project {
                    ProjectTarget::New {
                        key: p.target_key.clone()?,
                        name: p.target_name.clone()?,
                    }
                } else {
                    ProjectTarget::Existing(p.project_id?)
                };
                Some((p.external_id.clone(), target))
            })
            .collect();
        if !validate_targets(conn, config, &self.projects, &targets)
            .await?
            .is_empty()
        {
            return Err(PlanError::Stopped("projects_outdated"));
        }
        if self.added > 0 {
            self.publish_fields(conn, config, author).await?;
        }
        for (external_id, target) in &targets {
            let ProjectTarget::New { key, name } = target else {
                let keeping = self.project(external_id).filter(|p| p.keeps_numbers);
                if let Some(project) = keeping.and_then(|p| p.project_id) {
                    let last = super::last_number(conn, import.id, external_id).await?;
                    crate::issues::reserve_numbers(conn, project, last).await?;
                }
                continue;
            };
            let node = crate::nodes::insert(
                conn,
                &crate::nodes::NewNode {
                    id: crate::id::new_id(),
                    node_type: NodeType::Project,
                    key,
                    fields: crate::nodes::NodeFields {
                        name,
                        key: None,
                        description: "",
                        objectives: "",
                        start_date: None,
                        end_date: None,
                        health: Health::default(),
                        owners: &[author],
                    },
                    parent: None,
                    created_by: author,
                },
            )
            .await?
            .map_err(|_| PlanError::Stopped("projects_outdated"))?;
            crate::configs::assign(conn, node.id, config).await?;
            super::set_project(conn, import.id, external_id, node.id).await?;
            let last = super::last_number(conn, import.id, external_id).await?;
            crate::issues::reserve_numbers(conn, node.id, last).await?;
            if let Some(project) = self.projects.iter_mut().find(|p| p.external_id == *external_id) {
                project.project_id = Some(node.id);
            }
        }
        let report = ReportDoc {
            new_fields: self.new_field_names(),
            ..ReportDoc::default()
        };
        super::mark_prepared(conn, import.id, &MappingDoc::from(&self.mapping), &report).await?;
        self.added = 0;
        Ok(())
    }

    async fn publish_fields(
        &self,
        conn: &mut PgConnection,
        config: Uuid,
        author: Uuid,
    ) -> Result<(), PlanError> {
        let gone = |_| PlanError::Stopped("config_missing");
        // Someone's draft would be published with the fields.
        let current = crate::configs::find(conn, config)
            .await?
            .ok_or(PlanError::Stopped("config_missing"))?;
        if current.draft.is_some() {
            return Err(PlanError::Stopped("config_draft"));
        }
        let draft = crate::configs::open_draft(conn, config, Some(author))
            .await?
            .map_err(gone)?
            .draft
            .ok_or(PlanError::Stopped("config_missing"))?
            .id;
        for field in self.new_fields() {
            crate::fields::insert(
                conn,
                draft,
                field.item_id,
                &field.key,
                field.kind,
                &FieldFields {
                    label_translations: &field.label_translations,
                    options: &field.options,
                    all_types: true,
                    issue_type_ids: &[],
                },
            )
            .await?
            .map_err(|_| PlanError::Stopped("mapping_outdated"))?;
            let change = |kind, id: Uuid| ChangedItem {
                kind,
                id: id.as_u128(),
            };
            crate::configs::record_change(conn, draft, change(ItemKind::Field, field.item_id)).await?;
            for screen in crate::screens::append_field(conn, draft, field.item_id).await? {
                crate::configs::record_change(conn, draft, change(ItemKind::Screen, screen)).await?;
            }
        }
        crate::configs::publish(conn, config, None).await?.map_err(gone)?;
        Ok(())
    }

    /// The number of the new ticket `item`.
    async fn number(
        &self,
        conn: &mut PgConnection,
        project: &ImportProject,
        item: &Item,
    ) -> Result<Number, sqlx::Error> {
        if item.number <= 0 || !(project.creates_project || project.keeps_numbers) {
            return Ok(Number::Next);
        }
        let (Some(id), true) = (project.project_id, project.keeps_numbers) else {
            return Ok(Number::Kept(item.number));
        };
        let prefix = sqlx::query_scalar!(r#"SELECT key AS "key!" FROM node WHERE id = $1"#, id)
            .fetch_one(&mut *conn)
            .await?;
        // Someone may have created a ticket of this number here since.
        let wanted = domain::issues::key(&prefix, item.number.unsigned_abs());
        Ok(match crate::issues::id_of_key(conn, &wanted).await? {
            Some(_) => Number::Taken,
            None => Number::Kept(item.number),
        })
    }

    /// What the numbering of the new ticket `item` would lose.
    pub async fn foresee_number(
        &self,
        conn: &mut PgConnection,
        item: &Item,
    ) -> Result<Option<Finding>, sqlx::Error> {
        let Some(project) = self.project(&item.project_external_id) else {
            return Ok(None);
        };
        let number = self.number(conn, project, item).await?;
        Ok((number == Number::Taken).then(|| Finding::new(Loss::NumberTaken, "")))
    }

    /// Creates the ticket `item` as `prepared`; it, and what its numbering
    /// lost.
    pub async fn write(
        &self,
        conn: &mut PgConnection,
        import: &Import,
        item: &Item,
        prepared: &Prepared,
    ) -> Result<(Uuid, Option<Finding>), PlanError> {
        let project = self
            .project(&item.project_external_id)
            .ok_or(PlanError::Stopped("projects_outdated"))?;
        let project_id = project
            .project_id
            .ok_or(PlanError::Stopped("projects_outdated"))?;
        let key = sqlx::query_scalar!(
            r#"SELECT key AS "key!" FROM node WHERE id = $1 AND archived_at IS NULL"#,
            project_id
        )
        .fetch_optional(&mut *conn)
        .await?
        .ok_or(PlanError::Stopped("projects_outdated"))?;
        let fields: serde_json::Map<String, serde_json::Value> = prepared
            .fields
            .iter()
            .map(|(id, value)| (Uuid::from_u128(*id).to_string(), crate::fields::json_of(value)))
            .collect();
        let number = self.number(conn, project, item).await?;
        let id = crate::id::new_id();
        let issue = crate::issues::import(
            conn,
            &crate::issues::NewIssue {
                id,
                project_id,
                project_key: &key,
                type_id: Uuid::from_u128(prepared.type_id),
                status_id: Uuid::from_u128(prepared.status_id),
                parent_id: item.parent_here.filter(|_| prepared.keeps_parent).map(|p| p.0),
                summary: &prepared.summary,
                description: item.doc.description.as_ref(),
                priority: prepared.priority.as_str(),
                reporter_id: prepared.reporter.map(Uuid::from_u128),
                assignee_id: prepared.assignee.map(Uuid::from_u128),
                start_date: day(prepared.start_date.as_deref()),
                due_date: day(prepared.due_date.as_deref()),
                fields: &serde_json::Value::Object(fields),
            },
            &crate::issues::Imported {
                number: match number {
                    Number::Kept(number) => Some(number),
                    Number::Taken | Number::Next => None,
                },
                created_by: import.requested_by,
                created_at: item.doc.created_at,
                updated_at: item.doc.updated_at.max(item.doc.created_at),
            },
        )
        .await?;
        if !super::insert_ref(conn, import, item, issue).await? {
            return Err(PlanError::Raced);
        }
        crate::audit::record(
            conn,
            issue,
            Author {
                actor_id: import.requested_by,
                origin: Origin::Import,
            },
            &[Entry::action(Action::Created)],
        )
        .await?;
        for person in [prepared.reporter, prepared.assignee].into_iter().flatten() {
            crate::watchers::watch(conn, issue, Uuid::from_u128(person)).await?;
        }
        let lost = (number == Number::Taken).then(|| Finding::new(Loss::NumberTaken, ""));
        Ok((issue, lost))
    }
}

/// The number of a new ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Number {
    /// The one it has at the source: a project an import created keeps them.
    Kept(i32),
    /// The next one: a ticket here has its own.
    Taken,
    /// The next one: the project numbers its tickets itself.
    Next,
}

/// A date of a ticket; out of what can be planned, none.
pub(super) fn day(text: Option<&str>) -> Option<Date> {
    let date = Date::parse(text?, &Iso8601::DATE).ok()?;
    crate::capacity::unplannable(Some(date), None)
        .is_empty()
        .then_some(date)
}

/// How a ticket remembers that `link` was brought.
fn link_part(link: &super::docs::LinkDoc) -> String {
    let side = if link.outward { "out" } else { "in" };
    super::part(Part::Link, &format!("{side}:{}:{}", link.external_id, link.kind))
}

/// Creates the links of `ticket` with the tickets here: how many, and what
/// was lost. One removed here since it was brought does not come back.
pub async fn link(
    conn: &mut PgConnection,
    import: &Import,
    ticket: &ToLink,
) -> Result<(i64, Vec<Finding>), PlanError> {
    let author = import
        .requested_by
        .ok_or(PlanError::Stopped("requester_missing"))?;
    let mut linked = 0;
    let mut findings = Vec::new();
    let mut brought = Vec::new();
    for link in &ticket.doc.links {
        let part = link_part(link);
        if ticket.parts.contains(&part) {
            continue;
        }
        let Some(other) = super::issue_of(conn, import, &link.external_id).await? else {
            findings.push(Finding::new(Loss::LinkOutside, link.external_key.clone()));
            continue;
        };
        brought.push(part);
        let (relation, known) = domain::import::relation(&link.kind, link.outward);
        let new = Link::new(ticket.issue_id.as_u128(), relation, other.as_u128());
        // The other ticket of the pair may have created it.
        let existing: Vec<Link> = crate::links::of_issue(conn, ticket.issue_id)
            .await?
            .iter()
            .map(|l| Link {
                source: l.source_id.as_u128(),
                target: l.target_id.as_u128(),
                link_type: l.link_type,
            })
            .collect();
        if validate_link(&new, &existing).is_err() {
            continue;
        }
        if closes_cycle(conn, &new).await? {
            findings.push(Finding::new(Loss::LinkCycle, link.external_key.clone()));
            continue;
        }
        let is_dependency = domain::gantt::finish_to_start(new.link_type, new.source, new.target).is_some();
        let lag = if is_dependency {
            link.lag.clamp(-MAX_LAG_DAYS, MAX_LAG_DAYS)
        } else {
            0
        };
        if crate::links::insert(conn, crate::id::new_id(), &new, lag, author)
            .await?
            .is_ok()
        {
            linked += 1;
            if !known {
                findings.push(Finding::new(Loss::LinkKindChanged, link.kind.clone()));
            }
        }
    }
    super::remember_parts(conn, import.id, ticket.issue_id, &brought).await?;
    Ok((linked, findings))
}

async fn closes_cycle(conn: &mut PgConnection, link: &Link) -> Result<bool, sqlx::Error> {
    let Some((predecessor, successor)) =
        domain::gantt::finish_to_start(link.link_type, link.source, link.target)
    else {
        return Ok(false);
    };
    crate::links::lock_dependencies(conn).await?;
    let edges: Vec<(u128, u128)> = crate::links::dependencies_from(conn, Uuid::from_u128(successor))
        .await?
        .into_iter()
        .map(|(p, s)| (p.as_u128(), s.as_u128()))
        .collect();
    Ok(domain::dependencies::closes_cycle(&edges, predecessor, successor))
}

/// What the dry run foresees of the links of `items`: those that change or
/// lead outside. Cycles show when they are created.
pub async fn foresee_links(
    conn: &mut PgConnection,
    import: &Import,
    item: &Item,
    refused: &BTreeSet<String>,
) -> Result<Vec<Finding>, sqlx::Error> {
    let mut findings = Vec::new();
    let here = item.existing.as_ref();
    for link in &item.doc.links {
        if here.is_some_and(|known| known.parts.contains(&link_part(link))) {
            continue;
        }
        let read = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM data_import_item WHERE import_id = $1 AND external_id = $2) AS "read!""#,
            import.id,
            link.external_id
        )
        .fetch_one(&mut *conn)
        .await?;
        let comes = read && !refused.contains(&link.external_id);
        if !comes && super::issue_of(conn, import, &link.external_id).await?.is_none() {
            findings.push(Finding::new(Loss::LinkOutside, link.external_key.clone()));
        } else if !domain::import::relation(&link.kind, link.outward).1 {
            findings.push(Finding::new(Loss::LinkKindChanged, link.kind.clone()));
        }
    }
    Ok(findings)
}

/// What an import did of a ticket, or would.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done {
    Created,
    Updated,
    /// Its values stay, what was added to it comes.
    Unchanged,
    /// Changed on both sides; its key here.
    Conflict(String),
    Skipped,
}

/// Counts in `report` the ticket `ticket` and what it lost.
pub fn count(report: &mut ReportDoc, done: Done, findings: &[Finding], ticket: &str) {
    match done {
        Done::Created => report.created += 1,
        Done::Updated => report.updated += 1,
        Done::Unchanged => report.unchanged += 1,
        Done::Conflict(here) => report.add_conflict(ticket, here),
        Done::Skipped => report.skipped += 1,
    }
    for finding in findings {
        report.add(finding, ticket);
    }
}
