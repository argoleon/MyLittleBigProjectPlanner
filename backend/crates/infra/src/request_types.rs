//! SQL of the request types of portals and of their public status labels
//! (L13-US02). Row-level security scopes every query to the current tenant.
//! The write functions take validated input (domain::request_types).

use std::collections::BTreeMap;

use domain::request_types::{Builtin, FieldRef, Item, MAX_REQUEST_TYPES};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnection;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

type Labels = BTreeMap<String, String>;

/// A request type of a portal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestType {
    pub id: Uuid,
    pub portal_id: Uuid,
    /// Item id of the issue type of its tickets.
    pub issue_type_id: Uuid,
    pub name_translations: Labels,
    pub description_translations: Labels,
    pub icon: String,
    pub position: i32,
    /// The fields of its form, in order, as the admin set them.
    pub items: Vec<Item>,
    pub created_at: OffsetDateTime,
    pub version: i64,
}

/// What an admin sets on a request type.
#[derive(Debug, Clone, Copy)]
pub struct RequestTypeFields<'a> {
    pub issue_type_id: Uuid,
    pub name_translations: &'a Labels,
    pub description_translations: &'a Labels,
    pub icon: &'a str,
    pub items: &'a [Item],
}

/// Why a write did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteConflict {
    NotFound,
    VersionMismatch,
    /// The portal has [`MAX_REQUEST_TYPES`] already.
    TooMany,
    /// The issue type is not one of the published configuration of the
    /// portal's project, or is a sub-task or milestone type.
    IssueTypeNotAllowed,
}

pub type WriteResult<T> = Result<Result<T, WriteConflict>, sqlx::Error>;

/// A field of a form as stored in `request_type.fields`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredItem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    builtin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    field_id: Option<Uuid>,
    #[serde(default)]
    label: Labels,
    #[serde(default)]
    help: Labels,
    #[serde(default)]
    required: bool,
}

fn stored(items: &[Item]) -> Vec<StoredItem> {
    items
        .iter()
        .map(|item| {
            let (builtin, field_id) = match item.field {
                FieldRef::Builtin(b) => (Some(b.as_str().to_owned()), None),
                FieldRef::Custom(id) => (None, Some(Uuid::from_u128(id))),
            };
            StoredItem {
                builtin,
                field_id,
                label: trimmed(&item.label),
                help: trimmed(&item.help),
                required: item.required,
            }
        })
        .collect()
}

fn items_of(stored: Vec<StoredItem>) -> Vec<Item> {
    stored
        .into_iter()
        .filter_map(|s| {
            let field = match (s.builtin.as_deref().and_then(Builtin::parse), s.field_id) {
                (Some(b), _) => FieldRef::Builtin(b),
                (None, Some(id)) => FieldRef::Custom(id.as_u128()),
                (None, None) => return None,
            };
            Some(Item {
                field,
                label: s.label,
                help: s.help,
                required: s.required,
            })
        })
        .collect()
}

/// Labels without blank translations, trimmed.
pub fn trimmed(labels: &Labels) -> Labels {
    labels
        .iter()
        .map(|(locale, text)| (locale.clone(), text.trim().to_owned()))
        .filter(|(_, text)| !text.is_empty())
        .collect()
}

struct Row {
    id: Uuid,
    portal_id: Uuid,
    issue_type_id: Uuid,
    name: Json<Labels>,
    description: Json<Labels>,
    icon: String,
    position: i32,
    fields: Json<Vec<StoredItem>>,
    created_at: OffsetDateTime,
    version: i64,
}

impl From<Row> for RequestType {
    fn from(row: Row) -> Self {
        Self {
            id: row.id,
            portal_id: row.portal_id,
            issue_type_id: row.issue_type_id,
            name_translations: row.name.0,
            description_translations: row.description.0,
            icon: row.icon,
            position: row.position,
            items: items_of(row.fields.0),
            created_at: row.created_at,
            version: row.version,
        }
    }
}

/// The request types of the portal `portal_id`, in their order.
pub async fn list(conn: &mut PgConnection, portal_id: Uuid) -> Result<Vec<RequestType>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        r#"
        SELECT id, portal_id, issue_type_id, name AS "name: Json<Labels>",
               description AS "description: Json<Labels>", icon, position,
               fields AS "fields: Json<Vec<StoredItem>>", created_at, version
        FROM request_type
        WHERE portal_id = $1
        ORDER BY position, id
        "#,
        portal_id
    )
    .fetch_all(conn)
    .await
    .map(|rows| rows.into_iter().map(RequestType::from).collect())
}

/// The request type `id` of the portal `portal_id`.
pub async fn find(
    conn: &mut PgConnection,
    portal_id: Uuid,
    id: Uuid,
) -> Result<Option<RequestType>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        r#"
        SELECT id, portal_id, issue_type_id, name AS "name: Json<Labels>",
               description AS "description: Json<Labels>", icon, position,
               fields AS "fields: Json<Vec<StoredItem>>", created_at, version
        FROM request_type
        WHERE portal_id = $1 AND id = $2
        "#,
        portal_id,
        id
    )
    .fetch_optional(conn)
    .await
    .map(|row| row.map(RequestType::from))
}

/// Locks the portal `portal_id` until the end of the transaction, so that
/// its project cannot change while a request type is written; whether it
/// exists.
async fn lock_portal(conn: &mut PgConnection, portal_id: Uuid) -> Result<bool, sqlx::Error> {
    Ok(
        sqlx::query_scalar!("SELECT id FROM portal WHERE id = $1 FOR UPDATE", portal_id)
            .fetch_optional(conn)
            .await?
            .is_some(),
    )
}

/// Adds the request type `id` at the end of the portal `portal_id`.
pub async fn insert(
    conn: &mut PgConnection,
    portal_id: Uuid,
    id: Uuid,
    fields: &RequestTypeFields<'_>,
    created_by: Uuid,
) -> WriteResult<RequestType> {
    if !lock_portal(conn, portal_id).await? {
        return Ok(Err(WriteConflict::NotFound));
    }
    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM request_type WHERE portal_id = $1"#,
        portal_id
    )
    .fetch_one(&mut *conn)
    .await?;
    if usize::try_from(count).unwrap_or(usize::MAX) >= MAX_REQUEST_TYPES {
        return Ok(Err(WriteConflict::TooMany));
    }
    let inserted = sqlx::query!(
        r#"
        INSERT INTO request_type
            (id, tenant_id, portal_id, issue_type_id, name, description, icon, position, fields, created_by)
        SELECT $1, app_current_tenant(), $2, $3, $4, $5, $6,
               coalesce((SELECT max(position) + 1 FROM request_type WHERE portal_id = $2), 0), $7, $8
        "#,
        id,
        portal_id,
        fields.issue_type_id,
        Json(trimmed(fields.name_translations)) as _,
        Json(trimmed(fields.description_translations)) as _,
        fields.icon,
        Json(stored(fields.items)) as _,
        created_by
    )
    .execute(&mut *conn)
    .await;
    if let Err(conflict) = conflicts(inserted)? {
        return Ok(Err(conflict));
    }
    Ok(find(conn, portal_id, id).await?.ok_or(WriteConflict::NotFound))
}

/// Replaces the request type `id` of the portal `portal_id`, if its version
/// is one of `expected_versions` (`None`: any). Its place stays.
pub async fn update(
    conn: &mut PgConnection,
    portal_id: Uuid,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    fields: &RequestTypeFields<'_>,
) -> WriteResult<RequestType> {
    if !lock_portal(conn, portal_id).await? {
        return Ok(Err(WriteConflict::NotFound));
    }
    let Some(current) = lock(conn, portal_id, id).await? else {
        return Ok(Err(WriteConflict::NotFound));
    };
    if expected_versions.is_some_and(|versions| !versions.contains(&current)) {
        return Ok(Err(WriteConflict::VersionMismatch));
    }
    let updated = sqlx::query!(
        r#"
        UPDATE request_type
        SET issue_type_id = $3, name = $4, description = $5, icon = $6, fields = $7, version = version + 1
        WHERE portal_id = $1 AND id = $2
        "#,
        portal_id,
        id,
        fields.issue_type_id,
        Json(trimmed(fields.name_translations)) as _,
        Json(trimmed(fields.description_translations)) as _,
        fields.icon,
        Json(stored(fields.items)) as _
    )
    .execute(&mut *conn)
    .await;
    if let Err(conflict) = conflicts(updated)? {
        return Ok(Err(conflict));
    }
    Ok(find(conn, portal_id, id).await?.ok_or(WriteConflict::NotFound))
}

/// Deletes the request type `id` of the portal `portal_id`, if its version
/// is one of `expected_versions`. The tickets it created stay.
pub async fn delete(
    conn: &mut PgConnection,
    portal_id: Uuid,
    id: Uuid,
    expected_versions: Option<&[i64]>,
) -> WriteResult<()> {
    let Some(current) = lock(conn, portal_id, id).await? else {
        return Ok(Err(WriteConflict::NotFound));
    };
    if expected_versions.is_some_and(|versions| !versions.contains(&current)) {
        return Ok(Err(WriteConflict::VersionMismatch));
    }
    sqlx::query!(
        "DELETE FROM request_type WHERE portal_id = $1 AND id = $2",
        portal_id,
        id
    )
    .execute(conn)
    .await?;
    Ok(Ok(()))
}

/// Puts the request types of the portal `portal_id` in the order of `ids`
/// (each of them once). Those that move get a new version.
pub async fn reorder(conn: &mut PgConnection, portal_id: Uuid, ids: &[Uuid]) -> Result<(), sqlx::Error> {
    sqlx::query!(
        r#"
        UPDATE request_type r SET position = o.position - 1, version = r.version + 1
        FROM unnest($2::uuid[]) WITH ORDINALITY AS o (id, position)
        WHERE r.portal_id = $1 AND r.id = o.id AND r.position <> o.position - 1
        "#,
        portal_id,
        ids
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// The version of the request type `id`, locked until the end of the
/// transaction.
async fn lock(conn: &mut PgConnection, portal_id: Uuid, id: Uuid) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar!(
        "SELECT version FROM request_type WHERE portal_id = $1 AND id = $2 FOR UPDATE",
        portal_id,
        id
    )
    .fetch_optional(conn)
    .await
}

fn conflicts<T>(result: Result<T, sqlx::Error>) -> WriteResult<T> {
    match result {
        Ok(value) => Ok(Ok(value)),
        Err(sqlx::Error::Database(err)) if err.message() == "request_type.issue_type_not_allowed" => {
            Ok(Err(WriteConflict::IssueTypeNotAllowed))
        }
        Err(err) => Err(err),
    }
}

/// The public labels the portal `portal_id` sets, by status item id.
pub async fn status_labels(
    conn: &mut PgConnection,
    portal_id: Uuid,
) -> Result<BTreeMap<Uuid, Labels>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"SELECT status_id, label AS "label: Json<Labels>" FROM portal_status_label WHERE portal_id = $1"#,
        portal_id
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.status_id, r.label.0)).collect())
}

/// Replaces the public labels of the portal `portal_id`: those of `labels`
/// with a text are kept, every other one goes. Whether the portal exists.
pub async fn set_status_labels(
    conn: &mut PgConnection,
    portal_id: Uuid,
    labels: &[(Uuid, Labels)],
) -> Result<bool, sqlx::Error> {
    if !lock_portal(conn, portal_id).await? {
        return Ok(false);
    }
    sqlx::query!("DELETE FROM portal_status_label WHERE portal_id = $1", portal_id)
        .execute(&mut *conn)
        .await?;
    for (status, label) in labels {
        let label = trimmed(label);
        if label.is_empty() {
            continue;
        }
        sqlx::query!(
            r#"
            INSERT INTO portal_status_label (id, tenant_id, portal_id, status_id, label)
            VALUES ($1, app_current_tenant(), $2, $3, $4)
            "#,
            crate::id::new_id(),
            portal_id,
            status,
            Json(label) as _
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_survive_storage() {
        let items = vec![
            Item {
                field: FieldRef::Builtin(Builtin::Summary),
                label: [
                    ("en".to_owned(), " Subject ".to_owned()),
                    ("fr".to_owned(), " ".to_owned()),
                ]
                .into(),
                help: Labels::new(),
                required: true,
            },
            Item {
                field: FieldRef::Custom(42),
                label: Labels::new(),
                help: [("fr".to_owned(), "Aide".to_owned())].into(),
                required: false,
            },
        ];
        let json = serde_json::to_value(stored(&items)).expect("serializes");
        assert_eq!(
            json,
            serde_json::json!([
                {"builtin": "summary", "label": {"en": "Subject"}, "help": {}, "required": true},
                {"fieldId": Uuid::from_u128(42), "label": {}, "help": {"fr": "Aide"}, "required": false},
            ])
        );
        let back: Vec<StoredItem> = serde_json::from_value(json).expect("deserializes");
        let mut expected = items;
        expected[0].label = [("en".to_owned(), "Subject".to_owned())].into();
        assert_eq!(items_of(back), expected);
    }

    #[test]
    fn unknown_stored_items_are_skipped() {
        let back: Vec<StoredItem> =
            serde_json::from_value(serde_json::json!([{"builtin": "assignee"}, {"required": true}]))
                .expect("parses");
        assert!(items_of(back).is_empty());
    }
}
