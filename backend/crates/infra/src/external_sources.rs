//! Sources that feed list fields from another system (P02-US05): their
//! settings, reading them, and the values they gave. Row-level security
//! scopes every query to the current tenant.
//!
//! A value keeps its id as long as the source gives the same key: tickets
//! hold that id. One gone from the source becomes obsolete, and comes back
//! with the same id if the source gives it again.

use std::collections::BTreeMap;
use std::time::Duration;

use domain::external_sources::{
    ExternalValue, Frequency, Kind, MAX_BYTES, MAX_KEPT, Read, ReadError, collect,
};
use domain::fields::{ListValue, Options};
use serde_json::Value as Json;
use sqlx::postgres::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::http_client::HttpClient;
use crate::imports::Encrypted;
use crate::imports::source::{SourceError, source_error};

/// The language the label of a value is filed under: a source has one
/// label, shown whatever the language of the member.
const LABEL_LANGUAGE: &str = "fr";

/// A source, its secret encrypted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalSource {
    pub id: Uuid,
    pub name: String,
    pub kind: String,
    pub url: Option<String>,
    pub items_path: String,
    pub key_field: String,
    pub label_field: String,
    pub secret_ciphertext: Option<Vec<u8>>,
    pub secret_nonce: Option<Vec<u8>>,
    pub frequency: Option<String>,
    /// Waiting for the worker, or read by it now.
    pub pending: bool,
    pub synced_at: Option<OffsetDateTime>,
    pub failure: Option<String>,
    pub failing_since: Option<OffsetDateTime>,
    pub skipped_count: i32,
    pub value_count: i64,
    pub obsolete_count: i64,
    pub created_at: OffsetDateTime,
    pub version: i64,
}

impl ExternalSource {
    /// The database only holds the kinds of the domain.
    pub fn kind(&self) -> Kind {
        Kind::parse(&self.kind).unwrap_or(Kind::Csv)
    }

    pub fn frequency(&self) -> Option<Frequency> {
        self.frequency.as_deref().and_then(Frequency::parse)
    }
}

/// The settings of a source, checked (`domain::external_sources`).
#[derive(Debug, Clone, Copy)]
pub struct SourceFields<'a> {
    pub name: &'a str,
    pub kind: Kind,
    pub url: Option<&'a str>,
    pub items_path: &'a str,
    pub key_field: &'a str,
    pub label_field: &'a str,
    pub frequency: Option<Frequency>,
}

/// Why a write did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteConflict {
    NotFound,
    VersionMismatch,
    NameTaken,
}

fn name_taken(err: sqlx::Error) -> Result<WriteConflict, sqlx::Error> {
    match err {
        sqlx::Error::Database(db) if db.constraint() == Some("external_source_name_unique") => {
            Ok(WriteConflict::NameTaken)
        }
        err => Err(err),
    }
}

/// The sources of the organization, by name.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<ExternalSource>, sqlx::Error> {
    select(conn, None).await
}

pub async fn find(conn: &mut PgConnection, id: Uuid) -> Result<Option<ExternalSource>, sqlx::Error> {
    Ok(select(conn, Some(id)).await?.pop())
}

async fn select(conn: &mut PgConnection, id: Option<Uuid>) -> Result<Vec<ExternalSource>, sqlx::Error> {
    sqlx::query_as!(
        ExternalSource,
        r#"
        SELECT s.id, s.name, s.kind, s.url, s.items_path, s.key_field, s.label_field,
               s.secret_ciphertext, s.secret_nonce, s.frequency,
               coalesce(s.next_sync_at <= now(), false) AS "pending!", s.synced_at, s.failure, s.failing_since,
               s.skipped_count, v.active AS "value_count!", v.obsolete AS "obsolete_count!",
               s.created_at, s.version
        FROM external_source s
        CROSS JOIN LATERAL (
            SELECT count(*) FILTER (WHERE obsolete_at IS NULL) AS active,
                   count(*) FILTER (WHERE obsolete_at IS NOT NULL) AS obsolete
            FROM external_value WHERE source_id = s.id
        ) v
        WHERE $1::uuid IS NULL OR s.id = $1
        ORDER BY lower(s.name), s.id
        "#,
        id
    )
    .fetch_all(conn)
    .await
}

/// Adds a source. An address is read as soon as a worker is free.
pub async fn create(
    conn: &mut PgConnection,
    id: Uuid,
    fields: &SourceFields<'_>,
    secret: Option<Encrypted<'_>>,
) -> Result<Result<(), WriteConflict>, sqlx::Error> {
    let created = sqlx::query!(
        r#"
        INSERT INTO external_source
            (id, tenant_id, name, kind, url, items_path, key_field, label_field, frequency,
             secret_ciphertext, secret_nonce, next_sync_at)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, $7, $8, $9, $10,
                CASE WHEN $3 = 'json' THEN now() END)
        "#,
        id,
        fields.name,
        fields.kind.as_str(),
        fields.url,
        fields.items_path,
        fields.key_field,
        fields.label_field,
        fields.frequency.map(Frequency::as_str),
        secret.as_ref().map(|s| s.ciphertext),
        secret.as_ref().map(|s| s.nonce)
    )
    .execute(conn)
    .await;
    match created {
        Ok(_) => Ok(Ok(())),
        Err(err) => name_taken(err).map(Err),
    }
}

/// What becomes of the stored secret.
#[derive(Debug, Clone, Copy)]
pub enum SecretChange<'a> {
    Keep,
    Remove,
    Set(Encrypted<'a>),
}

/// Changes the source `id`, if its version is one of `expected` (`None`:
/// any); its kind stays. An address is read again at once.
pub async fn update(
    conn: &mut PgConnection,
    id: Uuid,
    expected: Option<&[i64]>,
    fields: &SourceFields<'_>,
    secret: SecretChange<'_>,
) -> Result<Result<(), WriteConflict>, sqlx::Error> {
    let (keep, secret) = match secret {
        SecretChange::Keep => (true, None),
        SecretChange::Remove => (false, None),
        SecretChange::Set(secret) => (false, Some(secret)),
    };
    let updated = sqlx::query!(
        r#"
        UPDATE external_source
        SET name = $3, url = $4, items_path = $5, key_field = $6, label_field = $7, frequency = $8,
            secret_ciphertext = CASE WHEN $9 THEN secret_ciphertext ELSE $10 END,
            secret_nonce = CASE WHEN $9 THEN secret_nonce ELSE $11 END,
            next_sync_at = CASE WHEN kind = 'json' THEN now() END, locked_until = NULL,
            version = version + 1
        WHERE id = $1 AND ($2::bigint[] IS NULL OR version = ANY($2))
        "#,
        id,
        expected,
        fields.name,
        fields.url,
        fields.items_path,
        fields.key_field,
        fields.label_field,
        fields.frequency.map(Frequency::as_str),
        keep,
        secret.as_ref().map(|s| s.ciphertext),
        secret.as_ref().map(|s| s.nonce)
    )
    .execute(&mut *conn)
    .await;
    match updated {
        Ok(done) if done.rows_affected() == 1 => Ok(Ok(())),
        Ok(_) => conflict(conn, id).await.map(Err),
        Err(err) => name_taken(err).map(Err),
    }
}

/// Removes the source `id` and its values, if its version is expected.
pub async fn delete(
    conn: &mut PgConnection,
    id: Uuid,
    expected: Option<&[i64]>,
) -> Result<Result<(), WriteConflict>, sqlx::Error> {
    let deleted = sqlx::query!(
        "DELETE FROM external_source WHERE id = $1 AND ($2::bigint[] IS NULL OR version = ANY($2))",
        id,
        expected
    )
    .execute(&mut *conn)
    .await?;
    if deleted.rows_affected() == 1 {
        Ok(Ok(()))
    } else {
        conflict(conn, id).await.map(Err)
    }
}

async fn conflict(conn: &mut PgConnection, id: Uuid) -> Result<WriteConflict, sqlx::Error> {
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM external_source WHERE id = $1) AS "exists!""#,
        id
    )
    .fetch_one(conn)
    .await?;
    Ok(if exists {
        WriteConflict::VersionMismatch
    } else {
        WriteConflict::NotFound
    })
}

/// Holds the source `id` until the transaction ends, so that no field takes
/// it while it is removed; its version, or none if there is no such source.
pub async fn lock(conn: &mut PgConnection, id: Uuid) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar!("SELECT version FROM external_source WHERE id = $1 FOR UPDATE", id)
        .fetch_optional(conn)
        .await
}

/// The keys of the fields fed by the source `id`, in any version of a
/// configuration kept: the tickets hold values of the published one, and
/// drafts will.
pub async fn fields_of(conn: &mut PgConnection, id: Uuid) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar!(
        r#"
        SELECT DISTINCT f.key FROM field_def f
        JOIN project_config_version v ON v.id = f.version_id AND v.state IN ('draft', 'published')
        WHERE f.options->>'sourceId' = $1
        ORDER BY f.key
        "#,
        id.to_string()
    )
    .fetch_all(conn)
    .await
}

/// Has the address of the source `id` read as soon as a worker is free;
/// `false` if it is no address.
pub async fn ask_sync(conn: &mut PgConnection, id: Uuid) -> Result<bool, sqlx::Error> {
    let asked = sqlx::query!(
        "UPDATE external_source SET next_sync_at = now() WHERE id = $1 AND kind = 'json'",
        id
    )
    .execute(conn)
    .await?;
    Ok(asked.rows_affected() == 1)
}

// --- Reading ---------------------------------------------------------------

/// Why a source gave no values.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyncError {
    #[error(transparent)]
    Source(#[from] SourceError),
    #[error("no list of values: {}", .0.code())]
    Read(ReadError),
    /// The obsolete values kept leave no room.
    #[error("too many values kept")]
    Full,
}

impl SyncError {
    /// A stable code, for the API and the translations.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Source(err) => err.code(),
            Self::Read(err) => err.code(),
            Self::Full => "too_many_kept",
        }
    }
}

/// Where the values are in the JSON of an address.
#[derive(Debug, Clone, Copy)]
pub struct Location<'a> {
    pub items_path: &'a str,
    pub key_field: &'a str,
    pub label_field: &'a str,
}

/// What `path` (`address.city`) leads to in `json`; the whole when empty.
fn at<'j>(json: &'j Json, path: &str) -> Option<&'j Json> {
    path.trim()
        .split('.')
        .filter(|step| !step.is_empty())
        .try_fold(json, |json, step| match json {
            Json::Array(items) => items.get(step.parse::<usize>().ok()?),
            json => json.get(step),
        })
}

fn text_at(json: &Json, path: &str) -> Option<String> {
    match at(json, path)? {
        Json::String(text) => Some(text.clone()),
        Json::Number(number) => Some(number.to_string()),
        Json::Bool(value) => Some(value.to_string()),
        _ => None,
    }
}

/// The values of the JSON `answer`.
pub fn read_json(answer: &Json, location: Location<'_>) -> Result<Read, ReadError> {
    let items = at(answer, location.items_path)
        .and_then(Json::as_array)
        .ok_or(ReadError::NotAList)?;
    collect(items.iter().map(|item| {
        (
            text_at(item, location.key_field),
            text_at(item, location.label_field),
        )
    }))
}

/// Reads the values an address gives now.
pub async fn fetch(
    http: &HttpClient,
    url: &str,
    authorization: Option<&str>,
    location: Location<'_>,
) -> Result<Read, SyncError> {
    let answer: Json = http
        .get_list(url, authorization, MAX_BYTES)
        .await
        .map_err(source_error)?;
    read_json(&answer, location).map_err(SyncError::Read)
}

/// A source claimed by a worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Claimed {
    pub id: Uuid,
    pub tenant_id: Uuid,
}

/// Claims the next source due, of any organization, for `lease`.
pub async fn claim(pool: &PgPool, lease: Duration) -> Result<Option<Claimed>, sqlx::Error> {
    sqlx::query_as!(
        Claimed,
        r#"SELECT id AS "id!", tenant_id AS "tenant_id!" FROM app_claim_external_source($1)"#,
        i32::try_from(lease.as_secs()).unwrap_or(i32::MAX)
    )
    .fetch_optional(pool)
    .await
}

/// Makes `read` the values of the source `id`: those it has are renamed and
/// put in its order, the new ones added, the others made obsolete. Nothing
/// changes when they would be too many to keep.
pub async fn store(
    conn: &mut PgConnection,
    id: Uuid,
    read: &Read,
) -> Result<Result<(), SyncError>, sqlx::Error> {
    let keys: Vec<&str> = read.values.iter().map(|v| v.key.as_str()).collect();
    let kept = sqlx::query_scalar!(
        r#"SELECT count(*) AS "kept!" FROM external_value WHERE source_id = $1 AND NOT (external_key = ANY($2))"#,
        id,
        &keys as &[&str]
    )
    .fetch_one(&mut *conn)
    .await?;
    if kept + i64::try_from(keys.len()).unwrap_or(i64::MAX) > MAX_KEPT {
        return Ok(Err(SyncError::Full));
    }
    let ids: Vec<Uuid> = keys.iter().map(|_| crate::id::new_id()).collect();
    let labels: Vec<&str> = read
        .values
        .iter()
        .map(|v: &ExternalValue| v.label.as_str())
        .collect();
    sqlx::query!(
        r#"
        INSERT INTO external_value (id, tenant_id, source_id, external_key, label, position)
        SELECT v.id, app_current_tenant(), $1, v.external_key, v.label, v.position::integer
        FROM unnest($2::uuid[], $3::text[], $4::text[]) WITH ORDINALITY AS v (id, external_key, label, position)
        ON CONFLICT (source_id, external_key) DO UPDATE
        SET label = EXCLUDED.label, position = EXCLUDED.position, obsolete_at = NULL,
            version = external_value.version + 1
        WHERE (external_value.label, external_value.position, external_value.obsolete_at)
            IS DISTINCT FROM (EXCLUDED.label, EXCLUDED.position, NULL::timestamptz)
        "#,
        id,
        &ids,
        &keys as &[&str],
        &labels as &[&str]
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        r#"
        UPDATE external_value SET obsolete_at = now(), version = version + 1
        WHERE source_id = $1 AND obsolete_at IS NULL AND NOT (external_key = ANY($2))
        "#,
        id,
        &keys as &[&str]
    )
    .execute(&mut *conn)
    .await?;
    let hours = find(conn, id)
        .await?
        .and_then(|s| s.frequency())
        .map(Frequency::hours);
    sqlx::query!(
        r#"
        UPDATE external_source
        SET synced_at = now(), tried_at = now(), failure = NULL, failing_since = NULL, skipped_count = $2,
            locked_until = NULL, next_sync_at = now() + make_interval(hours => $3)
        WHERE id = $1
        "#,
        id,
        i32::try_from(read.skipped).unwrap_or(i32::MAX),
        hours
    )
    .execute(conn)
    .await?;
    Ok(Ok(()))
}

/// Records that the source `id` could not be read, its values kept; whether
/// it could the time before, so that admins are told once. It is read again
/// at its usual pace, or within the hour.
pub async fn fail(conn: &mut PgConnection, id: Uuid, code: &str) -> Result<bool, sqlx::Error> {
    let first = sqlx::query_scalar!(
        r#"
        UPDATE external_source s
        SET tried_at = now(), failure = $2, failing_since = coalesce(s.failing_since, now()),
            locked_until = NULL, next_sync_at = CASE WHEN s.kind = 'json' THEN now() + interval '1 hour' END
        FROM (SELECT id, failing_since FROM external_source WHERE id = $1 FOR UPDATE) before
        WHERE s.id = before.id
        RETURNING before.failing_since IS NULL AS "first!"
        "#,
        id,
        code
    )
    .fetch_optional(conn)
    .await?;
    Ok(first.unwrap_or(false))
}

/// The organization, as emails name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tenant {
    pub name: String,
    pub slug: String,
}

pub async fn tenant(conn: &mut PgConnection) -> Result<Tenant, sqlx::Error> {
    sqlx::query_as!(
        Tenant,
        "SELECT name, slug FROM tenant WHERE id = app_current_tenant()"
    )
    .fetch_one(conn)
    .await
}

/// An admin of the organization, to write to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Admin {
    pub email: String,
    pub locale: String,
}

/// The active admins of the organization.
pub async fn admins(conn: &mut PgConnection) -> Result<Vec<Admin>, sqlx::Error> {
    sqlx::query_as!(
        Admin,
        r#"
        SELECT a.email, coalesce(a.locale, t.default_locale) AS "locale!"
        FROM membership m
        JOIN account a ON a.id = m.account_id
        JOIN tenant t ON t.id = m.tenant_id
        WHERE m.tenant_role = 'tenant_admin' AND m.status = 'active'
        ORDER BY a.email
        "#
    )
    .fetch_all(conn)
    .await
}

// --- The values ------------------------------------------------------------

/// A value of a source, as offered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    pub id: Uuid,
    pub label: String,
    /// Gone from the source.
    pub obsolete: bool,
}

/// The values `ids` of the source `id`, the obsolete ones included.
pub async fn named(conn: &mut PgConnection, id: Uuid, ids: &[Uuid]) -> Result<Vec<Offered>, sqlx::Error> {
    sqlx::query_as!(
        Offered,
        r#"
        SELECT id, label, obsolete_at IS NOT NULL AS "obsolete!" FROM external_value
        WHERE source_id = $1 AND id = ANY($2)
        ORDER BY position, id
        "#,
        id,
        ids
    )
    .fetch_all(conn)
    .await
}

/// The values of the source `id` offered whose label or key holds `search`,
/// `limit` at most: those starting with it first, then in its order.
pub async fn search(
    conn: &mut PgConnection,
    id: Uuid,
    search: &str,
    limit: i64,
) -> Result<Vec<Offered>, sqlx::Error> {
    sqlx::query_as!(
        Offered,
        r#"
        SELECT id, label, false AS "obsolete!" FROM external_value
        WHERE source_id = $1 AND obsolete_at IS NULL
          AND (strpos(lower(label), lower($2)) > 0 OR strpos(lower(external_key), lower($2)) > 0)
        ORDER BY NOT starts_with(lower(label), lower($2)), position, id
        LIMIT $3
        "#,
        id,
        search,
        limit
    )
    .fetch_all(conn)
    .await
}

/// Gives each of `options` fed by a source the values of that source, as if
/// the field defined them: an obsolete value is a deactivated one.
pub async fn fill<'o>(
    conn: &mut PgConnection,
    options: impl IntoIterator<Item = &'o mut Options>,
) -> Result<(), sqlx::Error> {
    let fed: Vec<(Uuid, &mut Options)> = options
        .into_iter()
        .filter_map(|o| o.source_id.map(|id| (Uuid::from_u128(id), o)))
        .collect();
    if fed.is_empty() {
        return Ok(());
    }
    let sources: Vec<Uuid> = fed.iter().map(|(id, _)| *id).collect();
    let rows = sqlx::query!(
        r#"
        SELECT source_id, id, label, obsolete_at IS NULL AS "active!"
        FROM external_value WHERE source_id = ANY($1)
        ORDER BY source_id, obsolete_at IS NOT NULL, position, id
        "#,
        &sources
    )
    .fetch_all(conn)
    .await?;
    let mut values: BTreeMap<Uuid, Vec<ListValue>> = BTreeMap::new();
    for row in rows {
        values.entry(row.source_id).or_default().push(ListValue {
            id: row.id.as_u128(),
            labels: [(LABEL_LANGUAGE.to_owned(), row.label)].into(),
            active: row.active,
            children: Vec::new(),
        });
    }
    for (source, options) in fed {
        options.values = Some(values.get(&source).cloned().unwrap_or_default());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const LOCATION: Location<'static> = Location {
        items_path: "data.items",
        key_field: "ref.code",
        label_field: "name",
    };

    #[test]
    fn values_are_read_where_the_admin_says() {
        let answer = json!({"data": {"items": [
            {"ref": {"code": 12}, "name": "Acme"},
            {"ref": {"code": "b"}, "name": " Beta  Corp "},
            {"name": "No code"},
            {"ref": {"code": "c"}, "name": {"fr": "Objet"}},
        ]}});
        let read = read_json(&answer, LOCATION).unwrap();
        let found: Vec<(&str, &str)> = read
            .values
            .iter()
            .map(|v| (v.key.as_str(), v.label.as_str()))
            .collect();
        assert_eq!(found, [("12", "Acme"), ("b", "Beta Corp")]);
        assert_eq!(read.skipped, 2);
        let root = Location {
            items_path: "",
            key_field: "0",
            label_field: "1",
        };
        assert_eq!(read_json(&json!([["k", "l"]]), root).unwrap().values.len(), 1);
    }

    #[test]
    fn an_answer_without_the_list_says_why() {
        for (answer, error) in [
            (json!({"data": []}), ReadError::NotAList),
            (json!({"data": {"items": {"a": 1}}}), ReadError::NotAList),
            (json!({"data": {"items": []}}), ReadError::Empty),
            (json!({"data": {"items": [{"name": "a"}]}}), ReadError::NoKey),
            (
                json!({"data": {"items": [{"ref": {"code": 1}}]}}),
                ReadError::NoLabel,
            ),
        ] {
            assert_eq!(read_json(&answer, LOCATION), Err(error), "{answer}");
        }
        assert_eq!(SyncError::Read(ReadError::NoKey).code(), "no_key");
        assert_eq!(SyncError::Source(SourceError::Address).code(), "address_refused");
    }
}
