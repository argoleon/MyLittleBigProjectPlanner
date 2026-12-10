//! Counts of tickets per value of a field (L14-US02), over the tickets a
//! query finds: what the chart gadgets draw.
//!
//! The query's filter compiles as for a search (bind parameters only, the
//! projects the member sees, RLS), and each ticket joins the values its
//! field holds: none (one empty row, the "None" bucket), one, or several
//! (multi-select, labels, sprints, fix versions: the ticket counts in each).
//! Dates count per period in the member's time zone, numbers per range.
//! [`domain::query::group::shape`] then keeps the biggest buckets, whose
//! labels are read last.

use std::collections::{BTreeMap, HashMap};

use domain::fields::{Kind, ListValue};
use domain::query::group::{self, Bucket, GroupBy, Grouping, Period};
use domain::query::{Field, Query, QueryError, SystemField};
use domain::validation::FieldError;
use sqlx::postgres::PgConnection;
use sqlx::{Postgres, QueryBuilder, Row as _};
use uuid::Uuid;

use super::{
    Compiler, Context, CustomDef, LATE_SQL, PRIORITY_RANK_SQL, custom_defs, custom_fields, searched_texts,
};
use crate::full_text;

/// How a bucket is named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BucketLabel {
    /// Named by the caller from the value: the empty bucket, priorities,
    /// status categories, yes and no, dates and ranges.
    FromValue,
    /// A name (people, projects, sprints, versions, groups, labels).
    Text(String),
    /// A name per language (types, statuses, list values).
    Translated(BTreeMap<String, String>),
}

/// One bucket to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountBucket {
    /// A stable value: a key, an id, `true`, a date (`YYYY-MM-DD`, the
    /// period's first day) or a range's lower bound; `None`: no value.
    pub value: Option<String>,
    pub count: i64,
    pub label: BucketLabel,
    /// Statuses and status categories: `todo`, `in_progress` or `done`.
    pub category: Option<String>,
}

/// The counts of a query by a field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counts {
    pub buckets: Vec<CountBucket>,
    /// Tickets counted in the buckets left out.
    pub others: i64,
    /// Tickets the query finds.
    pub total: i64,
    pub grouping: Grouping,
}

/// Why a count did not run.
#[derive(Debug)]
pub enum CountError {
    Query(QueryError),
    /// The field cannot group, or the period or width does not suit it
    /// (under `groupBy.`).
    Group(Vec<FieldError>),
    Database(sqlx::Error),
}

impl From<sqlx::Error> for CountError {
    fn from(err: sqlx::Error) -> Self {
        Self::Database(err)
    }
}

impl From<QueryError> for CountError {
    fn from(err: QueryError) -> Self {
        Self::Query(err)
    }
}

/// The definitions of a custom key that group, all the same way: those
/// grouping like the first one that does.
fn grouping_defs(defs: &[CustomDef]) -> Option<(Grouping, Vec<&CustomDef>)> {
    let grouping = defs.iter().find_map(|d| group::custom_grouping(d.kind))?;
    Some((
        grouping,
        defs.iter()
            .filter(|d| group::custom_grouping(d.kind) == Some(grouping))
            .collect(),
    ))
}

/// How `group` counts, checked against the tenant's fields: errors under
/// `prefix` (`groupBy.`) when it cannot.
pub async fn check(
    conn: &mut PgConnection,
    prefix: &str,
    group: &GroupBy,
) -> Result<Result<Grouping, Vec<FieldError>>, sqlx::Error> {
    let grouping = match &group.field {
        Field::System(field) => group::system_grouping(*field),
        Field::Custom(key) => {
            let defs = custom_defs(conn, vec![key.clone()]).await?;
            match defs.get(key).filter(|d| !d.is_empty()) {
                None => {
                    return Ok(Err(vec![FieldError::new(
                        format!("{prefix}field"),
                        "unknown_field",
                    )]));
                }
                Some(defs) => grouping_defs(defs).map(|(g, _)| g),
            }
        }
    };
    let Some(grouping) = grouping else {
        return Ok(Err(vec![FieldError::new(
            format!("{prefix}field"),
            "not_groupable",
        )]));
    };
    Ok(group::check(prefix, grouping, group.period, group.width).map(|()| grouping))
}

/// The tickets `query` finds counted by `group`, the `limit` biggest
/// buckets kept.
pub async fn count(
    conn: &mut PgConnection,
    query: &Query,
    context: &Context<'_>,
    group: &GroupBy,
    limit: usize,
) -> Result<Counts, CountError> {
    // As for a search (see `search`): no JIT, plans with their values.
    sqlx::query!(
        r#"SELECT set_config('jit', 'off', true) AS "jit!", set_config('plan_cache_mode', 'force_custom_plan', true) AS "plans!""#
    )
    .fetch_one(&mut *conn)
    .await?;
    let grouping = check(conn, "groupBy.", group).await?.map_err(CountError::Group)?;
    let mut custom = custom_fields(conn, query).await?;
    if let Field::Custom(key) = &group.field
        && !custom.contains_key(key)
    {
        custom.extend(custom_defs(conn, vec![key.clone()]).await?);
    }
    let (searched, _) = searched_texts(query);
    let texts = full_text::prepare(conn, &searched).await?;
    let compiler = Compiler {
        context,
        custom: &custom,
        texts: &texts,
    };

    let mut qb = QueryBuilder::new("SELECT g.v, count(*) AS n FROM issue i LEFT JOIN LATERAL (");
    let defs = match &group.field {
        Field::Custom(key) => custom
            .get(key)
            .and_then(|d| grouping_defs(d))
            .map(|(_, d)| d.into_iter().cloned().collect())
            .unwrap_or_default(),
        Field::System(_) => Vec::new(),
    };
    push_values(&mut qb, group, &defs, context.time_zone);
    qb.push(") g(v, s) ON true WHERE ");
    compiler.push_filter(&mut qb, query.filter.as_ref())?;
    // The field's order (the empty bucket anywhere: `shape` puts it last).
    qb.push(" GROUP BY g.v ORDER BY min(g.s), g.v");
    let rows = qb.build().fetch_all(&mut *conn).await?;
    let mut buckets = Vec::with_capacity(rows.len());
    for row in &rows {
        buckets.push(Bucket {
            value: row.try_get::<Option<String>, _>("v")?,
            count: row.try_get::<i64, _>("n")?,
        });
    }

    let mut total = QueryBuilder::new("SELECT count(*) FROM issue i WHERE ");
    compiler.push_filter(&mut total, query.filter.as_ref())?;
    let total = total.build_query_scalar::<i64>().fetch_one(&mut *conn).await?;

    let shaped = group::shape(buckets, limit, grouping.natural_order());
    let named = labels(conn, group, &defs, &shaped.buckets).await?;
    Ok(Counts {
        buckets: shaped
            .buckets
            .into_iter()
            .map(|bucket| {
                let (label, category) = bucket
                    .value
                    .as_ref()
                    .and_then(|v| named.get(v).cloned())
                    .unwrap_or((BucketLabel::FromValue, None));
                CountBucket {
                    category: category.or_else(|| match &group.field {
                        Field::System(SystemField::StatusCategory) => bucket.value.clone(),
                        _ => None,
                    }),
                    value: bucket.value,
                    count: bucket.count,
                    label,
                }
            })
            .collect(),
        others: shaped.others,
        total,
        grouping,
    })
}

/// The rows `(v, s)` of the ticket `i`: each value of the field as text and
/// what it sorts by; none when it holds none.
fn push_values(qb: &mut QueryBuilder<Postgres>, group: &GroupBy, defs: &[CustomDef], time_zone: &str) {
    let period = group.period.map_or("day", Period::as_str);
    let single = |qb: &mut QueryBuilder<Postgres>, value: &str, sort: &str| {
        qb.push("SELECT x.v, x.s FROM (SELECT ")
            .push(value)
            .push(" AS v, ")
            .push(sort)
            .push(" AS s) x WHERE x.v IS NOT NULL");
    };
    match &group.field {
        Field::System(field) => match field {
            SystemField::Project => single(qb, "i.project_id::text", "i.project_id::text"),
            SystemField::Assignee => single(qb, "i.assignee_id::text", "i.assignee_id::text"),
            SystemField::Reporter => single(qb, "i.reporter_id::text", "i.reporter_id::text"),
            SystemField::Type => single(
                qb,
                "(SELECT t.key FROM issue_type t WHERE t.item_id = i.type_id LIMIT 1)",
                "''",
            ),
            // In the order of the categories, then of the workflow.
            SystemField::Status => single(
                qb,
                "(SELECT s.key FROM workflow_status s WHERE s.item_id = i.status_id LIMIT 1)",
                "(SELECT (CASE ws.category WHEN 'todo' THEN '1' WHEN 'in_progress' THEN '2' ELSE '3' END) \
                 || lpad(ws.position::text, 9, '0') FROM workflow_status ws \
                 JOIN project_config_version cv ON cv.id = ws.version_id AND cv.state = 'published' \
                 WHERE ws.item_id = i.status_id LIMIT 1)",
            ),
            SystemField::StatusCategory => single(
                qb,
                "(SELECT ws.category FROM workflow_status ws \
                 JOIN project_config_version cv ON cv.id = ws.version_id AND cv.state = 'published' \
                 WHERE ws.item_id = i.status_id LIMIT 1)",
                "(SELECT CASE ws.category WHEN 'todo' THEN '1' WHEN 'in_progress' THEN '2' ELSE '3' END \
                 FROM workflow_status ws \
                 JOIN project_config_version cv ON cv.id = ws.version_id AND cv.state = 'published' \
                 WHERE ws.item_id = i.status_id LIMIT 1)",
            ),
            // Highest first.
            SystemField::Priority => {
                let sort = format!("(6 - {PRIORITY_RANK_SQL})::text");
                single(qb, "i.priority", &sort);
            }
            // Late first.
            SystemField::Late => {
                let value = format!("CASE WHEN {LATE_SQL} THEN 'true' ELSE 'false' END");
                let sort = format!("CASE WHEN {LATE_SQL} THEN '1' ELSE '2' END");
                single(qb, &value, &sort);
            }
            SystemField::Created | SystemField::Updated => {
                let column = if *field == SystemField::Created {
                    "i.created_at"
                } else {
                    "i.updated_at"
                };
                qb.push("SELECT x.v, x.v FROM (SELECT to_char(date_trunc('")
                    .push(period)
                    .push("', ")
                    .push(column)
                    .push(" AT TIME ZONE ")
                    .push_bind(time_zone.to_owned())
                    .push("), 'YYYY-MM-DD') AS v) x");
            }
            SystemField::Due | SystemField::Start => {
                let column = if *field == SystemField::Due {
                    "i.due_date"
                } else {
                    "i.start_date"
                };
                qb.push("SELECT x.v, x.v FROM (SELECT to_char(date_trunc('")
                    .push(period)
                    .push("', ")
                    .push(column)
                    .push("::timestamp), 'YYYY-MM-DD') AS v) x WHERE x.v IS NOT NULL");
            }
            // A sub-task is in its parent's sprints (L09-US01).
            SystemField::Sprint => {
                qb.push(
                    "SELECT DISTINCT si.sprint_id::text, si.sprint_id::text FROM sprint_issue si \
                     WHERE si.issue_id IN (i.id, i.parent_id) AND si.removed_at IS NULL",
                );
            }
            SystemField::FixVersion => {
                qb.push(
                    "SELECT fv.version_id::text, fv.version_id::text FROM issue_fix_version fv \
                     WHERE fv.issue_id = i.id",
                );
            }
            // Refused by `check`.
            SystemField::Key
            | SystemField::Summary
            | SystemField::Description
            | SystemField::Text
            | SystemField::Parent => {
                qb.push("SELECT NULL::text, NULL::text WHERE false");
            }
        },
        Field::Custom(_) => push_custom_values(qb, group, defs, period, time_zone),
    }
}

/// The values of a custom field, from each of its definitions (a ticket
/// holds the one of its configuration only).
fn push_custom_values(
    qb: &mut QueryBuilder<Postgres>,
    group: &GroupBy,
    defs: &[CustomDef],
    period: &str,
    time_zone: &str,
) {
    if defs.is_empty() {
        qb.push("SELECT NULL::text, NULL::text WHERE false");
        return;
    }
    // A checkbox holds no value until ticked: unticked.
    if defs.iter().all(|d| d.kind == Kind::Checkbox) {
        qb.push("SELECT x.v, CASE x.v WHEN 'true' THEN '1' ELSE '2' END FROM (SELECT CASE WHEN COALESCE(");
        for def in defs {
            qb.push("i.fields -> ").push_bind(def.item.to_string()).push(", ");
        }
        qb.push("'false'::jsonb) = 'true'::jsonb THEN 'true' ELSE 'false' END AS v) x");
        return;
    }
    for (index, def) in defs.iter().enumerate() {
        if index > 0 {
            qb.push(" UNION ALL ");
        }
        let item = def.item.to_string();
        let json = |qb: &mut QueryBuilder<Postgres>| {
            qb.push("(i.fields -> ").push_bind(item.clone()).push(")");
        };
        match def.kind {
            Kind::Date | Kind::DateTime => {
                qb.push("SELECT x.v, x.v FROM (SELECT to_char(date_trunc('")
                    .push(period)
                    .push("', (CASE WHEN jsonb_typeof(");
                json(qb);
                qb.push(") = 'string' THEN (i.fields ->> ")
                    .push_bind(item.clone())
                    .push(")");
                if def.kind == Kind::Date {
                    qb.push("::date::timestamp END)");
                } else {
                    qb.push("::timestamptz END) AT TIME ZONE ")
                        .push_bind(time_zone.to_owned());
                }
                qb.push("), 'YYYY-MM-DD') AS v) x WHERE x.v IS NOT NULL");
            }
            Kind::Number => {
                let width = group.width.unwrap_or(1.0).to_string();
                qb.push("SELECT trim_scale(x.n)::text, x.n FROM (SELECT floor((CASE WHEN jsonb_typeof(");
                json(qb);
                qb.push(") = 'number' THEN (i.fields ->> ")
                    .push_bind(item.clone())
                    .push(")::numeric END) / ")
                    .push_bind(width.clone())
                    .push("::numeric) * ")
                    .push_bind(width)
                    .push("::numeric AS n) x WHERE x.n IS NOT NULL");
            }
            // The first level of the cascade.
            Kind::CascadingSelect => {
                qb.push("SELECT e, e FROM jsonb_array_elements_text(CASE WHEN jsonb_typeof(");
                json(qb);
                qb.push(") = 'array' AND jsonb_array_length(");
                json(qb);
                qb.push(") > 0 THEN jsonb_build_array(");
                json(qb);
                qb.push(" -> 0) ELSE '[]'::jsonb END) e");
            }
            // One value or a list of them (multi-select, labels, users).
            _ => {
                qb.push("SELECT e, e FROM jsonb_array_elements_text(CASE jsonb_typeof(");
                json(qb);
                qb.push(") WHEN 'array' THEN ");
                json(qb);
                qb.push(" WHEN 'string' THEN jsonb_build_array(");
                json(qb);
                qb.push(") ELSE '[]'::jsonb END) e");
            }
        }
    }
}

fn translations(json: serde_json::Value) -> BTreeMap<String, String> {
    serde_json::from_value(json).unwrap_or_default()
}

fn uuids(values: &[String]) -> Vec<Uuid> {
    values.iter().filter_map(|v| Uuid::parse_str(v).ok()).collect()
}

/// The labels of the values of `buckets` (and their category, for
/// statuses), those named from their value left out.
async fn labels(
    conn: &mut PgConnection,
    group: &GroupBy,
    defs: &[CustomDef],
    buckets: &[Bucket<String>],
) -> Result<HashMap<String, (BucketLabel, Option<String>)>, sqlx::Error> {
    let values: Vec<String> = buckets.iter().filter_map(|b| b.value.clone()).collect();
    let mut named = HashMap::new();
    if values.is_empty() {
        return Ok(named);
    }
    let text = |label: String| (BucketLabel::Text(label), None);
    match &group.field {
        Field::System(SystemField::Project) => {
            for row in sqlx::query!("SELECT id, name FROM node WHERE id = ANY($1)", &uuids(&values))
                .fetch_all(&mut *conn)
                .await?
            {
                named.insert(row.id.to_string(), text(row.name));
            }
        }
        Field::System(SystemField::Type) => {
            for row in sqlx::query!(
                r#"
                SELECT DISTINCT ON (t.key) t.key, t.label
                FROM issue_type t
                JOIN project_config_version v ON v.id = t.version_id AND v.state = 'published'
                WHERE t.key = ANY($1)
                ORDER BY t.key, t.position
                "#,
                &values
            )
            .fetch_all(&mut *conn)
            .await?
            {
                named.insert(row.key, (BucketLabel::Translated(translations(row.label)), None));
            }
        }
        Field::System(SystemField::Status) => {
            for row in sqlx::query!(
                r#"
                SELECT DISTINCT ON (s.key) s.key, s.label, s.category
                FROM workflow_status s
                JOIN project_config_version v ON v.id = s.version_id AND v.state = 'published'
                WHERE s.key = ANY($1)
                ORDER BY s.key, s.position
                "#,
                &values
            )
            .fetch_all(&mut *conn)
            .await?
            {
                named.insert(
                    row.key,
                    (
                        BucketLabel::Translated(translations(row.label)),
                        Some(row.category),
                    ),
                );
            }
        }
        Field::System(SystemField::Assignee | SystemField::Reporter) => {
            named.extend(people(conn, &values).await?);
        }
        Field::System(SystemField::Sprint) => {
            for row in sqlx::query!("SELECT id, name FROM sprint WHERE id = ANY($1)", &uuids(&values))
                .fetch_all(&mut *conn)
                .await?
            {
                named.insert(row.id.to_string(), text(row.name));
            }
        }
        Field::System(SystemField::FixVersion) => {
            for row in sqlx::query!("SELECT id, name FROM version WHERE id = ANY($1)", &uuids(&values))
                .fetch_all(&mut *conn)
                .await?
            {
                named.insert(row.id.to_string(), text(row.name));
            }
        }
        Field::System(_) => {}
        Field::Custom(_) => {
            let kind = defs.first().map(|d| d.kind);
            match kind {
                Some(Kind::SingleSelect | Kind::MultiSelect | Kind::CascadingSelect) => {
                    fn walk(values: &[ListValue], found: &mut HashMap<String, BTreeMap<String, String>>) {
                        for value in values {
                            found
                                .entry(Uuid::from_u128(value.id).to_string())
                                .or_insert_with(|| value.labels.clone());
                            walk(&value.children, found);
                        }
                    }
                    let mut found = HashMap::new();
                    for def in defs {
                        walk(def.options.values.as_deref().unwrap_or_default(), &mut found);
                    }
                    for value in &values {
                        if let Some(labels) = found.remove(value) {
                            named.insert(value.clone(), (BucketLabel::Translated(labels), None));
                        }
                    }
                }
                Some(Kind::User) => named.extend(people(conn, &values).await?),
                Some(Kind::Group) => {
                    for row in sqlx::query!(
                        r#"SELECT id, name FROM "group" WHERE id = ANY($1)"#,
                        &uuids(&values)
                    )
                    .fetch_all(&mut *conn)
                    .await?
                    {
                        named.insert(row.id.to_string(), text(row.name));
                    }
                }
                Some(Kind::Labels) => {
                    for value in &values {
                        named.insert(value.clone(), text(value.clone()));
                    }
                }
                _ => {}
            }
        }
    }
    Ok(named)
}

/// The names of the accounts `values` (pseudonyms once erased).
async fn people(
    conn: &mut PgConnection,
    values: &[String],
) -> Result<HashMap<String, (BucketLabel, Option<String>)>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"SELECT a.id AS "id!", app_member_name(a.id) AS "name?" FROM unnest($1::uuid[]) AS a(id)"#,
        &uuids(values)
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| Some((row.id.to_string(), (BucketLabel::Text(row.name?), None))))
        .collect())
}
