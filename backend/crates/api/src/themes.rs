//! Custom themes of the internal application (rules: `domain::themes`).
//!
//! Tenant admins make the organization's themes and pick its default; every
//! member keeps up to 10 of their own, found in all their organizations, and
//! chooses in each organization the theme they see. The interface computes
//! the colors of a simple theme from its main color; those of an advanced
//! one are stored, and refused here when they are not readable.

use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::account::TenantRole;
use domain::themes::{
    ChoiceKind, Corners, DefaultKind, MAX_PER_ACCOUNT, MAX_PER_TENANT, Mode, Palette, Palettes, ThemeInput,
    validate, validate_theme_id,
};
use domain::validation::FieldError;
use infra::themes::{self as repo, Theme, WriteConflict};
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::etag::{etag, require_if_match};
use crate::extract::{ApiJson, ApiPath};
use crate::idempotency::{self, Start};
use crate::me::TAG as ME_TAG;
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::tenant::TenantTx;

/// OpenAPI tag of the organization's themes.
pub const TAG: &str = "themes";

/// `simple`: every color is derived from the main one and the accent;
/// `advanced`: each color is chosen.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ThemeKind {
    Simple,
    Advanced,
}

/// The corners of components.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ThemeCorners {
    Round,
    Sharp,
}

/// The colors of one mode of an advanced theme, `#rrggbb`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ThemePalette, example = json!(example_light()))]
pub struct PaletteBody {
    /// Behind the page and its cards.
    background: String,
    /// Menus, dialogs, table headers, board columns.
    panel: String,
    /// The navigation drawer.
    navigation: String,
    text: String,
    muted_text: String,
    /// Around fields and outlined buttons.
    outline: String,
    /// Buttons, links, focus.
    primary: String,
    on_primary: String,
    /// Labels and bars in the main color, softened.
    highlight: String,
    on_highlight: String,
    /// What is selected, the current page in the navigation.
    selection: String,
    on_selection: String,
    /// Badges and labels set apart from the main color.
    accent: String,
    on_accent: String,
}

/// The colors of an advanced theme, in both modes.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = ThemePalettes)]
pub struct PalettesBody {
    light: PaletteBody,
    dark: PaletteBody,
}

/// A theme to create, or its new state.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ThemeFields, example = json!({
    "name": "Forest",
    "mode": "simple",
    "corners": "round",
    "primaryColor": "#2e7d32",
    "accentColor": "#ff8f00"
}))]
pub struct ThemeBody {
    /// 60 characters at most, unique whatever the case: in the organization,
    /// or among one's own themes.
    name: String,
    mode: ThemeKind,
    corners: ThemeCorners,
    /// `#rrggbb`. In an advanced theme, the colors not chosen (charts,
    /// workload levels) are derived from it.
    primary_color: String,
    /// `#rrggbb`; derived from the main color when `null`.
    #[serde(default)]
    accent_color: Option<String>,
    /// Required in advanced mode, refused in simple mode. The text needs a
    /// contrast of 4.5:1 with what is behind it, the outline 3:1.
    #[serde(default)]
    colors: Option<PalettesBody>,
}

/// A theme.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = Theme)]
pub struct ThemeView {
    id: Uuid,
    #[schema(example = "Forest")]
    name: String,
    mode: ThemeKind,
    corners: ThemeCorners,
    #[schema(example = "#2e7d32")]
    primary_color: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(example = "#ff8f00")]
    accent_color: Option<String>,
    /// Advanced themes only.
    #[serde(skip_serializing_if = "Option::is_none")]
    colors: Option<PalettesBody>,
    #[schema(example = 1)]
    version: i64,
}

/// What an organization shows to those who chose nothing.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ThemeDefaultKind {
    Standard,
    Sharp,
    Organization,
}

/// The organization's default theme.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ThemeDefault, example = json!({"kind": "sharp"}))]
pub struct DefaultBody {
    kind: ThemeDefaultKind,
    /// The organization's theme, when `kind` is `organization`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    theme_id: Option<Uuid>,
}

/// What a member chose: the organization's default, one of the product's
/// themes, one of the organization's or one of their own.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoiceKind {
    Default,
    Standard,
    Sharp,
    Organization,
    Personal,
}

/// The theme the signed-in member chose in the current organization.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ThemeChoice, example = json!({"kind": "default"}))]
pub struct ChoiceBody {
    kind: ThemeChoiceKind,
    /// The theme, when `kind` is `organization` or `personal`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    theme_id: Option<Uuid>,
}

/// The themes of the organization.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThemeList {
    /// By name.
    items: Vec<ThemeView>,
    default: DefaultBody,
    /// Most themes the organization may have.
    #[schema(example = 50)]
    limit: i64,
    /// The signed-in member makes themes and picks the default.
    can_manage: bool,
}

/// The signed-in account's own themes, and its choice.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyThemes {
    /// By name.
    items: Vec<ThemeView>,
    choice: ChoiceBody,
    /// Most themes an account may keep.
    #[schema(example = 10)]
    limit: i64,
}

fn example_light() -> serde_json::Value {
    serde_json::json!({
        "background": "#f9f9ff", "panel": "#ededf4", "navigation": "#f3f3fa",
        "text": "#191c20", "mutedText": "#44474e", "outline": "#74777f",
        "primary": "#415f91", "onPrimary": "#ffffff",
        "highlight": "#d6e3ff", "onHighlight": "#284777",
        "selection": "#dae2f9", "onSelection": "#3e4759",
        "accent": "#fad8fd", "onAccent": "#573e5c"
    })
}

impl From<&PaletteBody> for Palette {
    fn from(body: &PaletteBody) -> Self {
        let p = body.clone();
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

impl From<Palette> for PaletteBody {
    fn from(p: Palette) -> Self {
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

impl ThemeBody {
    fn checked(&self) -> Result<ThemeInput, Problem> {
        validate(&ThemeInput {
            name: self.name.clone(),
            mode: match self.mode {
                ThemeKind::Simple => Mode::Simple,
                ThemeKind::Advanced => Mode::Advanced,
            },
            corners: match self.corners {
                ThemeCorners::Round => Corners::Round,
                ThemeCorners::Sharp => Corners::Sharp,
            },
            primary_color: self.primary_color.clone(),
            accent_color: self.accent_color.clone(),
            palettes: self.colors.as_ref().map(|c| Palettes {
                light: (&c.light).into(),
                dark: (&c.dark).into(),
            }),
        })
        .map_err(Problem::validation)
    }
}

impl From<Theme> for ThemeView {
    fn from(theme: Theme) -> Self {
        let definition = theme.definition;
        Self {
            id: theme.id,
            name: definition.name,
            mode: match definition.mode {
                Mode::Simple => ThemeKind::Simple,
                Mode::Advanced => ThemeKind::Advanced,
            },
            corners: match definition.corners {
                Corners::Round => ThemeCorners::Round,
                Corners::Sharp => ThemeCorners::Sharp,
            },
            primary_color: definition.primary_color,
            accent_color: definition.accent_color,
            colors: definition.palettes.map(|p| PalettesBody {
                light: p.light.into(),
                dark: p.dark.into(),
            }),
            version: theme.version,
        }
    }
}

impl ThemeDefaultKind {
    const fn rule(self) -> DefaultKind {
        match self {
            Self::Standard => DefaultKind::Standard,
            Self::Sharp => DefaultKind::Sharp,
            Self::Organization => DefaultKind::Organization,
        }
    }
}

impl From<(DefaultKind, Option<Uuid>)> for DefaultBody {
    fn from((kind, theme_id): (DefaultKind, Option<Uuid>)) -> Self {
        Self {
            kind: match kind {
                DefaultKind::Standard => ThemeDefaultKind::Standard,
                DefaultKind::Sharp => ThemeDefaultKind::Sharp,
                DefaultKind::Organization => ThemeDefaultKind::Organization,
            },
            theme_id,
        }
    }
}

impl ThemeChoiceKind {
    const fn rule(self) -> ChoiceKind {
        match self {
            Self::Default => ChoiceKind::Default,
            Self::Standard => ChoiceKind::Standard,
            Self::Sharp => ChoiceKind::Sharp,
            Self::Organization => ChoiceKind::Organization,
            Self::Personal => ChoiceKind::Personal,
        }
    }
}

impl From<(ChoiceKind, Option<Uuid>)> for ChoiceBody {
    fn from((kind, theme_id): (ChoiceKind, Option<Uuid>)) -> Self {
        Self {
            kind: match kind {
                ChoiceKind::Default => ThemeChoiceKind::Default,
                ChoiceKind::Standard => ThemeChoiceKind::Standard,
                ChoiceKind::Sharp => ThemeChoiceKind::Sharp,
                ChoiceKind::Organization => ThemeChoiceKind::Organization,
                ChoiceKind::Personal => ThemeChoiceKind::Personal,
            },
            theme_id,
        }
    }
}

fn is_admin(tx: &TenantTx) -> bool {
    tx.member().tenant_role == TenantRole::TenantAdmin
}

/// 403 unless the signed-in member is a tenant admin.
fn require_admin(tx: &TenantTx) -> Result<(), Problem> {
    if is_admin(tx) {
        Ok(())
    } else {
        Err(Problem::new(ErrorCode::Forbidden).with_detail("tenant admins only"))
    }
}

fn conflict_problem(conflict: WriteConflict) -> Problem {
    match conflict {
        WriteConflict::NotFound => Problem::new(ErrorCode::NotFound),
        WriteConflict::VersionMismatch => Problem::new(ErrorCode::PreconditionFailed),
        WriteConflict::NameTaken => {
            Problem::new(ErrorCode::ThemeNameTaken).with_errors(vec![FieldError::new("name", "taken")])
        }
        WriteConflict::LimitReached => Problem::new(ErrorCode::ThemeLimitReached),
    }
}

fn no_such_theme() -> Problem {
    Problem::validation(vec![FieldError::new("themeId", "not_found")])
}

fn with_etag(view: ThemeView) -> Response {
    let version = view.version;
    let mut response = ApiJson(view).into_response();
    response
        .headers_mut()
        .insert(axum::http::header::ETAG, etag(version));
    response
}

/// `GET /api/v1/themes`.
#[utoipa::path(
    get,
    path = "/themes",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "listThemes",
    summary = "List the themes of the organization",
    description = "Any internal member. Every theme, by name (50 at most, no pages), and the default: \
                   what those who chose no theme see.",
    responses(
        (status = 200, description = "The themes", body = ThemeList),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list(mut tx: TenantTx) -> Result<ApiJson<ThemeList>, Problem> {
    let items = repo::list(&mut tx)
        .await?
        .into_iter()
        .map(ThemeView::from)
        .collect();
    let default = repo::default(&mut tx).await?.into();
    let can_manage = is_admin(&tx);
    tx.commit().await?;
    Ok(ApiJson(ThemeList {
        items,
        default,
        limit: MAX_PER_TENANT,
        can_manage,
    }))
}

/// `POST /api/v1/themes`: idempotent with `Idempotency-Key`.
#[utoipa::path(
    post,
    path = "/themes",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "createTheme",
    summary = "Create a theme of the organization",
    description = "Tenant admins. Every member may then choose it.",
    params(
        ("Idempotency-Key" = Option<String>, Header, description = "Unique key of this creation, 1 to 255 visible ASCII characters"),
    ),
    request_body = ThemeBody,
    responses(
        (status = 201, description = "Created", body = ThemeView, headers(
            ("ETag" = String, description = "Version of the theme"),
        )),
        (status = 400, description = "`validation_failed` (`name`: `required`, `too_long`; colors: `format`; \
                                      `colors`: `required`, `not_allowed`; `colors.<light|dark>.<color>`: \
                                      `low_contrast`, and for the background, panels and navigation `too_dark` \
                                      or `too_light`)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin; or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`theme.name_taken`, `theme.limit_reached`, or `idempotency_key.in_flight`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 422, description = "`Idempotency-Key` already used for another request", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiJson(body): ApiJson<ThemeBody>,
) -> Result<Response, Problem> {
    require_admin(&tx)?;
    let key = match idempotency::start(&mut tx, &headers, "POST /api/v1/themes", &body).await? {
        Start::Proceed(key) => key,
        Start::Replay(response) => return Ok(response),
    };
    let theme = repo::insert(&mut tx, &body.checked()?)
        .await?
        .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %tx.account_id(), theme = %theme.id, "theme created");
    let version = theme.version;
    let view = ThemeView::from(theme);
    let response = idempotency::created_as(&mut tx, key.as_deref(), &view, None, Some(version)).await?;
    tx.commit().await?;
    Ok(response)
}

/// `PUT /api/v1/themes/{id}`: requires `If-Match`.
#[utoipa::path(
    put,
    path = "/themes/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "updateTheme",
    summary = "Change a theme of the organization",
    description = "Tenant admins. Those who use it see the change when they next open the application.",
    params(
        ("id" = Uuid, Path, description = "Id of the theme"),
        ("If-Match" = String, Header, description = "ETag of the version being replaced, or `*`"),
    ),
    request_body = ThemeBody,
    responses(
        (status = 200, description = "The theme", body = ThemeView, headers(
            ("ETag" = String, description = "New version of the theme"),
        )),
        (status = 400, description = "`validation_failed`, as on creation", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin; or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such theme in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`theme.name_taken`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The theme changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn update(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<ThemeBody>,
) -> Result<Response, Problem> {
    require_admin(&tx)?;
    let if_match = require_if_match(&headers)?;
    let theme = repo::update(&mut tx, id, if_match.versions(), &body.checked()?)
        .await?
        .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %tx.account_id(), theme = %id, "theme changed");
    tx.commit().await?;
    Ok(with_etag(theme.into()))
}

/// `DELETE /api/v1/themes/{id}`: requires `If-Match`.
#[utoipa::path(
    delete,
    path = "/themes/{id}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "deleteTheme",
    summary = "Delete a theme of the organization",
    description = "Tenant admins. Those who chose it see the default again; if it was the default, that \
                   is the standard theme.",
    params(
        ("id" = Uuid, Path, description = "Id of the theme"),
        ("If-Match" = String, Header, description = "ETag of the theme, or `*`"),
    ),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin; or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such theme in this tenant", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The theme changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn delete(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<StatusCode, Problem> {
    require_admin(&tx)?;
    let if_match = require_if_match(&headers)?;
    repo::delete(&mut tx, id, if_match.versions())
        .await?
        .map_err(conflict_problem)?;
    tracing::info!(target: "audit", actor = %tx.account_id(), theme = %id, "theme deleted");
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /api/v1/theme-default`.
#[utoipa::path(
    put,
    path = "/theme-default",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "setDefaultTheme",
    summary = "Set the default theme of the organization",
    description = "Tenant admins. Applies to the members who chose no theme.",
    request_body = DefaultBody,
    responses(
        (status = 200, description = "The default saved", body = DefaultBody),
        (status = 400, description = "`validation_failed` (`themeId`: `required`, `not_allowed`, `not_found`)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`forbidden`: not a tenant admin; or `csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn set_default(
    mut tx: TenantTx,
    ApiJson(body): ApiJson<DefaultBody>,
) -> Result<ApiJson<DefaultBody>, Problem> {
    require_admin(&tx)?;
    let kind = body.kind.rule();
    validate_theme_id(kind == DefaultKind::Organization, body.theme_id.is_some())
        .map_err(Problem::validation)?;
    if !repo::set_default(&mut tx, kind, body.theme_id).await? {
        return Err(no_such_theme());
    }
    tracing::info!(target: "audit", actor = %tx.account_id(), kind = kind.as_str(), theme = ?body.theme_id, "default theme set");
    tx.commit().await?;
    Ok(ApiJson(body))
}

/// `GET /api/v1/me/themes`.
#[utoipa::path(
    get,
    path = "/me/themes",
    tag = ME_TAG,
    security(("session" = [])),
    operation_id = "listMyThemes",
    summary = "List the signed-in account's own themes",
    description = "By name, 10 at most, the same in every organization of the account; with the theme \
                   chosen in the current organization.",
    responses(
        (status = 200, description = "The themes and the choice", body = MyThemes),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list_mine(mut tx: TenantTx) -> Result<ApiJson<MyThemes>, Problem> {
    let account = tx.person()?;
    let items = repo::list_of_account(&mut tx, account)
        .await?
        .into_iter()
        .map(ThemeView::from)
        .collect();
    let choice = repo::choice(&mut tx, account).await?.into();
    tx.commit().await?;
    Ok(ApiJson(MyThemes {
        items,
        choice,
        limit: MAX_PER_ACCOUNT,
    }))
}

/// `POST /api/v1/me/themes`: idempotent with `Idempotency-Key`.
#[utoipa::path(
    post,
    path = "/me/themes",
    tag = ME_TAG,
    security(("session" = [])),
    operation_id = "createMyTheme",
    summary = "Create a theme of one's own",
    description = "Seen and used by the signed-in account only, in all its organizations.",
    params(
        ("Idempotency-Key" = Option<String>, Header, description = "Unique key of this creation, 1 to 255 visible ASCII characters"),
    ),
    request_body = ThemeBody,
    responses(
        (status = 201, description = "Created", body = ThemeView, headers(
            ("ETag" = String, description = "Version of the theme"),
        )),
        (status = 400, description = "`validation_failed`, as for a theme of the organization", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`theme.name_taken`, `theme.limit_reached`, or `idempotency_key.in_flight`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 422, description = "`Idempotency-Key` already used for another request", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn create_mine(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiJson(body): ApiJson<ThemeBody>,
) -> Result<Response, Problem> {
    let account = tx.person()?;
    let key = match idempotency::start(&mut tx, &headers, "POST /api/v1/me/themes", &body).await? {
        Start::Proceed(key) => key,
        Start::Replay(response) => return Ok(response),
    };
    let theme = repo::insert_of_account(&mut tx, account, &body.checked()?)
        .await?
        .map_err(conflict_problem)?;
    let version = theme.version;
    let view = ThemeView::from(theme);
    let response = idempotency::created_as(&mut tx, key.as_deref(), &view, None, Some(version)).await?;
    tx.commit().await?;
    Ok(response)
}

/// `PUT /api/v1/me/themes/{id}`: requires `If-Match`.
#[utoipa::path(
    put,
    path = "/me/themes/{id}",
    tag = ME_TAG,
    security(("session" = [])),
    operation_id = "updateMyTheme",
    summary = "Change a theme of one's own",
    params(
        ("id" = Uuid, Path, description = "Id of the theme"),
        ("If-Match" = String, Header, description = "ETag of the version being replaced, or `*`"),
    ),
    request_body = ThemeBody,
    responses(
        (status = 200, description = "The theme", body = ThemeView, headers(
            ("ETag" = String, description = "New version of the theme"),
        )),
        (status = 400, description = "`validation_failed`, as for a theme of the organization", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "The account has no such theme", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`theme.name_taken`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The theme changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn update_mine(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<ThemeBody>,
) -> Result<Response, Problem> {
    let account = tx.person()?;
    let if_match = require_if_match(&headers)?;
    let theme = repo::update_of_account(&mut tx, account, id, if_match.versions(), &body.checked()?)
        .await?
        .map_err(conflict_problem)?;
    tx.commit().await?;
    Ok(with_etag(theme.into()))
}

/// `DELETE /api/v1/me/themes/{id}`: requires `If-Match`.
#[utoipa::path(
    delete,
    path = "/me/themes/{id}",
    tag = ME_TAG,
    security(("session" = [])),
    operation_id = "deleteMyTheme",
    summary = "Delete a theme of one's own",
    description = "Where the account used it, it sees the organization's default again.",
    params(
        ("id" = Uuid, Path, description = "Id of the theme"),
        ("If-Match" = String, Header, description = "ETag of the theme, or `*`"),
    ),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "The account has no such theme", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 412, description = "The theme changed since this ETag", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 428, description = "`If-Match` is missing", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn delete_mine(
    mut tx: TenantTx,
    headers: HeaderMap,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<StatusCode, Problem> {
    let account = tx.person()?;
    let if_match = require_if_match(&headers)?;
    repo::delete_of_account(&mut tx, account, id, if_match.versions())
        .await?
        .map_err(conflict_problem)?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /api/v1/me/theme-choice`.
#[utoipa::path(
    put,
    path = "/me/theme-choice",
    tag = ME_TAG,
    security(("session" = [])),
    operation_id = "chooseMyTheme",
    summary = "Choose the theme seen in the current organization",
    description = "`default` follows the organization's default, whatever it becomes. Light or dark is \
                   chosen on each device.",
    request_body = ChoiceBody,
    responses(
        (status = 200, description = "The choice saved", body = ChoiceBody),
        (status = 400, description = "`validation_failed` (`themeId`: `required`, `not_allowed`, `not_found`)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn choose(
    mut tx: TenantTx,
    ApiJson(body): ApiJson<ChoiceBody>,
) -> Result<ApiJson<ChoiceBody>, Problem> {
    let account = tx.person()?;
    let kind = body.kind.rule();
    validate_theme_id(kind.needs_theme(), body.theme_id.is_some()).map_err(Problem::validation)?;
    if !repo::set_choice(&mut tx, account, kind, body.theme_id).await? {
        return Err(no_such_theme());
    }
    tx.commit().await?;
    Ok(ApiJson(body))
}
