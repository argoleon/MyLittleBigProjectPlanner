//! Sign-up and sign-in of external accounts on a request portal
//! (specification §11, §14, L13-US04).
//!
//! External members sign in on the portal with their password or a magic
//! link, sign up themselves where the portal allows it (the emailed link
//! proves the address, then they choose a name and a password), and reset a
//! forgotten password there. Their session is an ordinary session of the
//! tenant: [`crate::tenant::TenantTx`] refuses it on every internal route,
//! so it reaches the portal endpoints only. Internal members keep signing
//! in through the application, under the tenant's policy.
//!
//! Requests for emails always answer 202, whether the email has an account
//! or not; tokens travel in request bodies, never in URLs the API logs.

use axum::extract::State;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{AppendHeaders, IntoResponse, Response};
use domain::account::{
    MAX_FAILED_SIGN_INS_PER_EMAIL, MAX_PASSWORD_RESETS_PER_EMAIL, MAX_SIGN_INS_PER_IP,
    PASSWORD_RESET_LIFETIME, SIGN_IN_WINDOW, normalize_email, validate_display_name, validate_password,
};
use domain::portal_accounts::{
    Holder, Joining, MAGIC_LINK_LIFETIME, MAX_EMAILS_PER_ADDRESS, PasswordSignIn, SIGN_UP_LIFETIME,
    gets_portal_link, joining, password_sign_in,
};
use domain::portals::{Access, Visitor, access};
use domain::validation::FieldError;
use infra::accounts::{self, AccountType, Member, NewMember, TenantRole};
use infra::credentials;
use infra::email::{EMAIL_JOB, EmailJob, EmailMessage};
use infra::portal_accounts as repo;
use infra::portals::Portal;
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;

use crate::auth::{Accept, ClientIp, SESSION_COOKIE, check_code, check_password, cookie, still_the_password};
use crate::extract::{AcceptLanguage, ApiJson, ApiPath};
use crate::portals::{TAG, gate};
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::tenant::{AppState, PortalTx, PublicTenantTx};

// --- Shared with the invitations ------------------------------------------------

/// What a portal's sign-in, link or invitation opened.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PortalEntry {
    /// A session of the external account is open (cookies set).
    signed_in: bool,
    /// An internal account: sign in through the organization's sign-in page,
    /// which applies its policy (SSO, two-step verification).
    organization_sign_in: bool,
}

impl PortalEntry {
    pub(crate) const fn of(joining: Joining) -> Self {
        Self {
            signed_in: joining.signs_in(),
            organization_sign_in: matches!(joining, Joining::OrganizationSignIn),
        }
    }
}

/// An emailed link (invitation or sign-up), as its recipient sees it before
/// using it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PortalLinkPreview {
    #[schema(example = "p.durand@client.example")]
    email: String,
    #[schema(example = "IT support")]
    portal_name: String,
    /// Who sent the invitation, if their account still exists; `null` for a sign-up.
    #[schema(required = true, example = "Lucas Bernard")]
    invited_by: Option<String>,
    /// No account has this email: using the link asks for a name and a password.
    new_account: bool,
    /// An internal account: it signs in through the organization afterwards.
    organization_sign_in: bool,
    #[serde(with = "time::serde::rfc3339")]
    expires_at: OffsetDateTime,
}

impl PortalLinkPreview {
    pub(crate) fn new(
        email: String,
        portal: &Portal,
        invited_by: Option<String>,
        joining: Joining,
        expires_at: OffsetDateTime,
    ) -> Self {
        Self {
            email,
            portal_name: portal.name.clone(),
            invited_by,
            new_account: joining.needs_credentials(),
            organization_sign_in: matches!(joining, Joining::OrganizationSignIn),
            expires_at,
        }
    }
}

/// The token of an emailed link.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PortalTokenBody {
    /// The `token` parameter of the link.
    pub(crate) token: String,
}

/// Using an invitation or a sign-up link.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(example = json!({"token": "…", "displayName": "Paul Durand", "password": "a long passphrase"}))]
pub struct PortalJoinBody {
    pub(crate) token: String,
    /// For a new account only: required then.
    pub(crate) display_name: Option<String>,
    /// For a new account only: required then, 12 to 128 characters.
    #[schema(format = Password)]
    pub(crate) password: Option<String>,
}

/// 429 after too many requests of `scope` from `ip`.
pub(crate) async fn limit_ip(state: &AppState, scope: &str, ip: &str) -> Result<(), Problem> {
    let key = format!("{scope}:ip:{ip}");
    if state.auth.limits.hit(&key, SIGN_IN_WINDOW).await? > MAX_SIGN_INS_PER_IP {
        return Err(state.auth.too_many(&key).await);
    }
    Ok(())
}

/// Whether one more email to `email` stays within its budget for `scope`.
async fn email_allowed(
    state: &AppState,
    scope: &str,
    tenant_id: Uuid,
    email: &str,
    most: u32,
) -> Result<bool, Problem> {
    let key = format!("{scope}:email:{tenant_id}:{email}");
    Ok(state.auth.limits.hit(&key, SIGN_IN_WINDOW).await? <= most)
}

/// The portal at `slug`, published unless `drafts`: 404 otherwise.
pub(crate) async fn portal_at(tx: &mut PublicTenantTx, slug: &str, drafts: bool) -> Result<Portal, Problem> {
    let portal = infra::portals::find_by_slug(tx, slug)
        .await?
        .filter(|portal| drafts || access(gate(portal), Visitor::Anonymous) != Access::NotFound);
    portal.ok_or_else(|| Problem::new(ErrorCode::NotFound))
}

/// Address of the portal page `page` (`sign-in`, `magic-link?token=…`).
pub(crate) fn portal_page(state: &AppState, tenant_slug: &str, portal_slug: &str, page: &str) -> String {
    format!(
        "{}/portal/{portal_slug}/{page}",
        state.auth.public_url().for_tenant(tenant_slug)
    )
}

/// Queues `message` to `to` in `locale`.
pub(crate) async fn send_email(
    conn: &mut infra::sqlx::PgConnection,
    to: &str,
    locale: &str,
    message: EmailMessage,
) -> Result<(), Problem> {
    let job = EmailJob {
        to: to.to_owned(),
        locale: locale.to_owned(),
        message,
    };
    let payload = serde_json::to_value(&job).map_err(|e| Problem::internal(&e))?;
    infra::jobs::enqueue(conn, EMAIL_JOB, &payload).await?;
    Ok(())
}

/// The language of an email to `member` (theirs), or to an unknown address
/// (the request's, else the tenant's).
pub(crate) fn email_locale(member: Option<&Member>, accept: &AcceptLanguage, default_locale: &str) -> String {
    member
        .and_then(|m| m.locale.clone())
        .unwrap_or_else(|| domain::i18n::negotiate(accept.0.as_deref(), default_locale).to_owned())
}

/// Who holds `email` in the tenant, and their membership if any.
pub(crate) async fn holder_of(
    conn: &mut infra::sqlx::PgConnection,
    email: &str,
) -> Result<(Holder, Option<Member>), Problem> {
    if let Some(found) = accounts::find_by_email(conn, email).await? {
        let member = found.member;
        let holder = Holder::Member {
            internal: member.account_type.reaches_internal_app(),
            active: member.active,
        };
        return Ok((holder, Some(member)));
    }
    let holder = if accounts::id_by_email(conn, email).await?.is_some() {
        Holder::OtherTenants
    } else {
        Holder::Nobody
    };
    Ok((holder, None))
}

/// Proves `email` with `body`: creates the external account (with the name
/// and password of `body`) or brings the existing one into the tenant, as
/// [`joining`] decides. The account id, or `None` for a suspended member.
/// Errors before any write: the link still works then.
pub(crate) async fn join(
    conn: &mut infra::sqlx::PgConnection,
    email: &str,
    body: PortalJoinBody,
) -> Result<(Joining, Option<Uuid>), Problem> {
    let (holder, member) = holder_of(conn, email).await?;
    let joining = joining(holder);
    let mut password_hash = None;
    let mut display_name = String::new();
    if joining.needs_credentials() {
        display_name = body.display_name.unwrap_or_default().trim().to_owned();
        let password = body.password.unwrap_or_default();
        let mut errors: Vec<FieldError> = validate_display_name("displayName", &display_name)
            .err()
            .unwrap_or_default();
        errors.extend(
            validate_password("password", &password, email)
                .err()
                .unwrap_or_default(),
        );
        if !errors.is_empty() {
            return Err(Problem::validation(errors));
        }
        let hash = tokio::task::spawn_blocking(move || credentials::hash_password(&password))
            .await?
            .map_err(|e| Problem::internal(&e))?;
        password_hash = Some(hash);
    }
    let account_id = match (joining, member) {
        (Joining::Suspended, _) => None,
        (Joining::CreateAccount | Joining::JoinTenant, _) => Some(
            accounts::add_member(
                conn,
                &NewMember {
                    email,
                    display_name: &display_name,
                    password_hash: password_hash.as_deref(),
                    account_type: AccountType::External,
                    tenant_role: TenantRole::Member,
                    local_account: false,
                },
            )
            .await?
            .account_id,
        ),
        (_, Some(member)) => Some(member.account_id),
        // A member was found above.
        (_, None) => None,
    };
    // The email is proven: the requests it sent without an account are the
    // account's now (L13-US05).
    if let Some(account_id) = account_id {
        let attached = infra::anonymous_requests::attach(conn, email, account_id).await?;
        if !attached.is_empty() {
            tracing::info!(
                target: "audit",
                account = %account_id,
                tickets = attached.len(),
                "anonymous requests attached to the account of their email"
            );
        }
    }
    Ok((joining, account_id))
}

/// Opens a complete session of the external member `account_id`, ending
/// the request's previous one: the `Set-Cookie` headers.
pub(crate) async fn open_session(
    state: &AppState,
    headers: &HeaderMap,
    tenant_id: Uuid,
    account_id: Uuid,
) -> Result<[(HeaderName, HeaderValue); 2], Problem> {
    let opened = open_new_session(state, headers, tenant_id, account_id).await?;
    state.auth.session_cookies(&opened.token, &opened.session)
}

/// A new session of `account_id`, in place of the one of the request.
async fn open_new_session(
    state: &AppState,
    headers: &HeaderMap,
    tenant_id: Uuid,
    account_id: Uuid,
) -> Result<infra::sessions::NewSession, Problem> {
    let auth = &state.auth;
    // A new token on every sign-in: a token planted before cannot be reused.
    if let Some(previous) = cookie(headers, SESSION_COOKIE) {
        auth.sessions.delete(previous).await?;
    }
    Ok(auth.sessions.create(account_id, tenant_id).await?)
}

/// A [`PortalEntry`] response, with the cookies of a new session if any.
pub(crate) fn entry_response(joining: Joining, cookies: Option<[(HeaderName, HeaderValue); 2]>) -> Response {
    let body = ApiJson(PortalEntry::of(joining));
    match cookies {
        Some(cookies) => (AppendHeaders(cookies), body).into_response(),
        None => body.into_response(),
    }
}

// --- Bodies ---------------------------------------------------------------------

/// An email address asking for a link.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PortalEmailBody {
    #[schema(example = "p.durand@client.example")]
    email: String,
}

/// Signing in with email and password.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PortalSignInBody {
    #[schema(example = "p.durand@client.example")]
    email: String,
    #[schema(format = Password)]
    password: String,
    /// For an account with two-step verification, once `auth.code_required`
    /// asked for it: 6 digits from the authenticator app, or a backup code.
    #[serde(default)]
    #[schema(example = "482913")]
    code: Option<String>,
}

/// The normalized `raw` email: 400 `validation_failed` when it is not one.
fn checked_email(raw: &str) -> Result<String, Problem> {
    if raw.trim().is_empty() {
        return Err(Problem::validation(vec![FieldError::new("email", "required")]));
    }
    normalize_email(raw).ok_or_else(|| Problem::validation(vec![FieldError::new("email", "email")]))
}

const LINK_INVALID: &str = "`portal.link_invalid`: unknown, expired or already used";

// --- Entrance -------------------------------------------------------------------

/// What the sign-in and sign-up pages of a portal show before anyone signs in.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PortalEntrance {
    #[schema(example = "IT support")]
    name: String,
    /// External accounts may sign themselves up.
    self_signup_enabled: bool,
}

/// `GET /api/v1/portal/{slug}/entrance`.
#[utoipa::path(
    get,
    path = "/portal/{slug}/entrance",
    tag = TAG,
    operation_id = "getPortalEntrance",
    summary = "The entrance of a portal",
    description = "Its name and whether it takes sign-ups, for its sign-in and sign-up pages: anyone may \
                   ask, whoever the portal lets in. Tenant admins also reach unpublished portals.",
    security((), ("session" = [])),
    params(("slug" = String, Path, description = "Slug of the portal")),
    responses(
        (status = 200, description = "The entrance", body = PortalEntrance),
        (status = 404, description = "No such portal, or not published", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn entrance(
    mut tx: PortalTx,
    ApiPath(slug): ApiPath<String>,
) -> Result<ApiJson<PortalEntrance>, Problem> {
    let portal = infra::portals::find_by_slug(&mut tx, &slug)
        .await?
        .ok_or_else(|| Problem::new(ErrorCode::NotFound))?;
    let admin = tx
        .member()
        .is_some_and(|m| m.tenant_role == TenantRole::TenantAdmin && m.account_type.reaches_internal_app());
    if !admin && access(gate(&portal), Visitor::Anonymous) == Access::NotFound {
        return Err(Problem::new(ErrorCode::NotFound));
    }
    tx.commit().await?;
    Ok(ApiJson(PortalEntrance {
        name: portal.name,
        self_signup_enabled: portal.self_signup_enabled,
    }))
}

// --- Sign-up --------------------------------------------------------------------

/// `POST /api/v1/portal/{slug}/sign-up`.
#[utoipa::path(
    post,
    path = "/portal/{slug}/sign-up",
    tag = TAG,
    operation_id = "signUpOnPortal",
    summary = "Sign up on a portal",
    description = "On a published portal that takes sign-ups, emails a link valid for 24 hours that \
                   verifies the address; the account is created when the link is used. When the email \
                   already has an account in the organization, the email says how to sign in instead. \
                   Always 202 then: the answer never tells whether the email has an account.",
    security(()),
    params(("slug" = String, Path, description = "Slug of the portal")),
    request_body = PortalEmailBody,
    responses(
        (status = 202, description = "Accepted: a link is emailed"),
        (status = 400, description = "`validation_failed`: missing or invalid email", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`portal.sign_up_disabled`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such published portal", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`, with `Retry-After`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn sign_up(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    accept: AcceptLanguage,
    mut tx: PublicTenantTx,
    ApiPath(slug): ApiPath<String>,
    ApiJson(body): ApiJson<PortalEmailBody>,
) -> Result<StatusCode, Problem> {
    limit_ip(&state, "portal-sign-up", &ip).await?;
    let portal = portal_at(&mut tx, &slug, false).await?;
    if !portal.self_signup_enabled {
        return Err(Problem::new(ErrorCode::PortalSignUpDisabled));
    }
    let email = checked_email(&body.email)?;
    if !email_allowed(
        &state,
        "portal-sign-up",
        tx.tenant_id(),
        &email,
        MAX_EMAILS_PER_ADDRESS,
    )
    .await?
    {
        // Enough emails already: accepted, nothing sent.
        return Ok(StatusCode::ACCEPTED);
    }
    let (holder, member) = holder_of(&mut tx, &email).await?;
    let locale = email_locale(member.as_ref(), &accept, tx.default_locale());
    let tenant_slug = tx.slug().to_owned();
    match holder {
        Holder::Member { active: true, .. } => {
            let link = portal_page(&state, &tenant_slug, &portal.slug, "sign-in");
            let message = EmailMessage::PortalAccountExists {
                portal_name: portal.name.clone(),
                link,
            };
            send_email(&mut tx, &email, &locale, message).await?;
        }
        // A suspended member gets nothing.
        Holder::Member { active: false, .. } => {}
        Holder::Nobody | Holder::OtherTenants => {
            let token = credentials::random_token();
            repo::create_sign_up(
                &mut tx,
                portal.id,
                &email,
                &credentials::token_hash(&token),
                OffsetDateTime::now_utc() + SIGN_UP_LIFETIME,
            )
            .await?;
            let link = portal_page(
                &state,
                &tenant_slug,
                &portal.slug,
                &format!("verify-email?token={token}"),
            );
            let message = EmailMessage::PortalSignUp {
                portal_name: portal.name.clone(),
                link,
                valid_hours: SIGN_UP_LIFETIME.as_secs() / 3600,
            };
            send_email(&mut tx, &email, &locale, message).await?;
        }
    }
    tx.commit().await?;
    tracing::info!(portal = %portal.id, "portal sign-up requested");
    Ok(StatusCode::ACCEPTED)
}

/// The sign-up of `token` on the portal at `slug`, which still takes sign-ups.
async fn open_sign_up(
    tx: &mut PublicTenantTx,
    slug: &str,
    token: &str,
) -> Result<(Portal, repo::SignUp), Problem> {
    let portal = portal_at(tx, slug, false).await?;
    if !portal.self_signup_enabled {
        return Err(Problem::new(ErrorCode::PortalSignUpDisabled));
    }
    let sign_up = repo::find_sign_up(tx, &credentials::token_hash(token))
        .await?
        .filter(|s| s.portal_id == portal.id)
        .ok_or(Problem::new(ErrorCode::PortalLinkInvalid))?;
    Ok((portal, sign_up))
}

/// `POST /api/v1/portal/{slug}/sign-up/verification`.
#[utoipa::path(
    post,
    path = "/portal/{slug}/sign-up/verification",
    tag = TAG,
    operation_id = "getPortalSignUp",
    summary = "Show a sign-up link to its recipient",
    description = "With the token of the emailed link (in the body, so that it is never logged): the \
                   email it verifies and whether completing it asks for a name and a password.",
    security(()),
    params(("slug" = String, Path, description = "Slug of the portal")),
    request_body = PortalTokenBody,
    responses(
        (status = 200, description = "The sign-up", body = PortalLinkPreview),
        (status = 400, description = LINK_INVALID, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`portal.sign_up_disabled`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such published portal", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`, with `Retry-After`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn sign_up_preview(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    mut tx: PublicTenantTx,
    ApiPath(slug): ApiPath<String>,
    ApiJson(body): ApiJson<PortalTokenBody>,
) -> Result<ApiJson<PortalLinkPreview>, Problem> {
    limit_ip(&state, "portal-link", &ip).await?;
    let (portal, sign_up) = open_sign_up(&mut tx, &slug, &body.token).await?;
    let (holder, _) = holder_of(&mut tx, &sign_up.email).await?;
    tx.commit().await?;
    Ok(ApiJson(PortalLinkPreview::new(
        sign_up.email,
        &portal,
        None,
        joining(holder),
        sign_up.expires_at,
    )))
}

/// `POST /api/v1/portal/{slug}/sign-up/complete`.
#[utoipa::path(
    post,
    path = "/portal/{slug}/sign-up/complete",
    tag = TAG,
    operation_id = "completePortalSignUp",
    summary = "Complete a sign-up with its emailed link",
    description = "Creates the external account with `displayName` and `password`, or brings the \
                   account this email has in other organizations (its password unchanged), and signs \
                   it in. An internal member of the organization signs in through the organization \
                   instead (`organizationSignIn`). The link works once.",
    security(()),
    params(("slug" = String, Path, description = "Slug of the portal")),
    request_body = PortalJoinBody,
    responses(
        (status = 200, description = "Signed up", body = PortalEntry, headers(
            ("Set-Cookie" = String, description = "`mlbpp_session` and `mlbpp_csrf`, when a session opens"),
        )),
        (status = 400, description = "`portal.link_invalid`, or `validation_failed` (name, password)", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`portal.sign_up_disabled`, or `portal.access_denied`: a suspended member", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such published portal", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`, with `Retry-After`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn complete_sign_up(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    mut tx: PublicTenantTx,
    ApiPath(slug): ApiPath<String>,
    ApiJson(body): ApiJson<PortalJoinBody>,
) -> Result<Response, Problem> {
    limit_ip(&state, "portal-link", &ip).await?;
    let (portal, sign_up) = open_sign_up(&mut tx, &slug, &body.token).await?;
    let (joining, account_id) = join(&mut tx, &sign_up.email, body).await?;
    let Some(account_id) = account_id else {
        return Err(Problem::new(ErrorCode::PortalAccessDenied));
    };
    if !repo::use_sign_up(&mut tx, sign_up.id).await? {
        return Err(Problem::new(ErrorCode::PortalLinkInvalid));
    }
    tracing::info!(
        target: "audit",
        account = %account_id,
        portal = %portal.id,
        joining = ?joining,
        "portal sign-up completed"
    );
    let cookies = if joining.signs_in() {
        Some(open_session(&state, &headers, tx.tenant_id(), account_id).await?)
    } else {
        None
    };
    tx.commit().await?;
    Ok(entry_response(joining, cookies))
}

// --- Sign-in --------------------------------------------------------------------

/// `POST /api/v1/portal/{slug}/sign-in`.
#[utoipa::path(
    post,
    path = "/portal/{slug}/sign-in",
    tag = TAG,
    operation_id = "signInToPortal",
    summary = "Sign in to a portal with email and password",
    description = "For external accounts: opens a session of the organization that reaches its portals \
                   only (cookies `mlbpp_session` and `mlbpp_csrf`). The right password of an internal \
                   account answers `portal.organization_sign_in`: internal members sign in through the \
                   organization's page, under its policy. Failures are limited as on the application's \
                   sign-in, and never tell whether the email has an account.",
    security(()),
    params(("slug" = String, Path, description = "Slug of the portal")),
    request_body = PortalSignInBody,
    responses(
        (status = 200, description = "Signed in", body = PortalEntry, headers(
            ("Set-Cookie" = String, description = "`mlbpp_session` and `mlbpp_csrf`"),
        )),
        (status = 400, description = "Missing email or password", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`auth.invalid_credentials`; `auth.code_required`: the password is right, send it again with a `code`; `auth.invalid_code`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = "`portal.organization_sign_in`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such published portal", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`, with `Retry-After`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn sign_in(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    mut tx: PublicTenantTx,
    ApiPath(slug): ApiPath<String>,
    ApiJson(body): ApiJson<PortalSignInBody>,
) -> Result<Response, Problem> {
    let mut missing = Vec::new();
    for (field, value) in [("email", &body.email), ("password", &body.password)] {
        if value.trim().is_empty() {
            missing.push(FieldError::new(field, "required"));
        }
    }
    if !missing.is_empty() {
        return Err(Problem::validation(missing));
    }
    let auth = &state.auth;
    // The keys of the application's sign-in: one budget per email.
    let ip_key = format!("sign-in:ip:{ip}");
    let email = normalize_email(&body.email);
    let email_key = format!(
        "sign-in:email:{}:{}",
        tx.tenant_id(),
        email.as_deref().unwrap_or(body.email.trim())
    );
    // Tries are counted before the password is checked: guesses sent at
    // once get no more (L17-US03). A success gives them back.
    if !auth
        .limits
        .take(&ip_key, SIGN_IN_WINDOW, MAX_SIGN_INS_PER_IP)
        .await?
    {
        return Err(auth.too_many(&ip_key).await);
    }
    if !auth
        .limits
        .take(&email_key, SIGN_IN_WINDOW, MAX_FAILED_SIGN_INS_PER_EMAIL)
        .await?
    {
        auth.limits.release(&ip_key).await?;
        return Err(auth.too_many(&email_key).await);
    }
    let portal = match portal_at(&mut tx, &slug, false).await {
        Ok(portal) => portal,
        Err(problem) => {
            auth.limits.release(&ip_key).await?;
            auth.limits.release(&email_key).await?;
            return Err(problem);
        }
    };
    let candidate = match &email {
        Some(email) => accounts::find_by_email(&mut tx, email).await?,
        None => None,
    };
    let (member, hash) = match candidate {
        Some(found) => (Some(found.member), found.password_hash),
        None => (None, None),
    };
    let checked = hash.clone();
    let matches = check_password(body.password, hash).await?;
    let who = member
        .as_ref()
        .map(|m| (m.account_type.reaches_internal_app(), m.active));
    match (password_sign_in(who, matches), member) {
        (PasswordSignIn::SignedIn, Some(member)) => {
            auth.limits.release(&ip_key).await?;
            // The second factor the account chose, wherever it chose it.
            if infra::mfa::is_enabled(&mut tx, member.account_id).await? {
                let code = body.code.unwrap_or_default();
                if code.trim().is_empty() {
                    auth.limits.release(&email_key).await?;
                    return Err(Problem::new(ErrorCode::AuthCodeRequired));
                }
                check_code(auth, &mut tx, member.account_id, &code, Accept::Enabled).await?;
            }
            auth.limits.clear(&email_key).await?;
            let opened = open_new_session(&state, &headers, tx.tenant_id(), member.account_id).await?;
            still_the_password(
                auth,
                &mut tx,
                member.account_id,
                checked.as_deref(),
                &opened.token,
            )
            .await?;
            let cookies = auth.session_cookies(&opened.token, &opened.session)?;
            tx.commit().await?;
            tracing::info!(account = %member.account_id, portal = %portal.id, "signed in to a portal");
            Ok(entry_response(Joining::SignIn, Some(cookies)))
        }
        (PasswordSignIn::OrganizationSignIn, _) => {
            auth.limits.release(&ip_key).await?;
            auth.limits.clear(&email_key).await?;
            Err(Problem::new(ErrorCode::PortalOrganizationSignIn))
        }
        _ => Err(Problem::new(ErrorCode::AuthInvalidCredentials)),
    }
}

/// The member of `email` who gets a portal link (magic link, password
/// reset) for `portal`: an active external member the portal lets in.
async fn link_recipient(
    tx: &mut PublicTenantTx,
    portal: &Portal,
    email: &str,
) -> Result<Option<Member>, Problem> {
    let Some(member) = accounts::find_by_email(tx, email)
        .await?
        .map(|found| found.member)
    else {
        return Ok(None);
    };
    let invited = repo::is_invited(tx, portal.id, member.account_id).await?;
    let internal = member.account_type.reaches_internal_app();
    Ok(gets_portal_link(gate(portal), internal, member.active, invited).then_some(member))
}

/// `POST /api/v1/portal/{slug}/magic-link`.
#[utoipa::path(
    post,
    path = "/portal/{slug}/magic-link",
    tag = TAG,
    operation_id = "requestMagicLink",
    summary = "Email a sign-in link",
    description = "Always 202, whether the email has an account or not. An active external member the \
                   portal lets in receives a link that signs them in once, within 15 minutes.",
    security(()),
    params(("slug" = String, Path, description = "Slug of the portal")),
    request_body = PortalEmailBody,
    responses(
        (status = 202, description = "Accepted: a link is emailed if the account may use it"),
        (status = 400, description = "`validation_failed`: missing or invalid email", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such published portal", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`, with `Retry-After`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn request_magic_link(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    mut tx: PublicTenantTx,
    ApiPath(slug): ApiPath<String>,
    ApiJson(body): ApiJson<PortalEmailBody>,
) -> Result<StatusCode, Problem> {
    limit_ip(&state, "magic-link", &ip).await?;
    let portal = portal_at(&mut tx, &slug, false).await?;
    let email = checked_email(&body.email)?;
    if !email_allowed(
        &state,
        "magic-link",
        tx.tenant_id(),
        &email,
        MAX_EMAILS_PER_ADDRESS,
    )
    .await?
    {
        return Ok(StatusCode::ACCEPTED);
    }
    let Some(member) = link_recipient(&mut tx, &portal, &email).await? else {
        return Ok(StatusCode::ACCEPTED);
    };
    let token = credentials::random_token();
    repo::create_magic_link(
        &mut tx,
        member.account_id,
        portal.id,
        &credentials::token_hash(&token),
        OffsetDateTime::now_utc() + MAGIC_LINK_LIFETIME,
    )
    .await?;
    let link = portal_page(
        &state,
        tx.slug(),
        &portal.slug,
        &format!("magic-link?token={token}"),
    );
    let locale = member
        .locale
        .clone()
        .unwrap_or_else(|| tx.default_locale().to_owned());
    let message = EmailMessage::MagicLink {
        display_name: member.display_name.clone(),
        portal_name: portal.name.clone(),
        link,
        valid_minutes: MAGIC_LINK_LIFETIME.as_secs() / 60,
    };
    send_email(&mut tx, &member.email, &locale, message).await?;
    tx.commit().await?;
    tracing::info!(account = %member.account_id, portal = %portal.id, "magic link requested");
    Ok(StatusCode::ACCEPTED)
}

/// `POST /api/v1/portal/{slug}/magic-link/sign-in`.
#[utoipa::path(
    post,
    path = "/portal/{slug}/magic-link/sign-in",
    tag = TAG,
    operation_id = "signInWithMagicLink",
    summary = "Sign in with an emailed link",
    description = "With the token of the magic link (in the body, so that it is never logged): opens a \
                   session of its external member. The link works once, within 15 minutes.",
    security(()),
    params(("slug" = String, Path, description = "Slug of the portal")),
    request_body = PortalTokenBody,
    responses(
        (status = 200, description = "Signed in", body = PortalEntry, headers(
            ("Set-Cookie" = String, description = "`mlbpp_session` and `mlbpp_csrf`"),
        )),
        (status = 400, description = LINK_INVALID, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such published portal", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`, with `Retry-After`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn magic_link_sign_in(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    mut tx: PublicTenantTx,
    ApiPath(slug): ApiPath<String>,
    ApiJson(body): ApiJson<PortalTokenBody>,
) -> Result<Response, Problem> {
    limit_ip(&state, "portal-link", &ip).await?;
    let portal = portal_at(&mut tx, &slug, false).await?;
    let used = repo::consume_magic_link(&mut tx, portal.id, &credentials::token_hash(&body.token))
        .await?
        .ok_or(Problem::new(ErrorCode::PortalLinkInvalid))?;
    // Suspended or made internal since: the link is worthless.
    let member = accounts::find(&mut tx, used.account_id)
        .await?
        .filter(|m| m.active && !m.account_type.reaches_internal_app())
        .ok_or(Problem::new(ErrorCode::PortalLinkInvalid))?;
    let cookies = open_session(&state, &headers, tx.tenant_id(), member.account_id).await?;
    tx.commit().await?;
    tracing::info!(account = %member.account_id, portal = %portal.id, "signed in with a magic link");
    Ok(entry_response(Joining::SignIn, Some(cookies)))
}

/// `POST /api/v1/portal/{slug}/password-reset`.
#[utoipa::path(
    post,
    path = "/portal/{slug}/password-reset",
    tag = TAG,
    operation_id = "requestPortalPasswordReset",
    summary = "Email a password reset link to an external account",
    description = "Always 202, whether the email has an account or not. An active external member the \
                   portal lets in receives a link to the portal's reset page, valid for one hour; the \
                   new password is set with `POST /auth/password-reset/confirm`. Internal members reset \
                   their password from the application.",
    security(()),
    params(("slug" = String, Path, description = "Slug of the portal")),
    request_body = PortalEmailBody,
    responses(
        (status = 202, description = "Accepted: an email is sent if the account may use it"),
        (status = 400, description = "`validation_failed`: missing or invalid email", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such published portal", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`, with `Retry-After`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn request_password_reset(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    mut tx: PublicTenantTx,
    ApiPath(slug): ApiPath<String>,
    ApiJson(body): ApiJson<PortalEmailBody>,
) -> Result<StatusCode, Problem> {
    // The keys of the application's reset: one budget per email.
    limit_ip(&state, "password-reset", &ip).await?;
    let portal = portal_at(&mut tx, &slug, false).await?;
    let email = checked_email(&body.email)?;
    if !email_allowed(
        &state,
        "password-reset",
        tx.tenant_id(),
        &email,
        MAX_PASSWORD_RESETS_PER_EMAIL,
    )
    .await?
    {
        return Ok(StatusCode::ACCEPTED);
    }
    let Some(member) = link_recipient(&mut tx, &portal, &email).await? else {
        return Ok(StatusCode::ACCEPTED);
    };
    let token = credentials::random_token();
    accounts::create_password_reset(
        &mut tx,
        member.account_id,
        &credentials::token_hash(&token),
        OffsetDateTime::now_utc() + PASSWORD_RESET_LIFETIME,
    )
    .await?;
    let link = portal_page(
        &state,
        tx.slug(),
        &portal.slug,
        &format!("reset-password?token={token}"),
    );
    let locale = member
        .locale
        .clone()
        .unwrap_or_else(|| tx.default_locale().to_owned());
    let message = EmailMessage::PasswordReset {
        display_name: member.display_name.clone(),
        tenant_name: portal.name.clone(),
        link,
        valid_minutes: PASSWORD_RESET_LIFETIME.as_secs() / 60,
    };
    send_email(&mut tx, &member.email, &locale, message).await?;
    tx.commit().await?;
    tracing::info!(account = %member.account_id, portal = %portal.id, "portal password reset requested");
    Ok(StatusCode::ACCEPTED)
}

/// `POST /api/v1/portal/{slug}/sign-out`.
#[utoipa::path(
    post,
    path = "/portal/{slug}/sign-out",
    tag = TAG,
    operation_id = "signOutOfPortal",
    summary = "Sign out of a portal",
    description = "Ends the session of the request, internal or external: its cookie no longer works, \
                   even if replayed. Without a session, only clears the cookies.",
    security((), ("session" = [])),
    params(("slug" = String, Path, description = "Slug of the portal")),
    responses(
        (status = 204, description = "Signed out; the cookies are cleared"),
        (status = 403, description = "`csrf.invalid`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn sign_out(
    State(state): State<AppState>,
    tx: PortalTx,
    ApiPath(_slug): ApiPath<String>,
) -> Result<Response, Problem> {
    if let Some(token) = tx.session_token() {
        state.auth.sessions.delete(token).await?;
    }
    if let Some(member) = tx.member() {
        tracing::info!(account = %member.account_id, "signed out of a portal");
    }
    let cleared = state.auth.cleared_cookies()?;
    Ok((StatusCode::NO_CONTENT, AppendHeaders(cleared)).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emails_are_required_and_normalized() {
        assert_eq!(
            checked_email("  P.Durand@Client.Example ").unwrap(),
            "p.durand@client.example"
        );
        let missing = checked_email(" ").unwrap_err();
        assert_eq!(missing.errors, vec![FieldError::new("email", "required")]);
        let invalid = checked_email("durand").unwrap_err();
        assert_eq!(invalid.errors, vec![FieldError::new("email", "email")]);
    }

    #[test]
    fn an_entry_says_whether_a_session_opened_or_the_organization_signs_in() {
        let entry = serde_json::to_value(PortalEntry::of(Joining::CreateAccount)).unwrap();
        assert_eq!(
            entry,
            serde_json::json!({"signedIn": true, "organizationSignIn": false})
        );
        let entry = serde_json::to_value(PortalEntry::of(Joining::OrganizationSignIn)).unwrap();
        assert_eq!(
            entry,
            serde_json::json!({"signedIn": false, "organizationSignIn": true})
        );
    }
}
