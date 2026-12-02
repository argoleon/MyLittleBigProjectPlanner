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
               exception_dates, duration_minutes, non_working_day, missed, created_by, created_at, version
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
