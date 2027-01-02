//! Calculated fields of tickets (P02-US04): their values, stored with the
//! others so that search, sort and export read them like any field. Rules
//! in [`domain::formula`]. Row-level security scopes every query to the
//! current tenant.
//!
//! [`refresh`] follows every write of a ticket, in its transaction. When the
//! formulas may have changed (a configuration published, a project moved to
//! another one), [`queue`] has the worker go through the tickets by batches
//! ([`run`]). Neither is an edit: the version and the date of the last
//! change of the ticket stay, and its history says nothing of it.

use std::collections::BTreeMap;

use domain::dates::Date;
use domain::fields::{Kind, Options, Rules, Value};
use domain::formula::{FieldRef, Plan, Ticket};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnection;
use uuid::Uuid;

use crate::fields::{Field, options_of};
use crate::tickets::stored_values;

/// The kind of the job that goes through the tickets of a configuration.
pub const RECALCULATE_JOB: &str = "fields.recalculate";
/// Tickets calculated in one run of the job.
pub const BATCH_SIZE: i64 = 500;

/// The payload of [`RECALCULATE_JOB`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecalculateJob {
    pub config_id: Uuid,
    /// The last ticket of the previous run.
    #[serde(default)]
    pub after: Option<Uuid>,
}

/// `fields` as formulas name and calculate them.
pub fn formula_refs(fields: &[Field]) -> Vec<FieldRef<'_>> {
    fields
        .iter()
        .map(|f| FieldRef {
            id: f.item_id.as_u128(),
            key: &f.key,
            kind: f.kind,
            options: &f.options,
            formula: f.options.formula.as_deref(),
        })
        .collect()
}

/// A field of a published configuration, as far as formulas go.
struct Stored {
    id: u128,
    key: String,
    kind: Kind,
    options: Options,
    all_types: bool,
    types: Vec<u128>,
}

/// The calculated fields of a project.
struct Formulas {
    plan: Plan,
    calculated: Vec<Stored>,
}

/// The formulas of the projects of `issues` that have some, by project.
async fn formulas(conn: &mut PgConnection, issues: &[Uuid]) -> Result<BTreeMap<Uuid, Formulas>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT n.id AS project_id, f.item_id, f.key, f.kind, f.options, f.all_types, f.issue_type_ids
        FROM node n
        JOIN project_config_version v ON v.config_id = n.config_id AND v.state = 'published'
        JOIN field_def f ON f.version_id = v.id
        WHERE n.id IN (SELECT i.project_id FROM issue i WHERE i.id = ANY($1))
          AND EXISTS (SELECT 1 FROM field_def c WHERE c.version_id = v.id AND c.options ? 'formula')
        ORDER BY n.id, f.position, f.key
        "#,
        issues
    )
    .fetch_all(conn)
    .await?;
    let mut by_project: BTreeMap<Uuid, Vec<Stored>> = BTreeMap::new();
    for row in rows {
        by_project.entry(row.project_id).or_default().push(Stored {
            id: row.item_id.as_u128(),
            key: row.key,
            // The database only holds the kinds of the domain.
            kind: Kind::parse(&row.kind).unwrap_or(Kind::ShortText),
            options: options_of(row.options),
            all_types: row.all_types,
            types: row.issue_type_ids.iter().map(Uuid::as_u128).collect(),
        });
    }
    Ok(by_project
        .into_iter()
        .map(|(project, mut fields)| {
            let refs: Vec<FieldRef<'_>> = fields
                .iter()
                .map(|f| FieldRef {
                    id: f.id,
                    key: &f.key,
                    kind: f.kind,
                    options: &f.options,
                    formula: f.options.formula.as_deref(),
                })
                .collect();
            let (plan, errors) = Plan::of(&refs);
            // They were checked when saved.
            for (field, error) in errors {
                tracing::error!(%project, field = %Uuid::from_u128(field), ?error, "formula left out");
            }
            fields.retain(|f| f.options.is_calculated());
            (
                project,
                Formulas {
                    plan,
                    calculated: fields,
                },
            )
        })
        .collect())
}

/// A date of a ticket as formulas compute with it.
pub fn formula_date(date: Option<time::Date>) -> Option<Date> {
    let date = date?;
    Date::from_ymd(
        date.year(),
        u32::from(u8::from(date.month())),
        u32::from(date.day()),
    )
}

/// The JSON of a calculated value: a whole number without decimals, as when
/// it is entered.
pub fn json_of(value: &Value) -> serde_json::Value {
    match value {
        Value::Number(number) => number
            .to_string()
            .parse::<i64>()
            .map_or_else(|_| crate::fields::json_of(value), serde_json::Value::from),
        other => crate::fields::json_of(other),
    }
}

/// Calculates the calculated fields of `issues` again and stores those that
/// changed; how many tickets did.
pub async fn refresh(conn: &mut PgConnection, issues: &[Uuid]) -> Result<u64, sqlx::Error> {
    let formulas = formulas(conn, issues).await?;
    if formulas.is_empty() {
        return Ok(0);
    }
    let tickets = sqlx::query!(
        r#"
        SELECT id, project_id, type_id, summary, priority, start_date, due_date, fields
        FROM issue WHERE id = ANY($1)
        "#,
        issues
    )
    .fetch_all(&mut *conn)
    .await?;
    let (mut ids, mut values) = (Vec::new(), Vec::new());
    for ticket in tickets {
        let Some(Formulas { plan, calculated }) = formulas.get(&ticket.project_id) else {
            continue;
        };
        let type_id = ticket.type_id.as_u128();
        let applies = |id: u128| {
            calculated.iter().any(|f| {
                let rules = Rules {
                    all_types: f.all_types,
                    issue_types: &f.types,
                    rules: &[],
                };
                f.id == id && rules.applies_to(type_id)
            })
        };
        let held = stored_values(&ticket.fields);
        let computed = plan.compute(
            &Ticket {
                summary: &ticket.summary,
                priority: &ticket.priority,
                start: formula_date(ticket.start_date),
                due: formula_date(ticket.due_date),
                fields: &held,
            },
            applies,
        );
        let mut fields = ticket.fields.as_object().cloned().unwrap_or_default();
        let mut changed = false;
        for field in calculated {
            let value = computed.get(&field.id).filter(|v| **v != Value::Null);
            if value == held.get(&field.id) {
                continue;
            }
            changed = true;
            let id = Uuid::from_u128(field.id).to_string();
            match value {
                Some(value) => fields.insert(id, json_of(value)),
                None => fields.remove(&id),
            };
        }
        if changed {
            ids.push(ticket.id);
            values.push(serde_json::Value::Object(fields));
        }
    }
    if ids.is_empty() {
        return Ok(0);
    }
    let stored = sqlx::query!(
        r#"
        UPDATE issue SET fields = c.fields
        FROM unnest($1::uuid[], $2::jsonb[]) AS c(id, fields)
        WHERE issue.id = c.id
        "#,
        &ids,
        &values
    )
    .execute(conn)
    .await?;
    Ok(stored.rows_affected())
}

/// Has the worker calculate the tickets of the configuration `config` again,
/// if its published version has formulas.
pub async fn queue(conn: &mut PgConnection, config: Uuid) -> Result<(), sqlx::Error> {
    let calculates = sqlx::query_scalar!(
        r#"
        SELECT EXISTS (
            SELECT 1 FROM project_config_version v
            JOIN field_def f ON f.version_id = v.id
            WHERE v.config_id = $1 AND v.state = 'published' AND f.options ? 'formula'
        ) AS "calculates!"
        "#,
        config
    )
    .fetch_one(&mut *conn)
    .await?;
    if calculates {
        enqueue(conn, config, None).await?;
    }
    Ok(())
}

async fn enqueue(conn: &mut PgConnection, config_id: Uuid, after: Option<Uuid>) -> Result<(), sqlx::Error> {
    let payload = serde_json::to_value(RecalculateJob { config_id, after }).unwrap_or_default();
    crate::jobs::enqueue(conn, RECALCULATE_JOB, &payload).await?;
    Ok(())
}

/// Runs the job once: the next batch of tickets, their rows locked, then
/// queues the next run if there may be more; how many changed.
pub async fn run(conn: &mut PgConnection, job: &RecalculateJob) -> Result<u64, sqlx::Error> {
    let batch = sqlx::query_scalar!(
        r#"
        SELECT i.id
        FROM issue i
        WHERE i.project_id IN (SELECT n.id FROM node n WHERE n.config_id = $1)
          AND ($2::uuid IS NULL OR i.id > $2)
        ORDER BY i.id
        LIMIT $3
        FOR NO KEY UPDATE OF i
        "#,
        job.config_id,
        job.after,
        BATCH_SIZE
    )
    .fetch_all(&mut *conn)
    .await?;
    let changed = refresh(conn, &batch).await?;
    if i64::try_from(batch.len()).is_ok_and(|read| read == BATCH_SIZE) {
        enqueue(conn, job.config_id, batch.last().copied()).await?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_numbers_are_stored_without_decimals() {
        assert_eq!(json_of(&Value::Number(5.0)).to_string(), "5");
        assert_eq!(json_of(&Value::Number(-2.5)).to_string(), "-2.5");
        assert_eq!(json_of(&Value::Bool(true)), serde_json::json!(true));
    }

    #[test]
    fn dates_are_those_of_the_ticket() {
        let due = time::Date::from_calendar_date(2027, time::Month::February, 28).unwrap();
        assert_eq!(formula_date(Some(due)), Date::parse("2027-02-28"));
        assert_eq!(formula_date(None), None);
    }
}
