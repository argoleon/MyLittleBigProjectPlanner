//! SQL of recurring series and their resources (L11-US01,
//! `domain::recurrence`). Row-level security scopes every query to the
//! current tenant; what a member sees and may change is decided by the
//! caller.

use sqlx::postgres::PgConnection;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

/// A series as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Series {
    pub id: Uuid,
    pub project_id: Uuid,
    pub summary: String,
    /// The `item_id` of the occurrences' type.
    pub type_id: Uuid,
    pub priority: String,
    pub fields: serde_json::Value,
    pub rrule: String,
    pub starts_on: Date,
    pub time_zone: String,
    pub exception_dates: Vec<Date>,
    pub duration_minutes: i32,
    /// `next`, `previous` or `skip`.
    pub non_working_day: String,
    /// `stay_open` or `close`.
    pub missed: String,
    /// Its fixed time slots, if any (L11-US06, `crate::time_slots::fixed_of`).
    pub fixed_time: Option<serde_json::Value>,
    pub created_by: Option<Uuid>,
    pub created_at: OffsetDateTime,
    pub version: i64,
}

/// A resource of a series, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesResource {
    pub series_id: Uuid,
    pub resource_id: Uuid,
    pub display_name: String,
    /// The resource's site calendar; `None`: the tenant's.
    pub calendar_id: Option<Uuid>,
    pub active: bool,
}

/// A series to create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSeries<'a> {
    pub id: Uuid,
    pub project_id: Uuid,
    pub summary: &'a str,
    pub type_id: Uuid,
    pub priority: &'a str,
    pub rrule: &'a str,
    pub starts_on: Date,
    pub time_zone: &'a str,
    pub exception_dates: &'a [Date],
    pub duration_minutes: i32,
    pub non_working_day: &'a str,
    pub created_by: Uuid,
    /// In order: the first one's calendar decides the working days.
    pub resources: &'a [Uuid],
}

/// Creates the series and its resources; it as stored.
pub async fn insert(conn: &mut PgConnection, new: &NewSeries<'_>) -> Result<Series, sqlx::Error> {
    sqlx::query!(
        r#"
        INSERT INTO recurring_series (id, tenant_id, project_id, summary, type_id, priority, rrule, starts_on,
                                      time_zone, exception_dates, duration_minutes, non_working_day, created_by)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
        "#,
        new.id,
        new.project_id,
        new.summary,
        new.type_id,
        new.priority,
        new.rrule,
        new.starts_on,
        new.time_zone,
        new.exception_dates,
        new.duration_minutes,
        new.non_working_day,
        new.created_by
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        r#"
        INSERT INTO series_assignment (tenant_id, series_id, resource_id, position)
        SELECT app_current_tenant(), $1, resource_id, (position - 1)::integer
        FROM unnest($2::uuid[]) WITH ORDINALITY AS given (resource_id, position)
        "#,
        new.id,
        new.resources
    )
    .execute(&mut *conn)
    .await?;
    find(conn, new.id).await?.ok_or(sqlx::Error::RowNotFound)
}

/// Gives the series `id` the values of `new` (its id, project and creator
/// left as they are) and its resources, in order; it as stored.
pub async fn update(conn: &mut PgConnection, id: Uuid, new: &NewSeries<'_>) -> Result<Series, sqlx::Error> {
    sqlx::query!(
        r#"
        UPDATE recurring_series
        SET summary = $2, type_id = $3, priority = $4, rrule = $5, starts_on = $6, time_zone = $7,
            exception_dates = $8, duration_minutes = $9, non_working_day = $10, version = version + 1
        WHERE id = $1
        "#,
        id,
        new.summary,
        new.type_id,
        new.priority,
        new.rrule,
        new.starts_on,
        new.time_zone,
        new.exception_dates,
        new.duration_minutes,
        new.non_working_day
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!("DELETE FROM series_assignment WHERE series_id = $1", id)
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        r#"
        INSERT INTO series_assignment (tenant_id, series_id, resource_id, position)
        SELECT app_current_tenant(), $1, resource_id, (position - 1)::integer
        FROM unnest($2::uuid[]) WITH ORDINALITY AS given (resource_id, position)
        "#,
        id,
        new.resources
    )
    .execute(&mut *conn)
    .await?;
    find(conn, id).await?.ok_or(sqlx::Error::RowNotFound)
}

/// Gives the series `id` the rule `rrule` and the removed dates
/// `exceptions`, nothing else changing (an end, a date removed); it as
/// stored.
pub async fn set_rule(
    conn: &mut PgConnection,
    id: Uuid,
    rrule: &str,
    exceptions: &[Date],
) -> Result<Series, sqlx::Error> {
    sqlx::query!(
        "UPDATE recurring_series SET rrule = $2, exception_dates = $3, version = version + 1 WHERE id = $1",
        id,
        rrule,
        exceptions
    )
    .execute(&mut *conn)
    .await?;
    find(conn, id).await?.ok_or(sqlx::Error::RowNotFound)
}

/// What the series `id` does with its missed occurrences (L11-US05):
/// `stay_open` or `close`.
pub async fn set_missed(conn: &mut PgConnection, id: Uuid, missed: &str) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE recurring_series SET missed = $2 WHERE id = $1 AND missed <> $2",
        id,
        missed
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Gives the series `id` its fixed time slots (L11-US06), or none.
pub async fn set_fixed_time(
    conn: &mut PgConnection,
    id: Uuid,
    fixed_time: Option<&serde_json::Value>,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE recurring_series SET fixed_time = $2 WHERE id = $1 AND fixed_time IS DISTINCT FROM $2",
        id,
        fixed_time
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Records that the series `id` comes from splitting `from`.
pub async fn set_split_from(conn: &mut PgConnection, id: Uuid, from: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE recurring_series SET split_from = $2 WHERE id = $1",
        id,
        from
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Deletes the series `id`: its tickets stay, no longer linked to it.
pub async fn delete(conn: &mut PgConnection, id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!("DELETE FROM recurring_series WHERE id = $1", id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Locks the series `id` until the transaction ends; its version, if it
/// exists.
pub async fn lock(conn: &mut PgConnection, id: Uuid) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar!(
        "SELECT version FROM recurring_series WHERE id = $1 FOR UPDATE",
        id
    )
    .fetch_optional(conn)
    .await
}

/// The series `ids`, or those of `project`, oldest first.
async fn select(
    conn: &mut PgConnection,
    ids: Option<&[Uuid]>,
    project: Option<Uuid>,
) -> Result<Vec<Series>, sqlx::Error> {
    sqlx::query_as!(
        Series,
        r#"
        SELECT id, project_id, summary, type_id, priority, fields, rrule, starts_on, time_zone,
               exception_dates, duration_minutes, non_working_day, missed, fixed_time, created_by, created_at,
               version
        FROM recurring_series
        WHERE ($1::uuid[] IS NULL OR id = ANY($1))
          AND ($2::uuid IS NULL OR project_id = $2)
        ORDER BY created_at, id
        "#,
        ids,
        project
    )
    .fetch_all(conn)
    .await
}

/// The series `id`.
pub async fn find(conn: &mut PgConnection, id: Uuid) -> Result<Option<Series>, sqlx::Error> {
    Ok(select(conn, Some(&[id]), None).await?.pop())
}

/// The series of `project`, oldest first.
pub async fn of_project(conn: &mut PgConnection, project: Uuid) -> Result<Vec<Series>, sqlx::Error> {
    select(conn, None, Some(project)).await
}

/// The resources of the series `ids`, by series, in their order.
pub async fn resources_of(conn: &mut PgConnection, ids: &[Uuid]) -> Result<Vec<SeriesResource>, sqlx::Error> {
    sqlx::query_as!(
        SeriesResource,
        r#"
        SELECT a.series_id, a.resource_id, r.display_name, r.calendar_id, r.active
        FROM series_assignment a
        JOIN resource r ON r.id = a.resource_id
        WHERE a.series_id = ANY($1)
        ORDER BY a.series_id, a.position
        "#,
        ids
    )
    .fetch_all(conn)
    .await
}

/// The time zone of `account`, else the tenant's.
pub async fn time_zone_of(conn: &mut PgConnection, account: Uuid) -> Result<String, sqlx::Error> {
    sqlx::query_scalar!(
        r#"
        SELECT coalesce((SELECT a.time_zone FROM account a WHERE a.id = $1), t.time_zone) AS "time_zone!"
        FROM tenant t
        WHERE t.id = app_current_tenant()
        "#,
        account
    )
    .fetch_one(conn)
    .await
}

/// Whether PostgreSQL knows the time zone `name` (an IANA name).
pub async fn is_time_zone(conn: &mut PgConnection, name: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM pg_catalog.pg_timezone_names WHERE name = $1) AS "known!""#,
        name
    )
    .fetch_one(conn)
    .await
}

/// The active resources among `ids`, each with its site calendar.
pub async fn active_resources(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> Result<Vec<(Uuid, Option<Uuid>)>, sqlx::Error> {
    let rows = sqlx::query!(
        "SELECT id, calendar_id FROM resource WHERE id = ANY($1) AND active",
        ids
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.id, r.calendar_id)).collect())
}

/// Today in the time zone `zone`.
pub async fn today_in(conn: &mut PgConnection, zone: &str) -> Result<Date, sqlx::Error> {
    sqlx::query_scalar!(r#"SELECT (now() AT TIME ZONE $1)::date AS "day!""#, zone)
        .fetch_one(conn)
        .await
}
