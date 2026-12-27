//! Custom themes (rules: `domain::themes`): the organization's (`theme`),
//! the signed-in account's own (`account_theme`), the organization's default
//! (`theme_default`) and what each member chose (`theme_choice`).
//!
//! `account_theme` is keyed by row-level security on the signed-in account:
//! the transaction must have it set (`app.account_id`).

use domain::themes::{
    ChoiceKind, Corners, DefaultKind, MAX_PER_ACCOUNT, MAX_PER_TENANT, Mode, Palette, Palettes, ThemeInput,
};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use sqlx::types::Json;
use uuid::Uuid;

use crate::id::new_id;

const NAME_UNIQUE: [&str; 2] = ["theme_tenant_name_idx", "account_theme_name_idx"];

/// A theme, of an organization or of an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    pub id: Uuid,
    pub definition: ThemeInput,
    pub version: i64,
}

/// Why a theme is not written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteConflict {
    NotFound,
    VersionMismatch,
    NameTaken,
    /// As many themes as allowed already.
    LimitReached,
}

pub type WriteResult<T> = Result<Result<T, WriteConflict>, sqlx::Error>;

/// A palette as stored (`colors`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredPalette {
    background: String,
    panel: String,
    navigation: String,
    text: String,
    muted_text: String,
    outline: String,
    primary: String,
    on_primary: String,
    highlight: String,
    on_highlight: String,
    selection: String,
    on_selection: String,
    accent: String,
    on_accent: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredPalettes {
    light: StoredPalette,
    dark: StoredPalette,
}

impl From<&Palette> for StoredPalette {
    fn from(p: &Palette) -> Self {
        let p = p.clone();
        Self {
            background: p.background,
            panel: p.panel,
            navigation: p.navigation,
            text: p.text,
            muted_text: p.muted_text,
            outline: p.outline,
            primary: p.primary,
            on_primary: p.on_primary,
            highlight: p.highlight,
            on_highlight: p.on_highlight,
            selection: p.selection,
            on_selection: p.on_selection,
            accent: p.accent,
            on_accent: p.on_accent,
        }
    }
}

impl From<StoredPalette> for Palette {
    fn from(p: StoredPalette) -> Self {
        Self {
            background: p.background,
            panel: p.panel,
            navigation: p.navigation,
            text: p.text,
            muted_text: p.muted_text,
            outline: p.outline,
            primary: p.primary,
            on_primary: p.on_primary,
            highlight: p.highlight,
            on_highlight: p.on_highlight,
            selection: p.selection,
            on_selection: p.on_selection,
            accent: p.accent,
            on_accent: p.on_accent,
        }
    }
}

fn stored(input: &ThemeInput) -> Option<Json<StoredPalettes>> {
    input.palettes.as_ref().map(|p| {
        Json(StoredPalettes {
            light: (&p.light).into(),
            dark: (&p.dark).into(),
        })
    })
}

struct Row {
    id: Uuid,
    name: String,
    mode: String,
    corners: String,
    primary_color: String,
    accent_color: Option<String>,
    colors: Option<Json<StoredPalettes>>,
    version: i64,
}

impl From<Row> for Theme {
    fn from(row: Row) -> Self {
        Self {
            id: row.id,
            definition: ThemeInput {
                name: row.name,
                // The columns are checked: the fallbacks never serve.
                mode: Mode::parse(&row.mode).unwrap_or(Mode::Simple),
                corners: Corners::parse(&row.corners).unwrap_or(Corners::Round),
                primary_color: row.primary_color,
                accent_color: row.accent_color,
                palettes: row.colors.map(|Json(p)| Palettes {
                    light: p.light.into(),
                    dark: p.dark.into(),
                }),
            },
            version: row.version,
        }
    }
}

/// The themes of the organization, by name.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<Theme>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        r#"
        SELECT id, name, mode, corners, primary_color, accent_color,
               colors AS "colors: Json<StoredPalettes>", version
        FROM theme
        ORDER BY lower(name), id
        "#
    )
    .fetch_all(conn)
    .await
    .map(|rows| rows.into_iter().map(Theme::from).collect())
}

/// Creates a theme of the organization, unless it has [`MAX_PER_TENANT`].
pub async fn insert(conn: &mut PgConnection, input: &ThemeInput) -> WriteResult<Theme> {
    // Two creations at once cannot both take the last place.
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended('theme:' || app_current_tenant()::text, 0)) AS locked"
    )
    .fetch_one(&mut *conn)
    .await?;
    let count = sqlx::query_scalar!(r#"SELECT count(*) AS "count!" FROM theme"#)
        .fetch_one(&mut *conn)
        .await?;
    if count >= MAX_PER_TENANT {
        return Ok(Err(WriteConflict::LimitReached));
    }
    let inserted = sqlx::query_as!(
        Row,
        r#"
        INSERT INTO theme (id, tenant_id, name, mode, corners, primary_color, accent_color, colors)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, $7)
        RETURNING id, name, mode, corners, primary_color, accent_color,
                  colors AS "colors: Json<StoredPalettes>", version
        "#,
        new_id(),
        input.name,
        input.mode.as_str(),
        input.corners.as_str(),
        input.primary_color,
        input.accent_color,
        stored(input) as _
    )
    .fetch_one(conn)
    .await;
    Ok(map_unique_violation(inserted)?.map(Theme::from))
}

/// Replaces the organization's theme `id`, if its version is one of
/// `expected_versions` (`None`: any).
pub async fn update(
    conn: &mut PgConnection,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    input: &ThemeInput,
) -> WriteResult<Theme> {
    let updated = sqlx::query_as!(
        Row,
        r#"
        UPDATE theme
        SET name = $3, mode = $4, corners = $5, primary_color = $6, accent_color = $7, colors = $8,
            version = version + 1
        WHERE id = $1 AND ($2::bigint[] IS NULL OR version = ANY($2))
        RETURNING id, name, mode, corners, primary_color, accent_color,
                  colors AS "colors: Json<StoredPalettes>", version
        "#,
        id,
        expected_versions,
        input.name,
        input.mode.as_str(),
        input.corners.as_str(),
        input.primary_color,
        input.accent_color,
        stored(input) as _
    )
    .fetch_optional(&mut *conn)
    .await;
    match map_unique_violation(updated)? {
        Ok(Some(row)) => Ok(Ok(row.into())),
        Ok(None) => Ok(Err(missing_or_stale(conn, id).await?)),
        Err(conflict) => Ok(Err(conflict)),
    }
}

/// Deletes the organization's theme `id`, if its version is expected: those
/// who chose it go back to the default, and the default to the standard
/// theme if it was this one.
pub async fn delete(conn: &mut PgConnection, id: Uuid, expected_versions: Option<&[i64]>) -> WriteResult<()> {
    let deleted = sqlx::query!(
        "DELETE FROM theme WHERE id = $1 AND ($2::bigint[] IS NULL OR version = ANY($2))",
        id,
        expected_versions
    )
    .execute(&mut *conn)
    .await?;
    if deleted.rows_affected() == 1 {
        Ok(Ok(()))
    } else {
        Ok(Err(missing_or_stale(conn, id).await?))
    }
}

async fn missing_or_stale(conn: &mut PgConnection, id: Uuid) -> Result<WriteConflict, sqlx::Error> {
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM theme WHERE id = $1) AS "exists!""#,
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

/// The themes of the account `account_id`, by name.
pub async fn list_of_account(conn: &mut PgConnection, account_id: Uuid) -> Result<Vec<Theme>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        r#"
        SELECT id, name, mode, corners, primary_color, accent_color,
               colors AS "colors: Json<StoredPalettes>", version
        FROM account_theme
        WHERE account_id = $1
        ORDER BY lower(name), id
        "#,
        account_id
    )
    .fetch_all(conn)
    .await
    .map(|rows| rows.into_iter().map(Theme::from).collect())
}

/// Creates a theme of the account, unless it has [`MAX_PER_ACCOUNT`].
pub async fn insert_of_account(
    conn: &mut PgConnection,
    account_id: Uuid,
    input: &ThemeInput,
) -> WriteResult<Theme> {
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended('account_theme:' || $1::uuid::text, 0)) AS locked",
        account_id
    )
    .fetch_one(&mut *conn)
    .await?;
    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM account_theme WHERE account_id = $1"#,
        account_id
    )
    .fetch_one(&mut *conn)
    .await?;
    if count >= MAX_PER_ACCOUNT {
        return Ok(Err(WriteConflict::LimitReached));
    }
    let inserted = sqlx::query_as!(
        Row,
        r#"
        INSERT INTO account_theme (id, account_id, name, mode, corners, primary_color, accent_color, colors)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
        RETURNING id, name, mode, corners, primary_color, accent_color,
                  colors AS "colors: Json<StoredPalettes>", version
        "#,
        new_id(),
        account_id,
        input.name,
        input.mode.as_str(),
        input.corners.as_str(),
        input.primary_color,
        input.accent_color,
        stored(input) as _
    )
    .fetch_one(conn)
    .await;
    Ok(map_unique_violation(inserted)?.map(Theme::from))
}

/// Replaces the account's theme `id`, if its version is expected.
pub async fn update_of_account(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    expected_versions: Option<&[i64]>,
    input: &ThemeInput,
) -> WriteResult<Theme> {
    let updated = sqlx::query_as!(
        Row,
        r#"
        UPDATE account_theme
        SET name = $4, mode = $5, corners = $6, primary_color = $7, accent_color = $8, colors = $9,
            version = version + 1
        WHERE account_id = $1 AND id = $2 AND ($3::bigint[] IS NULL OR version = ANY($3))
        RETURNING id, name, mode, corners, primary_color, accent_color,
                  colors AS "colors: Json<StoredPalettes>", version
        "#,
        account_id,
        id,
        expected_versions,
        input.name,
        input.mode.as_str(),
        input.corners.as_str(),
        input.primary_color,
        input.accent_color,
        stored(input) as _
    )
    .fetch_optional(&mut *conn)
    .await;
    match map_unique_violation(updated)? {
        Ok(Some(row)) => Ok(Ok(row.into())),
        Ok(None) => Ok(Err(missing_or_stale_of_account(conn, account_id, id).await?)),
        Err(conflict) => Ok(Err(conflict)),
    }
}

/// Deletes the account's theme `id`, if its version is expected: where the
/// account used it, the organization's default applies again.
pub async fn delete_of_account(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
    expected_versions: Option<&[i64]>,
) -> WriteResult<()> {
    let deleted = sqlx::query!(
        "DELETE FROM account_theme WHERE account_id = $1 AND id = $2 AND ($3::bigint[] IS NULL OR version = ANY($3))",
        account_id,
        id,
        expected_versions
    )
    .execute(&mut *conn)
    .await?;
    if deleted.rows_affected() == 1 {
        Ok(Ok(()))
    } else {
        Ok(Err(missing_or_stale_of_account(conn, account_id, id).await?))
    }
}

async fn missing_or_stale_of_account(
    conn: &mut PgConnection,
    account_id: Uuid,
    id: Uuid,
) -> Result<WriteConflict, sqlx::Error> {
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM account_theme WHERE account_id = $1 AND id = $2) AS "exists!""#,
        account_id,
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

/// The organization's default: the standard theme until one is set.
pub async fn default(conn: &mut PgConnection) -> Result<(DefaultKind, Option<Uuid>), sqlx::Error> {
    let row = sqlx::query!("SELECT kind, theme_id FROM theme_default")
        .fetch_optional(conn)
        .await?;
    Ok(row
        .and_then(|r| Some((DefaultKind::parse(&r.kind)?, r.theme_id)))
        .unwrap_or((DefaultKind::Standard, None)))
}

/// Sets the organization's default; false if it has no theme `theme_id`.
pub async fn set_default(
    conn: &mut PgConnection,
    kind: DefaultKind,
    theme_id: Option<Uuid>,
) -> Result<bool, sqlx::Error> {
    let written = sqlx::query!(
        r#"
        INSERT INTO theme_default (id, tenant_id, kind, theme_id)
        SELECT $1, app_current_tenant(), $2, $3::uuid
        WHERE $3::uuid IS NULL OR EXISTS (SELECT 1 FROM theme WHERE id = $3)
        ON CONFLICT (tenant_id) DO UPDATE
            SET kind = EXCLUDED.kind, theme_id = EXCLUDED.theme_id, version = theme_default.version + 1
        "#,
        new_id(),
        kind.as_str(),
        theme_id
    )
    .execute(conn)
    .await?;
    Ok(written.rows_affected() == 1)
}

/// What the member `account_id` chose in the organization.
pub async fn choice(
    conn: &mut PgConnection,
    account_id: Uuid,
) -> Result<(ChoiceKind, Option<Uuid>), sqlx::Error> {
    let row = sqlx::query!(
        "SELECT kind, COALESCE(theme_id, personal_theme_id) AS theme_id FROM theme_choice WHERE account_id = $1",
        account_id
    )
    .fetch_optional(conn)
    .await?;
    Ok(row
        .and_then(|r| Some((ChoiceKind::parse(&r.kind)?, r.theme_id)))
        .unwrap_or((ChoiceKind::Default, None)))
}

/// Keeps what the member `account_id` chose; false if there is no such theme
/// (of the organization, or of their own).
pub async fn set_choice(
    conn: &mut PgConnection,
    account_id: Uuid,
    kind: ChoiceKind,
    theme_id: Option<Uuid>,
) -> Result<bool, sqlx::Error> {
    if kind == ChoiceKind::Default {
        sqlx::query!("DELETE FROM theme_choice WHERE account_id = $1", account_id)
            .execute(conn)
            .await?;
        return Ok(true);
    }
    let organization = theme_id.filter(|_| kind == ChoiceKind::Organization);
    let personal = theme_id.filter(|_| kind == ChoiceKind::Personal);
    let written = sqlx::query!(
        r#"
        INSERT INTO theme_choice (id, tenant_id, account_id, kind, theme_id, personal_theme_id)
        SELECT $1, app_current_tenant(), $2, $3, $4::uuid, $5::uuid
        WHERE ($4::uuid IS NULL OR EXISTS (SELECT 1 FROM theme WHERE id = $4))
          AND ($5::uuid IS NULL OR EXISTS (SELECT 1 FROM account_theme WHERE account_id = $2 AND id = $5))
        ON CONFLICT (tenant_id, account_id) DO UPDATE
            SET kind = EXCLUDED.kind, theme_id = EXCLUDED.theme_id,
                personal_theme_id = EXCLUDED.personal_theme_id, version = theme_choice.version + 1
        "#,
        new_id(),
        account_id,
        kind.as_str(),
        organization,
        personal
    )
    .execute(conn)
    .await?;
    Ok(written.rows_affected() == 1)
}

fn map_unique_violation<T>(result: Result<T, sqlx::Error>) -> WriteResult<T> {
    match result {
        Ok(value) => Ok(Ok(value)),
        Err(sqlx::Error::Database(err)) if err.constraint().is_some_and(|c| NAME_UNIQUE.contains(&c)) => {
            Ok(Err(WriteConflict::NameTaken))
        }
        Err(err) => Err(err),
    }
}
