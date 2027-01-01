//! SQL of time entries (L10-US01, `domain::time_tracking`). Row-level
//! security scopes every query to the current tenant.
//!
//! Lists page on `(work_date, id)`: the [`Keyset`] carries the work date as
//! midnight UTC in `created_at`, so the API's opaque cursors serve here too.

use domain::audit::Origin;
use domain::time_tracking;
use sqlx::postgres::PgConnection;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::capacity::local_date;
use crate::pagination::{Keyset, Page, page_from_rows};

/// An entry as stored, with its author's name and its ticket.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeEntry {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub project_id: Uuid,
    pub issue_key: String,
    pub issue_summary: String,
    /// None: an account removed for good.
    pub account_id: Option<Uuid>,
    /// The name the author shows under: "Deleted user #N" once erased, none
    /// when no longer a member.
    pub author_name: Option<String>,
    /// Who logged it at the source of an import, without an account here.
    pub external_author: Option<String>,
    pub resource_id: Option<Uuid>,
    pub work_date: Date,
    pub minutes: i32,
    pub comment: Option<String>,
    pub billable: bool,
    pub origin: Origin,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub version: i64,
}

/// What an entry holds when logged or changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written<'a> {
    pub work_date: Date,
    pub minutes: i32,
    pub comment: Option<&'a str>,
    pub billable: bool,
}

/// Total minutes of a list of entries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Totals {
    pub minutes: i64,
    pub billable_minutes: i64,
}

struct Row {
    id: Uuid,
    issue_id: Uuid,
    project_id: Uuid,
    issue_key: String,
    issue_summary: String,
    account_id: Option<Uuid>,
    author_name: Option<String>,
    external_author: Option<String>,
    resource_id: Option<Uuid>,
    work_date: Date,
    minutes: i32,
    comment: Option<String>,
    billable: bool,
    origin: String,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
    version: i64,
}

impl From<Row> for TimeEntry {
    fn from(r: Row) -> Self {
        Self {
            id: r.id,
            issue_id: r.issue_id,
            project_id: r.project_id,
            issue_key: r.issue_key,
            issue_summary: r.issue_summary,
            account_id: r.account_id,
            author_name: r.author_name,
            external_author: r.external_author,
            resource_id: r.resource_id,
            work_date: r.work_date,
            minutes: r.minutes,
            comment: r.comment,
            billable: r.billable,
            // The database checks the origins.
            origin: Origin::parse(&r.origin).unwrap_or_default(),
            created_at: r.created_at,
            updated_at: r.updated_at,
            version: r.version,
        }
    }
}

/// The position of `entry` in a list.
pub fn keyset_of(entry: &TimeEntry) -> Keyset {
    Keyset {
        created_at: entry.work_date.midnight().assume_utc(),
        id: entry.id,
    }
}

fn after(keyset: Option<Keyset>) -> (Option<Date>, Uuid) {
    keyset.map_or((None, Uuid::nil()), |k| (Some(k.created_at.date()), k.id))
}

/// Today for `account` in the current tenant: in their time zone, else the
/// tenant's.
pub async fn today_of(conn: &mut PgConnection, account: Uuid) -> Result<Date, sqlx::Error> {
    sqlx::query_scalar!(
        r#"
        SELECT (now() AT TIME ZONE coalesce((SELECT a.time_zone FROM account a WHERE a.id = $1), t.time_zone))::date
               AS "day!"
        FROM tenant t
        WHERE t.id = app_current_tenant()
        "#,
        account
    )
    .fetch_one(conn)
    .await
}

/// Serializes, until the transaction ends, the writes of `account`'s
/// entries on `day`, so that two at once cannot both pass the 24 h check.
pub async fn lock_day(conn: &mut PgConnection, account: Uuid, day: Date) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended('time_entry:' || $1::uuid::text || ':' || $2::date::text, 0))",
        account,
        day
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// The minutes `account` logged on `day`, `except` left out, on the tickets of
/// `projects` (all when `None`).
pub async fn logged_on(
    conn: &mut PgConnection,
    account: Uuid,
    day: Date,
    except: Option<Uuid>,
    projects: Option<&[Uuid]>,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(
        r#"
        SELECT coalesce(sum(minutes), 0)::bigint AS "minutes!"
        FROM time_entry
        WHERE account_id = $1 AND work_date = $2 AND ($3::uuid IS NULL OR id <> $3)
          AND ($4::uuid[] IS NULL OR EXISTS (
                  SELECT 1 FROM issue i WHERE i.id = time_entry.issue_id AND i.project_id = ANY ($4)))
        "#,
        account,
        day,
        except,
        projects
    )
    .fetch_one(conn)
    .await
}

/// Logs `written` on the ticket `issue` for `account` (with its resource
/// `resource`), from `origin`; the entry as stored.
pub async fn insert(
    conn: &mut PgConnection,
    id: Uuid,
    issue: Uuid,
    account: Uuid,
    resource: Option<Uuid>,
    origin: Origin,
    written: &Written<'_>,
) -> Result<TimeEntry, sqlx::Error> {
    sqlx::query!(
        r#"
        INSERT INTO time_entry (id, tenant_id, issue_id, account_id, resource_id, work_date, minutes, comment, billable,
                                origin)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, $7, $8, $9)
        "#,
        id,
        issue,
        account,
        resource,
        written.work_date,
        written.minutes,
        written.comment,
        written.billable,
        origin.as_str()
    )
    .execute(&mut *conn)
    .await?;
    find(conn, id).await?.ok_or(sqlx::Error::RowNotFound)
}

/// The entry `id`.
pub async fn find(conn: &mut PgConnection, id: Uuid) -> Result<Option<TimeEntry>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        r#"
        SELECT e.id, e.issue_id, i.project_id, i.key AS issue_key, i.summary AS issue_summary, e.account_id,
               app_member_name(e.account_id) AS "author_name?", e.external_author, e.resource_id, e.work_date,
               e.minutes, e.comment, e.billable, e.origin, e.created_at, e.updated_at, e.version
        FROM time_entry e
        JOIN issue i ON i.id = e.issue_id
        WHERE e.id = $1
        "#,
        id
    )
    .fetch_optional(conn)
    .await
    .map(|row| row.map(TimeEntry::from))
}

/// A page of the entries of the ticket `issue`, newest work date first,
/// after `after`.
pub async fn of_issue(
    conn: &mut PgConnection,
    issue: Uuid,
    limit: usize,
    after_entry: Option<Keyset>,
) -> Result<Page<TimeEntry>, sqlx::Error> {
    let (date, id) = after(after_entry);
    let rows = sqlx::query_as!(
        Row,
        r#"
        SELECT e.id, e.issue_id, i.project_id, i.key AS issue_key, i.summary AS issue_summary, e.account_id,
               app_member_name(e.account_id) AS "author_name?", e.external_author, e.resource_id, e.work_date,
               e.minutes, e.comment, e.billable, e.origin, e.created_at, e.updated_at, e.version
        FROM time_entry e
        JOIN issue i ON i.id = e.issue_id
        WHERE e.issue_id = $1 AND ($2::date IS NULL OR (e.work_date, e.id) < ($2, $3))
        ORDER BY e.work_date DESC, e.id DESC
        LIMIT $4
        "#,
        issue,
        date,
        id,
        i64::try_from(limit + 1).unwrap_or(i64::MAX)
    )
    .fetch_all(conn)
    .await?;
    Ok(page_from_rows(
        rows.into_iter().map(TimeEntry::from).collect(),
        limit,
        keyset_of,
    ))
}

/// The total minutes logged on the ticket `issue`, and the billable ones.
pub async fn totals_of_issue(conn: &mut PgConnection, issue: Uuid) -> Result<Totals, sqlx::Error> {
    let row = sqlx::query!(
        r#"
        SELECT coalesce(sum(minutes), 0)::bigint AS "minutes!",
               coalesce(sum(minutes) FILTER (WHERE billable), 0)::bigint AS "billable!"
        FROM time_entry
        WHERE issue_id = $1
        "#,
        issue
    )
    .fetch_one(conn)
    .await?;
    Ok(Totals {
        minutes: row.minutes,
        billable_minutes: row.billable,
    })
}

/// The time `account` logged from `from` to `to` (inclusive) on tickets of
/// `projects` (all when `None`): per local day, per ISO week, in all.
pub async fn totals_of_account(
    conn: &mut PgConnection,
    account: Uuid,
    from: Date,
    to: Date,
    projects: Option<&[Uuid]>,
) -> Result<time_tracking::Totals, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT e.work_date,
               sum(e.minutes)::bigint AS "minutes!",
               coalesce(sum(e.minutes) FILTER (WHERE e.billable), 0)::bigint AS "billable!"
        FROM time_entry e
        JOIN issue i ON i.id = e.issue_id
        WHERE e.account_id = $1 AND e.work_date BETWEEN $2 AND $3
          AND ($4::uuid[] IS NULL OR i.project_id = ANY ($4))
        GROUP BY e.work_date
        "#,
        account,
        from,
        to,
        projects
    )
    .fetch_all(conn)
    .await?;
    Ok(time_tracking::Totals::of_days(
        rows.into_iter()
            .filter_map(|row| {
                Some(time_tracking::Dated {
                    date: local_date(row.work_date)?,
                    spent: time_tracking::Spent {
                        minutes: row.minutes,
                        billable_minutes: row.billable,
                    },
                })
            })
            .collect(),
    ))
}

/// A page of the entries `account` logged from `from` to `to` (inclusive),
/// oldest work date first, after `after`; only on tickets of `projects`
/// (the projects the reader sees), all when `None`.
pub async fn of_account(
    conn: &mut PgConnection,
    account: Uuid,
    from: Date,
    to: Date,
    projects: Option<&[Uuid]>,
    limit: usize,
    after_entry: Option<Keyset>,
) -> Result<Page<TimeEntry>, sqlx::Error> {
    let (date, id) = after(after_entry);
    let rows = sqlx::query_as!(
        Row,
        r#"
        SELECT e.id, e.issue_id, i.project_id, i.key AS issue_key, i.summary AS issue_summary, e.account_id,
               app_member_name(e.account_id) AS "author_name?", e.external_author, e.resource_id, e.work_date,
               e.minutes, e.comment, e.billable, e.origin, e.created_at, e.updated_at, e.version
        FROM time_entry e
        JOIN issue i ON i.id = e.issue_id
        WHERE e.account_id = $1 AND e.work_date BETWEEN $2 AND $3
          AND ($4::uuid[] IS NULL OR i.project_id = ANY ($4))
          AND ($5::date IS NULL OR (e.work_date, e.id) > ($5, $6))
        ORDER BY e.work_date, e.id
        LIMIT $7
        "#,
        account,
        from,
        to,
        projects,
        date,
        id,
        i64::try_from(limit + 1).unwrap_or(i64::MAX)
    )
    .fetch_all(conn)
    .await?;
    Ok(page_from_rows(
        rows.into_iter().map(TimeEntry::from).collect(),
        limit,
        keyset_of,
    ))
}

/// Locks the entry `id` until the transaction ends; its version.
pub async fn lock(conn: &mut PgConnection, id: Uuid) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar!("SELECT version FROM time_entry WHERE id = $1 FOR UPDATE", id)
        .fetch_optional(conn)
        .await
}

/// Replaces what the entry `id` holds and bumps its version; it as stored.
pub async fn update(
    conn: &mut PgConnection,
    id: Uuid,
    written: &Written<'_>,
) -> Result<TimeEntry, sqlx::Error> {
    sqlx::query!(
        r#"
        UPDATE time_entry
        SET work_date = $2, minutes = $3, comment = $4, billable = $5, version = version + 1
        WHERE id = $1
        "#,
        id,
        written.work_date,
        written.minutes,
        written.comment,
        written.billable
    )
    .execute(&mut *conn)
    .await?;
    find(conn, id).await?.ok_or(sqlx::Error::RowNotFound)
}

/// Deletes the entry `id`.
pub async fn delete(conn: &mut PgConnection, id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!("DELETE FROM time_entry WHERE id = $1", id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Empties the comments of `account`'s entries (an erasure purging
/// comments); how many.
pub async fn purge_comments_of(conn: &mut PgConnection, account: Uuid) -> Result<u64, sqlx::Error> {
    let done = sqlx::query!(
        "UPDATE time_entry SET comment = NULL, version = version + 1 WHERE account_id = $1 AND comment IS NOT NULL",
        account
    )
    .execute(conn)
    .await?;
    Ok(done.rows_affected())
}
