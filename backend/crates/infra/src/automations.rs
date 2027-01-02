//! SQL of the automation rules of a configuration version (P02-US03), of
//! their immediate switch and of the log of their runs. Row-level security
//! scopes every query to the current tenant. Rules in
//! [`domain::automation`]; what runs them is [`crate::automation_runs`].

use std::collections::{BTreeMap, BTreeSet};

use domain::automation::{
    Action, Assignee, FieldRef, Frequency, NewValue, Place, References, Rule, Schedule, Status, TicketField,
    Trigger, TriggerKind,
};
use domain::notifications::{RecipientKind, Rule as Recipients};
use domain::validation::{FieldError, Violations};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::pagination::{Keyset, Page, page_from_rows};

type Labels = BTreeMap<String, String>;

// --- As stored, and as the API sends them -----------------------------------

/// What starts a rule, as JSON.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerDoc {
    pub kind: String,
    /// `field_changed`: `priority`, `dueDate`… or `fields.{id}`; any when
    /// empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Vec<String>>,
    /// `transitioned`: the statuses reached; any when empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_ids: Option<Vec<Uuid>>,
    /// `scheduled`: `daily`, `weekly` or `monthly`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frequency: Option<String>,
    /// From 1 (Monday) to 7.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekdays: Option<Vec<u8>>,
    /// Day of the month.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day: Option<u8>,
    /// `HH:MM`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<String>,
}

/// Whom a rule notifies, as JSON.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipientsDoc {
    #[serde(default)]
    pub recipient_kinds: Vec<String>,
    #[serde(default)]
    pub role_ids: Vec<Uuid>,
    #[serde(default)]
    pub group_ids: Vec<Uuid>,
    #[serde(default)]
    pub account_ids: Vec<Uuid>,
}

impl RecipientsDoc {
    /// The recipients; kinds the domain does not know are left out.
    pub fn read(&self) -> Recipients {
        let ids = |ids: &[Uuid]| ids.iter().map(Uuid::as_u128).collect();
        Recipients {
            kinds: self
                .recipient_kinds
                .iter()
                .filter_map(|k| RecipientKind::parse(k))
                .collect(),
            roles: ids(&self.role_ids),
            groups: ids(&self.group_ids),
            accounts: ids(&self.account_ids),
        }
    }

    pub fn of(recipients: &Recipients) -> Self {
        Self {
            recipient_kinds: recipients.kinds.iter().map(|k| k.as_str().to_owned()).collect(),
            role_ids: uuids(&recipients.roles),
            group_ids: uuids(&recipients.groups),
            account_ids: uuids(&recipients.accounts),
        }
    }
}

/// What a rule does, as JSON: each kind reads the members it needs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionDoc {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_days: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_id: Option<Uuid>,
    /// `author`, `reporter`, `member` (`accountId`) or `nobody`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assign_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// `under`, `linked` or `alone`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipients: Option<RecipientsDoc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

fn uuids(ids: &[u128]) -> Vec<Uuid> {
    ids.iter().map(|id| Uuid::from_u128(*id)).collect()
}

/// The name of a field in a rule and in the outbox: `dueDate`, `fields.{id}`.
pub fn field_name(field: TicketField) -> String {
    match field {
        TicketField::Custom(id) => format!("fields.{}", Uuid::from_u128(id)),
        system => system.name().unwrap_or_default().to_owned(),
    }
}

/// The field named `name`; none if it is not one a rule reads.
pub fn field_of(name: &str) -> Option<TicketField> {
    match name.strip_prefix("fields.") {
        Some(id) => Uuid::parse_str(id)
            .ok()
            .map(|id| TicketField::Custom(id.as_u128())),
        None => TicketField::of_name(name),
    }
}

/// `HH:MM` as minutes after midnight.
fn minute_of(time: &str) -> Option<u16> {
    let (hours, minutes) = time.split_once(':')?;
    // Digits only: `+1` parses as a number.
    let digits = |part: &str| part.len() == 2 && part.bytes().all(|b| b.is_ascii_digit());
    if !digits(hours) || !digits(minutes) {
        return None;
    }
    let (hours, minutes) = (hours.parse::<u16>().ok()?, minutes.parse::<u16>().ok()?);
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

impl TriggerDoc {
    /// The trigger, or what of it cannot be read.
    pub fn read(&self) -> Result<Trigger, Vec<FieldError>> {
        let mut v = Violations::new();
        let trigger = match TriggerKind::parse(&self.kind) {
            None => {
                v.add("trigger.kind", "invalid");
                Trigger::Created
            }
            Some(TriggerKind::Created) => Trigger::Created,
            Some(TriggerKind::Commented) => Trigger::Commented,
            Some(TriggerKind::FieldChanged) => {
                let mut fields = Vec::new();
                for (i, name) in self.fields.iter().flatten().enumerate() {
                    match field_of(name) {
                        Some(field) => fields.push(field),
                        None => v.add(format!("trigger.fields[{i}]"), "not_found"),
                    }
                }
                Trigger::FieldChanged(fields)
            }
            Some(TriggerKind::Transitioned) => {
                Trigger::Transitioned(self.status_ids.iter().flatten().map(Uuid::as_u128).collect())
            }
            Some(TriggerKind::Scheduled) => {
                let frequency = match self.frequency.as_deref() {
                    Some("daily") => Frequency::Daily,
                    Some("weekly") => Frequency::Weekly(self.weekdays.clone().unwrap_or_default()),
                    Some("monthly") => Frequency::Monthly(self.day.unwrap_or_default()),
                    Some(_) => {
                        v.add("trigger.frequency", "invalid");
                        Frequency::Daily
                    }
                    None => {
                        v.add("trigger.frequency", "required");
                        Frequency::Daily
                    }
                };
                let minute = match self.time.as_deref() {
                    None => {
                        v.add("trigger.time", "required");
                        0
                    }
                    Some(time) => minute_of(time).unwrap_or_else(|| {
                        v.add("trigger.time", "invalid");
                        0
                    }),
                };
                Trigger::Scheduled(Schedule { frequency, minute })
            }
        };
        v.into_result().map(|()| trigger)
    }

    pub fn of(trigger: &Trigger) -> Self {
        let mut doc = Self {
            kind: trigger.kind().as_str().to_owned(),
            ..Self::default()
        };
        match trigger {
            Trigger::Created | Trigger::Commented => {}
            Trigger::FieldChanged(fields) => {
                doc.fields = Some(fields.iter().map(|f| field_name(*f)).collect());
            }
            Trigger::Transitioned(statuses) => doc.status_ids = Some(uuids(statuses)),
            Trigger::Scheduled(schedule) => {
                let frequency = match &schedule.frequency {
                    Frequency::Daily => "daily",
                    Frequency::Weekly(days) => {
                        doc.weekdays = Some(days.clone());
                        "weekly"
                    }
                    Frequency::Monthly(day) => {
                        doc.day = Some(*day);
                        "monthly"
                    }
                };
                doc.frequency = Some(frequency.to_owned());
                doc.time = Some(format!("{:02}:{:02}", schedule.minute / 60, schedule.minute % 60));
            }
        }
        doc
    }
}

impl ActionDoc {
    /// The action at `path` (`actions[0]`), or what of it cannot be read.
    pub fn read(&self, path: &str) -> Result<Action, Vec<FieldError>> {
        let missing = |name: &str| vec![FieldError::new(format!("{path}.{name}"), "required")];
        let invalid = |name: &str| vec![FieldError::new(format!("{path}.{name}"), "invalid")];
        let text = |text: &Option<String>| text.clone().unwrap_or_default();
        Ok(match self.kind.as_str() {
            "set_field" | "clear_field" => {
                let name = self.field.as_deref().ok_or_else(|| missing("field"))?;
                let field = field_of(name)
                    .ok_or_else(|| vec![FieldError::new(format!("{path}.field"), "not_found")])?;
                let value = match (self.kind.as_str(), &self.value, self.in_days) {
                    ("clear_field", ..) => NewValue::Clear,
                    (_, _, Some(days)) => NewValue::InDays(days),
                    (_, Some(json), None) => NewValue::Value(
                        crate::fields::value_of(json)
                            .ok_or_else(|| vec![FieldError::new(format!("{path}.value"), "wrong_type")])?,
                    ),
                    (_, None, None) => return Err(missing("value")),
                };
                Action::SetField { field, value }
            }
            "transition" => Action::Transition {
                to: self.status_id.ok_or_else(|| missing("statusId"))?.as_u128(),
            },
            "assign" => Action::Assign(match self.assign_to.as_deref() {
                Some("author") => Assignee::Author,
                Some("reporter") => Assignee::Reporter,
                Some("nobody") => Assignee::Nobody,
                Some("member") => {
                    Assignee::Member(self.account_id.ok_or_else(|| missing("accountId"))?.as_u128())
                }
                Some(_) => return Err(invalid("assignTo")),
                None => return Err(missing("assignTo")),
            }),
            "comment" => Action::Comment {
                text: text(&self.text),
                public: self.public.unwrap_or(false),
            },
            "create_ticket" => Action::CreateTicket {
                issue_type: self.type_id.ok_or_else(|| missing("typeId"))?.as_u128(),
                summary: text(&self.summary),
                description: self.description.clone().filter(|d| !d.trim().is_empty()),
                place: match self.place.as_deref() {
                    Some("under") => Place::Under,
                    Some("linked") => Place::Linked,
                    Some("alone") => Place::Alone,
                    Some(_) => return Err(invalid("place")),
                    None => return Err(missing("place")),
                },
            },
            "notify" => Action::Notify {
                recipients: self
                    .recipients
                    .as_ref()
                    .map(RecipientsDoc::read)
                    .unwrap_or_default(),
                message: text(&self.message),
            },
            _ => return Err(invalid("kind")),
        })
    }

    pub fn of(action: &Action) -> Self {
        let doc = Self {
            kind: action.kind().to_owned(),
            ..Self::default()
        };
        match action {
            Action::SetField { field, value } => {
                let doc = Self {
                    field: Some(field_name(*field)),
                    ..doc
                };
                match value {
                    NewValue::Clear => doc,
                    NewValue::InDays(days) => Self {
                        in_days: Some(*days),
                        ..doc
                    },
                    NewValue::Value(value) => Self {
                        value: Some(crate::fields::json_of(value)),
                        ..doc
                    },
                }
            }
            Action::Transition { to } => Self {
                status_id: Some(Uuid::from_u128(*to)),
                ..doc
            },
            Action::Assign(assignee) => {
                let (to, account_id) = match assignee {
                    Assignee::Author => ("author", None),
                    Assignee::Reporter => ("reporter", None),
                    Assignee::Nobody => ("nobody", None),
                    Assignee::Member(id) => ("member", Some(Uuid::from_u128(*id))),
                };
                Self {
                    assign_to: Some(to.to_owned()),
                    account_id,
                    ..doc
                }
            }
            Action::Comment { text, public } => Self {
                text: Some(text.trim().to_owned()),
                public: Some(*public),
                ..doc
            },
            Action::CreateTicket {
                issue_type,
                summary,
                description,
                place,
            } => Self {
                type_id: Some(Uuid::from_u128(*issue_type)),
                summary: Some(summary.trim().to_owned()),
                description: description.clone(),
                place: Some(
                    match place {
                        Place::Under => "under",
                        Place::Linked => "linked",
                        Place::Alone => "alone",
                    }
                    .to_owned(),
                ),
                ..doc
            },
            Action::Notify { recipients, message } => Self {
                recipients: Some(RecipientsDoc::of(recipients)),
                message: Some(message.trim().to_owned()),
                ..doc
            },
        }
    }
}

/// The rule the documents write, or everything that cannot be read.
pub fn read_rule(
    name: &Labels,
    trigger: &TriggerDoc,
    condition: &str,
    actions: &[ActionDoc],
) -> Result<Rule, Vec<FieldError>> {
    let mut errors = Vec::new();
    let trigger = trigger.read().unwrap_or_else(|e| {
        errors.extend(e);
        Trigger::Created
    });
    let mut read = Vec::with_capacity(actions.len());
    for (i, action) in actions.iter().enumerate() {
        match action.read(&format!("actions[{i}]")) {
            Ok(action) => read.push(action),
            Err(e) => errors.extend(e),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(Rule {
        name: name
            .iter()
            .map(|(locale, name)| (locale.clone(), name.trim().to_owned()))
            .filter(|(_, name)| !name.is_empty())
            .collect(),
        trigger,
        condition: condition.trim().to_owned(),
        actions: read,
    })
}

// --- What rules may name ----------------------------------------------------

/// The roles, groups and active members among those `rules` name.
#[derive(Debug, Clone, Default)]
pub struct People {
    roles: BTreeSet<u128>,
    groups: BTreeSet<u128>,
    members: BTreeSet<u128>,
}

impl People {
    /// Those named by `rules` that the tenant has.
    pub async fn named_by(conn: &mut PgConnection, rules: &[&Rule]) -> Result<Self, sqlx::Error> {
        let mut named = Recipients::default();
        for action in rules.iter().flat_map(|rule| &rule.actions) {
            match action {
                Action::Notify { recipients, .. } => {
                    named.roles.extend(&recipients.roles);
                    named.groups.extend(&recipients.groups);
                    named.accounts.extend(&recipients.accounts);
                }
                Action::Assign(Assignee::Member(member)) => named.accounts.push(*member),
                _ => {}
            }
        }
        let roles = crate::rule_references::roles(conn, &uuids(&named.roles)).await?;
        let groups = crate::rule_references::groups(conn, &uuids(&named.groups)).await?;
        let members = crate::rule_references::members(conn, &uuids(&named.accounts)).await?;
        Ok(Self {
            roles: roles.iter().map(|(id, _)| id.as_u128()).collect(),
            groups: groups.iter().map(|(id, _)| id.as_u128()).collect(),
            members: members.iter().map(|(id, _)| id.as_u128()).collect(),
        })
    }

    /// What rules may name in a configuration holding `fields`, `types` and
    /// `workflows`.
    pub fn references<'a>(
        self,
        fields: &'a [crate::fields::Field],
        types: &[crate::issue_types::IssueType],
        workflows: &crate::workflows::Workflows,
    ) -> References<'a> {
        References {
            fields: fields
                .iter()
                .map(|field| {
                    (
                        field.item_id.as_u128(),
                        FieldRef {
                            name: &field.key,
                            kind: field.kind,
                            options: &field.options,
                        },
                    )
                })
                .collect(),
            statuses: workflows.statuses.iter().map(|s| s.item_id.as_u128()).collect(),
            types: types
                .iter()
                .map(|t| (t.item_id.as_u128(), t.node().is_subtask))
                .collect(),
            roles: self.roles,
            groups: self.groups,
            members: self.members,
        }
    }
}

/// The errors of each rule of `version`, by rule: what publishing it would
/// leave broken.
pub async fn problems(
    conn: &mut PgConnection,
    config: Uuid,
    version: Uuid,
) -> Result<Vec<(StoredRule, Vec<FieldError>)>, sqlx::Error> {
    let rules = list(conn, config, version).await?;
    if rules.is_empty() {
        return Ok(Vec::new());
    }
    let fields = crate::fields::list(conn, version).await?;
    let types = crate::issue_types::list(conn, version).await?;
    let workflows = crate::workflows::load(conn, version).await?;
    let named: Vec<&Rule> = rules.iter().map(|r| &r.rule).collect();
    let refs = People::named_by(conn, &named)
        .await?
        .references(&fields, &types, &workflows);
    Ok(rules
        .into_iter()
        .filter_map(|stored| {
            let errors = domain::automation::validate(&stored.rule, &refs).err()?;
            Some((stored, errors))
        })
        .collect())
}

// --- The rules of a version -------------------------------------------------

/// A rule as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredRule {
    /// Its identity across versions.
    pub item_id: Uuid,
    pub rule: Rule,
    /// Not switched off.
    pub enabled: bool,
    pub version: i64,
}

struct Row {
    item_id: Uuid,
    name: Json<Labels>,
    trigger: Json<TriggerDoc>,
    condition: String,
    actions: Json<Vec<ActionDoc>>,
    enabled: bool,
    version: i64,
}

impl Row {
    /// The rule; none if this version of the application cannot read it.
    fn stored(self) -> Option<StoredRule> {
        let rule = read_rule(&self.name.0, &self.trigger.0, &self.condition, &self.actions.0).ok()?;
        Some(StoredRule {
            item_id: self.item_id,
            rule,
            enabled: self.enabled,
            version: self.version,
        })
    }
}

/// The rules of `version`, of configuration `config`, in the order they run.
pub async fn list(
    conn: &mut PgConnection,
    config: Uuid,
    version: Uuid,
) -> Result<Vec<StoredRule>, sqlx::Error> {
    let rows = sqlx::query_as!(
        Row,
        r#"
        SELECT r.item_id, r.name AS "name: Json<Labels>", r.trigger AS "trigger: Json<TriggerDoc>", r.condition,
               r.actions AS "actions: Json<Vec<ActionDoc>>", r.version,
               NOT EXISTS (SELECT 1 FROM automation_off o
                           WHERE o.config_id = $1 AND o.item_id = r.item_id) AS "enabled!"
        FROM automation_rule r
        WHERE r.version_id = $2
        ORDER BY r.position, r.item_id
        "#,
        config,
        version
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().filter_map(Row::stored).collect())
}

/// Why a write did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteConflict {
    NotFound,
    VersionMismatch,
}

pub type WriteResult<T> = Result<Result<T, WriteConflict>, sqlx::Error>;

fn docs_of(rule: &Rule) -> (TriggerDoc, Vec<ActionDoc>) {
    (
        TriggerDoc::of(&rule.trigger),
        rule.actions.iter().map(ActionDoc::of).collect(),
    )
}

/// Adds `rule` to `version`, after the others.
pub async fn insert(
    conn: &mut PgConnection,
    version: Uuid,
    item_id: Uuid,
    rule: &Rule,
) -> Result<(), sqlx::Error> {
    let (trigger, actions) = docs_of(rule);
    sqlx::query!(
        r#"
        INSERT INTO automation_rule (id, tenant_id, version_id, item_id, position, name, trigger_kind, trigger,
                                     condition, actions)
        VALUES ($1, app_current_tenant(), $2, $3,
                (SELECT coalesce(max(position), 0) + 1 FROM automation_rule WHERE version_id = $2),
                $4, $5, $6, $7, $8)
        "#,
        crate::id::new_id(),
        version,
        item_id,
        Json(&rule.name) as _,
        rule.trigger.kind().as_str(),
        Json(trigger) as _,
        rule.condition,
        Json(actions) as _
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Replaces the rule `item_id` of `version`, if its version is one of
/// `expected_versions` (`None`: any).
pub async fn update(
    conn: &mut PgConnection,
    version: Uuid,
    item_id: Uuid,
    expected_versions: Option<&[i64]>,
    rule: &Rule,
) -> WriteResult<()> {
    let (trigger, actions) = docs_of(rule);
    let updated = sqlx::query!(
        r#"
        UPDATE automation_rule
        SET name = $4, trigger_kind = $5, trigger = $6, condition = $7, actions = $8, version = version + 1
        WHERE version_id = $1 AND item_id = $2 AND ($3::bigint[] IS NULL OR version = ANY($3))
        "#,
        version,
        item_id,
        expected_versions,
        Json(&rule.name) as _,
        rule.trigger.kind().as_str(),
        Json(trigger) as _,
        rule.condition,
        Json(actions) as _
    )
    .execute(&mut *conn)
    .await?;
    written(conn, version, item_id, updated.rows_affected()).await
}

/// Removes the rule `item_id` of `version`, likewise.
pub async fn delete(
    conn: &mut PgConnection,
    version: Uuid,
    item_id: Uuid,
    expected_versions: Option<&[i64]>,
) -> WriteResult<()> {
    let deleted = sqlx::query!(
        r#"
        DELETE FROM automation_rule
        WHERE version_id = $1 AND item_id = $2 AND ($3::bigint[] IS NULL OR version = ANY($3))
        "#,
        version,
        item_id,
        expected_versions
    )
    .execute(&mut *conn)
    .await?;
    written(conn, version, item_id, deleted.rows_affected()).await
}

async fn written(conn: &mut PgConnection, version: Uuid, item_id: Uuid, rows: u64) -> WriteResult<()> {
    if rows > 0 {
        return Ok(Ok(()));
    }
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM automation_rule WHERE version_id = $1 AND item_id = $2) AS "exists!""#,
        version,
        item_id
    )
    .fetch_one(conn)
    .await?;
    Ok(Err(if exists {
        WriteConflict::VersionMismatch
    } else {
        WriteConflict::NotFound
    }))
}

/// Copies the rules of the version `from` into `to`.
pub async fn copy(conn: &mut PgConnection, from: Uuid, to: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        INSERT INTO automation_rule (id, tenant_id, version_id, item_id, position, name, trigger_kind, trigger,
                                     condition, actions)
        SELECT uuidv7(), tenant_id, $2, item_id, position, name, trigger_kind, trigger, condition, actions
        FROM automation_rule WHERE version_id = $1
        "#,
        from,
        to
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Switches off in the configuration `to` the rules switched off in `from`.
pub async fn copy_switches(conn: &mut PgConnection, from: Uuid, to: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        INSERT INTO automation_off (tenant_id, config_id, item_id)
        SELECT tenant_id, $2, item_id FROM automation_off WHERE config_id = $1
        "#,
        from,
        to
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Switches the rule `item_id` of `config` on or off, at once and whatever
/// the version.
pub async fn switch(
    conn: &mut PgConnection,
    config: Uuid,
    item_id: Uuid,
    enabled: bool,
) -> Result<(), sqlx::Error> {
    if enabled {
        sqlx::query!(
            "DELETE FROM automation_off WHERE config_id = $1 AND item_id = $2",
            config,
            item_id
        )
        .execute(conn)
        .await?;
    } else {
        sqlx::query!(
            r#"
            INSERT INTO automation_off (tenant_id, config_id, item_id)
            VALUES (app_current_tenant(), $1, $2)
            ON CONFLICT DO NOTHING
            "#,
            config,
            item_id
        )
        .execute(conn)
        .await?;
    }
    Ok(())
}

// --- The log ----------------------------------------------------------------

/// A field error, in an outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorDoc {
    pub field: String,
    pub code: String,
}

/// Why a rule did nothing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    /// The action that could not be done, from 0; none for the condition.
    #[serde(default)]
    pub action: Option<usize>,
    /// See [`crate::automation_runs::reason`].
    pub code: String,
    #[serde(default)]
    pub errors: Vec<ErrorDoc>,
    /// The unmet conditions of a transition, by language.
    #[serde(default)]
    pub conditions: BTreeMap<String, Vec<String>>,
}

/// What an action did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionDone {
    pub kind: String,
    /// False: the ticket was already so.
    pub changed: bool,
    /// The ticket created.
    #[serde(default)]
    pub issue_key: Option<String>,
}

/// What came of a run.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    #[serde(default)]
    pub actions: Vec<ActionDone>,
    #[serde(default)]
    pub failure: Option<Failure>,
}

/// A run to log.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NewRun<'a> {
    pub config: Uuid,
    pub rule: &'a StoredRule,
    /// The event or the day it runs for.
    pub run_of: &'a str,
    pub issue: Uuid,
    pub issue_key: &'a str,
    pub depth: i32,
    pub status: Status,
    pub outcome: &'a Outcome,
}

/// Logs `run`.
pub async fn log(conn: &mut PgConnection, run: &NewRun<'_>) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        INSERT INTO automation_run (id, tenant_id, config_id, item_id, rule_name, trigger_kind, run_of, issue_id,
                                    issue_key, depth, status, outcome)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
        "#,
        crate::id::new_id(),
        run.config,
        run.rule.item_id,
        Json(&run.rule.rule.name) as _,
        run.rule.rule.trigger.kind().as_str(),
        run.run_of,
        run.issue,
        run.issue_key,
        run.depth,
        run.status.as_str(),
        Json(run.outcome) as _
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// A run as logged.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub id: Uuid,
    pub item_id: Uuid,
    /// The rule as it was named.
    pub rule_name: Labels,
    pub trigger_kind: TriggerKind,
    pub issue_id: Uuid,
    /// The ticket's key then.
    pub issue_key: String,
    /// The project it is in now; none once deleted.
    pub project_id: Option<Uuid>,
    pub status: Status,
    pub outcome: Outcome,
    pub created_at: OffsetDateTime,
}

/// Which runs to list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunFilter {
    pub rule: Option<Uuid>,
    pub status: Option<Status>,
}

/// The runs of the rules of `config`, newest first.
pub async fn runs(
    conn: &mut PgConnection,
    config: Uuid,
    filter: RunFilter,
    after: Option<Keyset>,
    limit: usize,
) -> Result<Page<Run>, sqlx::Error> {
    let fetch = i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX);
    let rows = sqlx::query!(
        r#"
        SELECT r.id, r.item_id, r.rule_name AS "rule_name: Json<Labels>", r.trigger_kind, r.issue_id, r.issue_key,
               i.project_id AS "project_id?", r.status, r.outcome AS "outcome: Json<Outcome>", r.created_at
        FROM automation_run r
        LEFT JOIN issue i ON i.id = r.issue_id
        WHERE r.config_id = $1
          AND ($2::uuid IS NULL OR r.item_id = $2)
          AND ($3::text IS NULL OR r.status = $3)
          AND ($4::timestamptz IS NULL OR (r.created_at, r.id) < ($4, $5))
        ORDER BY r.created_at DESC, r.id DESC
        LIMIT $6
        "#,
        config,
        filter.rule,
        filter.status.map(Status::as_str),
        after.map(|k| k.created_at),
        after.map(|k| k.id),
        fetch
    )
    .fetch_all(conn)
    .await?;
    let runs: Vec<Run> = rows
        .into_iter()
        .filter_map(|r| {
            Some(Run {
                id: r.id,
                item_id: r.item_id,
                rule_name: r.rule_name.0,
                trigger_kind: TriggerKind::parse(&r.trigger_kind)?,
                issue_id: r.issue_id,
                issue_key: r.issue_key,
                project_id: r.project_id,
                status: Status::parse(&r.status)?,
                outcome: r.outcome.0,
                created_at: r.created_at,
            })
        })
        .collect();
    Ok(page_from_rows(runs, limit, |run| Keyset {
        created_at: run.created_at,
        id: run.id,
    }))
}

/// When each rule of `config` last ran, and how it ended.
pub async fn last_runs(
    conn: &mut PgConnection,
    config: Uuid,
) -> Result<BTreeMap<Uuid, (OffsetDateTime, Status)>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT DISTINCT ON (item_id) item_id, created_at, status
        FROM automation_run WHERE config_id = $1
        ORDER BY item_id, created_at DESC, id DESC
        "#,
        config
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| Some((r.item_id, (r.created_at, Status::parse(&r.status)?))))
        .collect())
}

/// Removes the runs older than the log keeps them, in every tenant; how
/// many. The worker calls it every day.
pub async fn purge_log(conn: &mut PgConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT app_purge_automation_log($1) AS "removed!""#,
        domain::automation::LOG_DAYS
    )
    .fetch_one(conn)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn action(json: serde_json::Value) -> Result<Action, Vec<FieldError>> {
        serde_json::from_value::<ActionDoc>(json)
            .unwrap()
            .read("actions[0]")
    }

    #[test]
    fn what_is_read_is_written_back_the_same() {
        let id = Uuid::from_u128(7);
        for json in [
            json!({"kind": "set_field", "field": "priority", "value": "high"}),
            json!({"kind": "set_field", "field": format!("fields.{id}"), "value": ["a", "b"]}),
            json!({"kind": "set_field", "field": "dueDate", "inDays": 7}),
            json!({"kind": "clear_field", "field": "dueDate"}),
            json!({"kind": "transition", "statusId": id}),
            json!({"kind": "assign", "assignTo": "author"}),
            json!({"kind": "assign", "assignTo": "member", "accountId": id}),
            json!({"kind": "comment", "text": "Hello", "public": true}),
            json!({"kind": "create_ticket", "typeId": id, "summary": "Check", "place": "under"}),
            json!({"kind": "notify", "message": "Look", "recipients": {
                "recipientKinds": ["reporter"], "roleIds": [id], "groupIds": [], "accountIds": []}}),
        ] {
            let read = action(json.clone()).unwrap();
            assert_eq!(serde_json::to_value(ActionDoc::of(&read)).unwrap(), json);
        }
        for json in [
            json!({"kind": "created"}),
            json!({"kind": "field_changed", "fields": ["dueDate", format!("fields.{id}")]}),
            json!({"kind": "transitioned", "statusIds": [id]}),
            json!({"kind": "scheduled", "frequency": "weekly", "weekdays": [1, 5], "time": "08:05"}),
            json!({"kind": "scheduled", "frequency": "monthly", "day": 31, "time": "00:00"}),
        ] {
            let read = serde_json::from_value::<TriggerDoc>(json.clone())
                .unwrap()
                .read()
                .unwrap();
            assert_eq!(serde_json::to_value(TriggerDoc::of(&read)).unwrap(), json);
        }
    }

    #[test]
    fn what_cannot_be_read_is_named() {
        let error = |json| {
            let error = action(json).unwrap_err().remove(0);
            (error.field, error.code)
        };
        assert_eq!(
            error(json!({"kind": "script"})),
            ("actions[0].kind".to_owned(), "invalid")
        );
        assert_eq!(
            error(json!({"kind": "set_field", "field": "status", "value": "done"})),
            ("actions[0].field".to_owned(), "not_found")
        );
        assert_eq!(
            error(json!({"kind": "set_field", "field": "priority"})),
            ("actions[0].value".to_owned(), "required")
        );
        assert_eq!(
            error(json!({"kind": "set_field", "field": "priority", "value": {}})),
            ("actions[0].value".to_owned(), "wrong_type")
        );
        assert_eq!(
            error(json!({"kind": "assign", "assignTo": "member"})),
            ("actions[0].accountId".to_owned(), "required")
        );
        for time in ["8:00", "24:00", "12:60", "noon", "+1:00"] {
            let doc = TriggerDoc {
                kind: "scheduled".to_owned(),
                frequency: Some("daily".to_owned()),
                time: Some(time.to_owned()),
                ..TriggerDoc::default()
            };
            assert_eq!(doc.read().unwrap_err()[0].field, "trigger.time", "{time}");
        }
    }
}
