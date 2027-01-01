//! Two-step verification of the signed-in member (`/api/v1/account/mfa`),
//! specification §14. The tenant's policy is in `sso.rs`.
//!
//! Enrollment works from a complete session, and from a session at the
//! `mfa_enrollment` stage (the tenant requires two-step verification and
//! the member has none): confirming it then completes the session. A complete
//! session, which may be a browser left open, or come from an organization's
//! identity provider, gives the account's password first.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{AppendHeaders, IntoResponse, Response};
use domain::mfa::{SessionStage, display_backup_code};
use domain::validation::FieldError;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::account::check_current_password;
use crate::auth::{Accept, CodeBody, SessionView, check_code, complete_session};
use crate::extract::ApiJson;
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::tenant::{AppState, StagedTenantTx, TenantTx};

/// OpenAPI tag of these endpoints.
pub const TAG: &str = "account";

/// A session allowed to manage its member's two-step verification: complete,
/// or required to enroll.
fn enrolling_or_complete(tx: &StagedTenantTx) -> Result<(), Problem> {
    match tx.stage() {
        SessionStage::Complete | SessionStage::MfaEnrollment => Ok(()),
        SessionStage::MfaChallenge => Err(Problem::new(ErrorCode::Unauthenticated)),
    }
}

/// Two-step verification of the signed-in member.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MfaStatus)]
pub struct StatusView {
    enabled: bool,
    /// Unused backup codes.
    backup_codes_left: i64,
    /// The tenant requires it: it cannot be disabled.
    required_by_policy: bool,
}

/// `POST /account/mfa/setup` body.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = MfaSetupRequest)]
pub struct SetupBody {
    /// The account's password. Required, unless the session waits for this
    /// enrollment (its sign-in just checked it).
    #[serde(default)]
    current_password: Option<String>,
}

/// What an authenticator app needs.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MfaSetup)]
pub struct SetupView {
    /// `otpauth://totp/…`, as encoded in the QR code.
    otpauth_uri: String,
    /// The secret in base32, to type when the QR code cannot be scanned (its
    /// text alternative).
    #[schema(example = "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP")]
    secret: String,
    /// The QR code, an SVG image drawn by the server.
    qr_code_svg: String,
}

/// Two-step verification just enabled.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MfaEnabled)]
pub struct EnabledView {
    /// Shown once: each one replaces a code from the app once.
    #[schema(example = json!(["abcde-fghjk", "mnpqr-stuvw"]))]
    backup_codes: Vec<String>,
    /// The session, complete now if it was waiting for this enrollment.
    session: SessionView,
}

/// `GET /api/v1/account/mfa`.
#[utoipa::path(
    get,
    path = "/account/mfa",
    tag = TAG,
    security(("session" = [])),
    operation_id = "getMfa",
    summary = "My two-step verification",
    responses(
        (status = 200, description = "Its state", body = StatusView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn status(mut tx: StagedTenantTx) -> Result<ApiJson<StatusView>, Problem> {
    enrolling_or_complete(&tx)?;
    let account = tx.account_id();
    let view = StatusView {
        enabled: infra::mfa::is_enabled(&mut tx, account).await?,
        backup_codes_left: infra::mfa::backup_codes_left(&mut tx, account).await?,
        required_by_policy: infra::auth_policy::get(&mut tx)
            .await?
            .settings
            .local_accounts_require_mfa,
    };
    tx.0.commit().await?;
    Ok(ApiJson(view))
}

/// `POST /api/v1/account/mfa/setup`: a new secret to scan.
#[utoipa::path(
    post,
    path = "/account/mfa/setup",
    tag = TAG,
    security(("session" = [])),
    operation_id = "setUpMfa",
    summary = "Start enabling two-step verification",
    description = "Draws a new secret, shown as a QR code and as text. It is only enabled once \
                   `POST /account/mfa/confirm` receives a code from the app. Starting again \
                   replaces the secret. Needs the account's password, except right after the \
                   sign-in of a member the organization requires to enroll.",
    request_body = Option<SetupBody>,
    responses(
        (status = 200, description = "The secret to add to the authenticator app", body = SetupView),
        (status = 400, description = "`validation_failed`: `currentPassword` `required` or `incorrect`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`mfa.already_enabled`, or `account.no_password`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`: too many incorrect passwords, with `Retry-After`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn setup(
    State(state): State<AppState>,
    mut tx: StagedTenantTx,
    body: Option<ApiJson<SetupBody>>,
) -> Result<ApiJson<SetupView>, Problem> {
    enrolling_or_complete(&tx)?;
    let account = tx.account_id();
    if infra::mfa::is_enabled(&mut tx, account).await? {
        return Err(Problem::new(ErrorCode::MfaAlreadyEnabled));
    }
    if tx.stage() == SessionStage::Complete {
        let Some(hash) = infra::accounts::password_hash(&mut tx, account).await? else {
            return Err(Problem::new(ErrorCode::AccountNoPassword));
        };
        let password = body
            .and_then(|ApiJson(body)| body.current_password)
            .unwrap_or_default();
        if password.is_empty() {
            return Err(Problem::validation(vec![FieldError::new(
                "currentPassword",
                "required",
            )]));
        }
        check_current_password(&state.auth, account, password, hash).await?;
    }
    let email = tx.member().email.clone();
    let secret = infra::mfa::generate_secret();
    let (ciphertext, nonce) = state
        .auth
        .cipher
        .encrypt(account.as_bytes(), &secret)
        .map_err(|e| Problem::internal(&e))?;
    if !infra::mfa::start_enrollment(&mut tx, account, &ciphertext, &nonce).await? {
        return Err(Problem::new(ErrorCode::MfaAlreadyEnabled));
    }
    let enrollment = infra::mfa::enrollment(&secret, &email).map_err(|e| Problem::internal(&e))?;
    tx.0.commit().await?;
    Ok(ApiJson(SetupView {
        otpauth_uri: enrollment.otpauth_uri,
        secret: enrollment.secret_base32,
        qr_code_svg: enrollment.qr_code_svg,
    }))
}

/// `POST /api/v1/account/mfa/confirm`: enable with a first code.
#[utoipa::path(
    post,
    path = "/account/mfa/confirm",
    tag = TAG,
    security(("session" = [])),
    operation_id = "confirmMfa",
    summary = "Enable two-step verification with a first code",
    description = "A code from the app proves it holds the secret. Answers 8 backup codes, shown \
                   this once. The session goes on under a new token (new cookies), complete if it was \
                   waiting for this enrollment.",
    request_body = CodeBody,
    responses(
        (status = 200, description = "Enabled", body = EnabledView),
        (status = 401, description = "`auth.invalid_code`, or `unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`mfa.not_started`, or `mfa.already_enabled`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`, with `Retry-After`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn confirm(
    State(state): State<AppState>,
    mut tx: StagedTenantTx,
    ApiJson(body): ApiJson<CodeBody>,
) -> Result<Response, Problem> {
    enrolling_or_complete(&tx)?;
    let account = tx.account_id();
    match infra::mfa::find(&mut tx, account).await? {
        None => return Err(Problem::new(ErrorCode::MfaNotStarted)),
        Some(stored) if stored.enabled => return Err(Problem::new(ErrorCode::MfaAlreadyEnabled)),
        Some(_) => {}
    }
    let auth = &state.auth;
    let step = check_code(auth, &mut tx, account, &body.code, Accept::Enrolling)
        .await?
        .unwrap_or_default();
    let codes = infra::mfa::generate_backup_codes();
    if !infra::mfa::enable(&mut tx, account, step, &codes).await? {
        return Err(Problem::new(ErrorCode::MfaAlreadyEnabled));
    }
    let member = tx.member().clone();
    let backup_codes = codes.iter().map(|c| display_backup_code(c)).collect();
    tracing::info!(account = %account, "two-step verification enabled");
    // The code proved the second factor: a new token, whatever the stage.
    let (token, session) = complete_session(auth, &tx).await?;
    let session_view = SessionView::load(&mut tx, &member, &session).await?;
    tx.0.commit().await?;
    let body = EnabledView {
        backup_codes,
        session: session_view,
    };
    Ok((
        AppendHeaders(auth.session_cookies(&token, &session)?),
        ApiJson(body),
    )
        .into_response())
}

/// `POST /api/v1/account/mfa/disable`.
#[utoipa::path(
    post,
    path = "/account/mfa/disable",
    tag = TAG,
    security(("session" = [])),
    operation_id = "disableMfa",
    summary = "Disable two-step verification",
    description = "Confirmed by a code from the app or a backup code. Refused when the \
                   organization requires two-step verification.",
    request_body = CodeBody,
    responses(
        (status = 204, description = "Disabled: secret and backup codes deleted"),
        (status = 401, description = "`auth.invalid_code`, or `unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 409, description = "`mfa.required_by_policy`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`, with `Retry-After`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn disable(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiJson(body): ApiJson<CodeBody>,
) -> Result<StatusCode, Problem> {
    if infra::auth_policy::get(&mut tx)
        .await?
        .settings
        .local_accounts_require_mfa
    {
        return Err(Problem::new(ErrorCode::MfaRequiredByPolicy));
    }
    let account = tx.account_id();
    check_code(&state.auth, &mut tx, account, &body.code, Accept::Enabled).await?;
    infra::mfa::disable(&mut tx, account).await?;
    tx.commit().await?;
    tracing::info!(account = %account, "two-step verification disabled");
    Ok(StatusCode::NO_CONTENT)
}
