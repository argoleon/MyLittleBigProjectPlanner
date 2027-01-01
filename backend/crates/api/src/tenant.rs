//! Tenant-scoped transactions, the only way handlers reach the database.
//!
//! A handler that takes a [`TenantTx`] argument gets a transaction in which
//! the tenant of the request is already set for row-level security, on
//! behalf of a signed-in member of that tenant: the extractor answers 401
//! without a valid session, and 403 when a state-changing request lacks the
//! session's CSRF token (see [`crate::auth`]). A personal API token
//! (`Authorization: Bearer`, L15-US01) stands for the session of its owner,
//! in its own tenant only, for the operations whose scopes it holds
//! ([`crate::scopes`]): 401 `token.invalid` otherwise, 403
//! `insufficient_scope` or `session_required`. [`PublicTenantTx`] is the same
//! without a session, for the few endpoints used before signing in. There is
//! no other database handle in [`AppState`]'s public surface used by
//! handlers, so neither the tenant context nor authentication can be
//! forgotten.
//!
//! ```ignore
//! async fn handler(mut tx: TenantTx) -> Result<Json<Thing>, Problem> {
//!     let thing = sqlx::query_as!(Thing, "SELECT … FROM thing").fetch_one(&mut *tx).await?;
//!     tx.commit().await?;
//!     Ok(Json(thing))
//! }
//! ```
//! Dropping the transaction without `commit` rolls back.

use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::extract::MatchedPath;
use axum::http::header::AUTHORIZATION;
use axum::http::header::HOST;
use axum::http::request::Parts;
use domain::api_tokens::{Refusal, Scope, parse_token, records_use};
use domain::tenancy::{Tenancy, tenant_slug_from_host};
use infra::accounts::Member;
use infra::api_tokens::Owner;
use infra::grants::NodeGrants;
use infra::health::Dependency;
use infra::permissions::GrantSource;
use infra::sessions::{Session, SessionStage};
use infra::sqlx::postgres::{PgConnection, PgPool};
use infra::sqlx::{Postgres, Transaction};
use infra::uuid::Uuid;

use crate::auth::Auth;
use crate::problem::{ErrorCode, Problem};
use crate::scopes::ScopeTable;

/// Shared state of the API.
#[derive(Debug, Clone)]
pub struct AppState {
    pub(crate) pool: PgPool,
    pub(crate) tenancy: Arc<Tenancy>,
    /// Checked by `/health/ready`: PostgreSQL, plus the shared services.
    pub(crate) dependencies: Arc<[Dependency]>,
    pub(crate) auth: Arc<Auth>,
    /// Grants of roles on nodes (`crate::permissions`): `node_role_grant`.
    pub(crate) grants: Arc<dyn GrantSource>,
    /// The storage of attachments; none: attachments answer 503.
    pub(crate) storage: Option<Arc<infra::storage::Storage>>,
    /// Real-time signals (`crate::events`).
    pub(crate) realtime: Arc<crate::events::Realtime>,
    /// Requests without an account on a portal (`crate::anonymous_requests`):
    /// per hour, per address and per email.
    pub(crate) anonymous_limit: u32,
    /// Zero bits of the captcha's proof of work.
    pub(crate) captcha_difficulty: u8,
    /// Requests a minute to portals (`crate::portal_quota`).
    pub(crate) portal_quota: domain::portal_branding::QuotaDefaults,
    /// The limits portals set, as last read.
    pub(crate) portal_limits: Arc<crate::portal_quota::LimitCache>,
    /// Requests a minute to the API (`crate::api_quota`).
    pub(crate) api_limits: domain::api_quota::ApiLimits,
    /// What API tokens need to call each operation, read from the contract
    /// by the router; empty (every token refused) until then.
    pub(crate) scopes: Arc<ScopeTable>,
    /// The fields each `GET` lets select (`crate::fields`), read from the
    /// contract by the router; empty (`fields` ignored) until then.
    pub(crate) fields: Arc<crate::fields::FieldTable>,
    /// The user guide of the help menu (`HELP_URL`, `crate::routes`).
    pub(crate) help_url: Arc<str>,
    /// What the sources of imports may be (`crate::imports`).
    pub(crate) imports: infra::config::ImportSources,
}

impl AppState {
    pub fn new(pool: PgPool, tenancy: Tenancy, auth: Auth) -> Self {
        let dependencies = Arc::from([Dependency::Postgres(pool.clone())]);
        let realtime = Arc::new(crate::events::Realtime::new(
            auth.valkey.clone(),
            &auth.key_prefix,
        ));
        Self {
            pool,
            tenancy: Arc::new(tenancy),
            dependencies,
            auth: Arc::new(auth),
            grants: Arc::new(NodeGrants),
            storage: None,
            realtime,
            anonymous_limit: domain::anonymous_requests::DEFAULT_HOURLY_LIMIT,
            captcha_difficulty: domain::captcha::DEFAULT_DIFFICULTY,
            portal_quota: domain::portal_branding::QuotaDefaults::default(),
            portal_limits: Arc::default(),
            api_limits: domain::api_quota::ApiLimits::default(),
            scopes: Arc::default(),
            fields: Arc::default(),
            help_url: Arc::from(domain::help::DEFAULT_USER_GUIDE),
            imports: infra::config::ImportSources::default(),
        }
    }

    /// Checks API tokens against `scopes` (the router does it with the
    /// contract's).
    #[must_use]
    pub(crate) fn with_scopes(mut self, scopes: ScopeTable) -> Self {
        self.scopes = Arc::new(scopes);
        self
    }

    /// Applies `?fields=` to the operations of `fields` (the router does it
    /// with the contract's).
    #[must_use]
    pub(crate) fn with_fields(mut self, fields: crate::fields::FieldTable) -> Self {
        self.fields = Arc::new(fields);
        self
    }

    /// Takes the requests a minute to portals of `defaults`
    /// (`PORTAL_RATE_LIMIT_PER_MINUTE`, `PORTAL_TENANT_RATE_LIMIT_PER_MINUTE`).
    #[must_use]
    pub fn with_portal_quota(mut self, defaults: domain::portal_branding::QuotaDefaults) -> Self {
        self.portal_quota = defaults;
        self
    }

    /// Takes the requests a minute to the API of `limits`
    /// (`API_*_RATE_LIMIT_PER_MINUTE`).
    #[must_use]
    pub fn with_api_limits(mut self, limits: domain::api_quota::ApiLimits) -> Self {
        self.api_limits = limits;
        self
    }

    /// Takes `limit` requests without an account per hour, per address and
    /// per email (`PORTAL_ANONYMOUS_HOURLY_LIMIT`).
    #[must_use]
    pub fn with_anonymous_limit(mut self, limit: u32) -> Self {
        self.anonymous_limit = limit;
        self
    }

    /// Asks `bits` zero bits of the captcha's proof of work (tests keep it
    /// low: a debug build hashes slowly).
    #[must_use]
    pub fn with_captcha_difficulty(mut self, bits: u8) -> Self {
        self.captcha_difficulty = bits;
        self
    }

    /// Opens the user guide at `template` (`HELP_URL`: `{lang}` and
    /// `{version}` replaced).
    #[must_use]
    pub fn with_help_url(mut self, template: &str) -> Self {
        self.help_url = Arc::from(template);
        self
    }

    /// Lets imports read `sources` besides public HTTPS addresses
    /// (`IMPORT_ALLOW_HTTP`, `IMPORT_ALLOW_PRIVATE_ADDRESSES`).
    #[must_use]
    pub const fn with_import_sources(mut self, sources: infra::config::ImportSources) -> Self {
        self.imports = sources;
        self
    }

    /// Keeps attachments in `storage`.
    #[must_use]
    pub fn with_storage(mut self, storage: infra::storage::Storage) -> Self {
        self.storage = Some(Arc::new(storage));
        self
    }

    /// Takes the grants of roles from `grants` (tests of the engine).
    #[must_use]
    pub fn with_grants(mut self, grants: Arc<dyn GrantSource>) -> Self {
        self.grants = grants;
        self
    }

    /// Adds dependencies to the readiness checks (Valkey, S3…).
    #[must_use]
    pub fn with_dependencies(mut self, more: impl IntoIterator<Item = Dependency>) -> Self {
        let mut all = self.dependencies.to_vec();
        all.extend(more);
        self.dependencies = all.into();
        self
    }
}

/// A database transaction bound to the request's tenant, without
/// authentication: only for the endpoints used before signing in.
#[derive(Debug)]
pub struct PublicTenantTx {
    tenant_id: Uuid,
    slug: String,
    default_locale: String,
    /// The tenant's quota of API requests a minute, if it sets one.
    api_quota: Option<i32>,
    tx: Transaction<'static, Postgres>,
}

impl PublicTenantTx {
    pub fn tenant_id(&self) -> Uuid {
        self.tenant_id
    }

    /// The tenant's identifier in host names and links.
    pub fn slug(&self) -> &str {
        &self.slug
    }

    /// The tenant's default language, fallback of translated labels.
    pub fn default_locale(&self) -> &str {
        &self.default_locale
    }

    pub async fn commit(self) -> Result<(), Problem> {
        self.tx.commit().await.map_err(Problem::from)
    }
}

impl Deref for PublicTenantTx {
    type Target = PgConnection;
    fn deref(&self) -> &PgConnection {
        &self.tx
    }
}

impl DerefMut for PublicTenantTx {
    fn deref_mut(&mut self) -> &mut PgConnection {
        &mut self.tx
    }
}

impl FromRequestParts<AppState> for PublicTenantTx {
    type Rejection = Problem;

    /// The tenant of a public route. A request sent with a credential was
    /// left uncounted by the quota middleware for that credential's check;
    /// a public route checks none, so the request counts for its address,
    /// as without one: a made-up header buys nothing (L17-US03).
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Problem> {
        let ip = crate::auth::client_ip_of(&parts.headers, &parts.extensions);
        crate::api_quota::count(parts, state, &[crate::api_quota::Counter::Address(ip)]).await?;
        Self::open(parts, state).await
    }
}

impl PublicTenantTx {
    /// The tenant of the request's host, in a transaction set to it.
    async fn open(parts: &Parts, state: &AppState) -> Result<Self, Problem> {
        let host = parts
            .headers
            .get(HOST)
            .and_then(|v| v.to_str().ok())
            .or_else(|| parts.uri.authority().map(axum::http::uri::Authority::as_str));
        let slug = tenant_slug_from_host(&state.tenancy, host)
            .map_err(|_| Problem::new(ErrorCode::TenantNotFound))?;

        let mut tx = state.pool.begin().await?;
        let tenant = infra::db::resolve_tenant(&mut tx, &slug)
            .await?
            .ok_or(Problem::new(ErrorCode::TenantNotFound))?;
        infra::db::set_tenant(&mut tx, tenant.id).await?;
        tracing::Span::current().record("tenant", tracing::field::display(&slug));
        Ok(Self {
            tenant_id: tenant.id,
            slug,
            default_locale: tenant.default_locale,
            api_quota: tenant.quotas.api_requests_per_minute,
            tx,
        })
    }
}

/// How the member of a [`TenantTx`] authenticated.
#[derive(Debug)]
enum Credential {
    /// The session cookie of the web front end.
    Session { token: String, session: Session },
    /// An API token, with its scopes: a member's personal token, or a token
    /// of a service account of the tenant (L15-US04).
    ApiToken {
        id: Uuid,
        scopes: Vec<Scope>,
        service_account: bool,
        expires_at: time::OffsetDateTime,
    },
    /// An OAuth access token of an application the member authorized
    /// (L15-US03), with the scopes they granted it and the resource it is
    /// for (L16-US01).
    OAuth {
        scopes: Vec<Scope>,
        audience: domain::oauth::Audience,
        expires_at: time::OffsetDateTime,
    },
}

/// What the request's credential is, for `GET /me/token` (L16-US01).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialKind {
    Session,
    /// A member's personal API token.
    PersonalToken,
    /// A service account's API token.
    ServiceAccountToken,
    /// An OAuth access token, for its resource.
    OAuth(domain::oauth::Audience),
}

/// A database transaction bound to the request's tenant, on behalf of a
/// signed-in, active internal member of that tenant whose session is
/// complete (two-step verification done, when required), or who sent one
/// of their API tokens.
#[derive(Debug)]
pub struct TenantTx {
    inner: PublicTenantTx,
    credential: Credential,
    member: Member,
}

impl TenantTx {
    pub fn tenant_id(&self) -> Uuid {
        self.inner.tenant_id
    }

    /// The tenant's default language, fallback of translated labels.
    pub fn default_locale(&self) -> &str {
        &self.inner.default_locale
    }

    /// The tenant's identifier in host names and links.
    pub fn slug(&self) -> &str {
        &self.inner.slug
    }

    /// The tenant's quota of API requests a minute, if it sets one.
    pub(crate) const fn api_quota(&self) -> Option<i32> {
        self.inner.api_quota
    }

    /// The signed-in member; for a service account (L15-US04), its name and
    /// tenant role under its own id, internal, with no email.
    pub fn member(&self) -> &Member {
        &self.member
    }

    /// Whether the request comes from a service account (L15-US04), with one
    /// of its tokens.
    pub const fn is_service_account(&self) -> bool {
        matches!(
            self.credential,
            Credential::ApiToken {
                service_account: true,
                ..
            }
        )
    }

    /// The account of the person making the request, for what only a person
    /// has (watching, notification preferences, saved filters, dashboards,
    /// exports, time entries); 403 `service_account.not_allowed` for a
    /// service account.
    pub fn person(&self) -> Result<Uuid, Problem> {
        if self.is_service_account() {
            return Err(Problem::new(ErrorCode::ServiceAccountNotAllowed));
        }
        Ok(self.member.account_id)
    }

    pub fn account_id(&self) -> Uuid {
        self.member.account_id
    }

    /// Who writes, and from where, for the history of tickets: the member or
    /// the service account, from the interface (a session cookie), the API (a
    /// token) or the MCP server (an OAuth token issued for it, L16-US01).
    pub fn author(&self) -> infra::audit::Author {
        let origin = match self.credential {
            Credential::Session { .. } => domain::audit::Origin::Interface,
            Credential::OAuth {
                audience: domain::oauth::Audience::Mcp,
                ..
            } => domain::audit::Origin::Mcp,
            Credential::ApiToken { .. } | Credential::OAuth { .. } => domain::audit::Origin::Api,
        };
        infra::audit::Author {
            actor_id: Some(self.member.account_id),
            origin,
        }
    }

    /// What the request's credential is.
    pub fn credential_kind(&self) -> CredentialKind {
        match &self.credential {
            Credential::Session { .. } => CredentialKind::Session,
            Credential::ApiToken {
                service_account: false,
                ..
            } => CredentialKind::PersonalToken,
            Credential::ApiToken { .. } => CredentialKind::ServiceAccountToken,
            Credential::OAuth { audience, .. } => CredentialKind::OAuth(*audience),
        }
    }

    /// When the request's token stops working; `None` for a session.
    pub fn credential_expires_at(&self) -> Option<time::OffsetDateTime> {
        match &self.credential {
            Credential::Session { .. } => None,
            Credential::ApiToken { expires_at, .. } | Credential::OAuth { expires_at, .. } => {
                Some(*expires_at)
            }
        }
    }

    /// The API token the request came with, if any.
    pub fn api_token(&self) -> Option<Uuid> {
        match self.credential {
            Credential::ApiToken { id, .. } => Some(id),
            Credential::Session { .. } | Credential::OAuth { .. } => None,
        }
    }

    /// The scopes of the request's API or OAuth token; `None` for a session,
    /// which scopes never restrict.
    pub fn scopes(&self) -> Option<&[Scope]> {
        match &self.credential {
            Credential::ApiToken { scopes, .. } | Credential::OAuth { scopes, .. } => Some(scopes),
            Credential::Session { .. } => None,
        }
    }

    /// The session of the request: 403 `session_required` for an API token
    /// (the contract keeps tokens away from these operations already).
    pub(crate) fn session(&self) -> Result<&Session, Problem> {
        match &self.credential {
            Credential::Session { session, .. } => Ok(session),
            Credential::ApiToken { .. } | Credential::OAuth { .. } => {
                Err(Problem::new(ErrorCode::SessionRequired))
            }
        }
    }

    /// The token of the request's session, as [`Self::session`].
    pub(crate) fn session_token(&self) -> Result<&str, Problem> {
        match &self.credential {
            Credential::Session { token, .. } => Ok(token),
            Credential::ApiToken { .. } | Credential::OAuth { .. } => {
                Err(Problem::new(ErrorCode::SessionRequired))
            }
        }
    }

    /// The only tenant whose data of the account this request reaches: its
    /// own, unless the session proves the account itself. An organization's
    /// identity provider vouches for that organization alone, and a token
    /// belongs to its tenant.
    pub(crate) fn confined_to(&self) -> Option<Uuid> {
        match &self.credential {
            Credential::Session { session, .. } if !session.sso => None,
            _ => Some(self.tenant_id()),
        }
    }

    /// Where the session stands: always `Complete` for a [`TenantTx`]
    /// itself (and for an API token), any stage for a [`StagedTenantTx`].
    pub fn stage(&self) -> SessionStage {
        match &self.credential {
            Credential::Session { session, .. } => session.stage,
            Credential::ApiToken { .. } | Credential::OAuth { .. } => SessionStage::Complete,
        }
    }

    pub async fn commit(self) -> Result<(), Problem> {
        self.inner.commit().await
    }

    /// The tenant, the session of the request's cookie at any stage, and its
    /// active internal member.
    async fn load(parts: &mut Parts, state: &AppState) -> Result<Self, Problem> {
        // The tenant first: an unknown host is a 404 whoever asks.
        let mut inner = PublicTenantTx::open(parts, state).await?;
        let (session_token, session) = state.auth.session_of(parts, inner.tenant_id).await?;
        let member =
            active_internal_member(&mut inner, session.account_id, ErrorCode::Unauthenticated).await?;
        crate::api_quota::count(
            parts,
            state,
            &[crate::api_quota::Counter::User(member.account_id)],
        )
        .await?;
        Ok(Self {
            inner,
            credential: Credential::Session {
                token: session_token,
                session,
            },
            member,
        })
    }

    /// The tenant and the active internal member owning the API token
    /// `value`, if the operation of the request accepts its scopes.
    async fn load_token(parts: &mut Parts, state: &AppState, value: &str) -> Result<Self, Problem> {
        if value.starts_with(domain::oauth::ACCESS_TOKEN_PREFIX) {
            return Self::load_oauth(parts, state, value).await;
        }
        let mut inner = PublicTenantTx::open(parts, state).await?;
        let invalid = || Problem::new(ErrorCode::TokenInvalid);
        let (lookup, secret) = parse_token(value).ok_or_else(invalid)?;
        // Row-level security: a token of another tenant is not found.
        let token = infra::api_tokens::find_by_lookup(&mut inner, lookup)
            .await?
            .ok_or_else(invalid)?;
        let now = time::OffsetDateTime::now_utc();
        if !token.secret_matches(secret) || !token.is_active(now) {
            return Err(invalid());
        }
        let member = match token.owner {
            Owner::Account(account) => {
                active_internal_member(&mut inner, account, ErrorCode::TokenInvalid).await?
            }
            Owner::ServiceAccount(id) => enabled_service_account(&mut inner, id).await?,
        };
        crate::api_quota::count(
            parts,
            state,
            &[
                crate::api_quota::Counter::Token(token.id),
                crate::api_quota::Counter::Tenant(inner.tenant_id, inner.api_quota),
            ],
        )
        .await?;
        check_scopes(parts, state, &token.scopes)?;
        if records_use(
            token.last_used_at.map(time::OffsetDateTime::unix_timestamp),
            now.unix_timestamp(),
        ) {
            record_use(state, inner.tenant_id, token.id);
        }
        tracing::Span::current().record("api_token", tracing::field::display(token.id));
        Ok(Self {
            inner,
            credential: Credential::ApiToken {
                id: token.id,
                scopes: token.scopes,
                service_account: matches!(token.owner, Owner::ServiceAccount(_)),
                expires_at: token.expires_at,
            },
            member,
        })
    }

    /// The tenant and the active internal member who authorized the
    /// application of the OAuth access token `value` (L15-US03), if the
    /// operation of the request accepts the scopes they granted.
    async fn load_oauth(parts: &mut Parts, state: &AppState, value: &str) -> Result<Self, Problem> {
        let mut inner = PublicTenantTx::open(parts, state).await?;
        let now = time::OffsetDateTime::now_utc();
        // Row-level security: a token of another tenant is not found.
        let token = infra::oauth::find_access_token(&mut inner, value, now)
            .await?
            .ok_or(Problem::new(ErrorCode::TokenInvalid))?;
        let member = active_internal_member(&mut inner, token.account_id, ErrorCode::TokenInvalid).await?;
        crate::api_quota::count(
            parts,
            state,
            &[
                crate::api_quota::Counter::Grant(token.grant_id),
                crate::api_quota::Counter::Tenant(inner.tenant_id, inner.api_quota),
            ],
        )
        .await?;
        check_scopes(parts, state, &token.scopes)?;
        if records_use(
            token.grant_last_used_at.map(time::OffsetDateTime::unix_timestamp),
            now.unix_timestamp(),
        ) {
            record_grant_use(state, inner.tenant_id, token.grant_id);
        }
        tracing::Span::current().record("oauth_grant", tracing::field::display(token.grant_id));
        Ok(Self {
            inner,
            credential: Credential::OAuth {
                scopes: token.scopes,
                audience: token.audience,
                expires_at: token.expires_at,
            },
            member,
        })
    }
}

/// Whether a token holding `granted` may call the operation of the request,
/// as the contract declares it ([`crate::scopes`]).
fn check_scopes(parts: &Parts, state: &AppState, granted: &[Scope]) -> Result<(), Problem> {
    let path = parts
        .extensions
        .get::<MatchedPath>()
        .map(MatchedPath::as_str)
        .unwrap_or_default();
    state
        .scopes
        .requirement(&parts.method, path)
        .check(granted)
        .map_err(|refusal| {
            Problem::new(match refusal {
                Refusal::SessionOnly => ErrorCode::SessionRequired,
                Refusal::InsufficientScope => ErrorCode::InsufficientScope,
            })
        })
}

/// The active internal member `account` of the transaction's tenant, set as
/// the account of the transaction; `missing` when suspended or removed.
async fn active_internal_member(
    inner: &mut PublicTenantTx,
    account: Uuid,
    missing: ErrorCode,
) -> Result<Member, Problem> {
    let member = infra::accounts::find(inner, account)
        .await?
        .filter(|member| member.active)
        // Suspended or removed since sign-in, or since the token was made.
        .ok_or(Problem::new(missing))?;
    if !member.account_type.reaches_internal_app() {
        // External members use the request portal only, whatever their role.
        return Err(Problem::new(ErrorCode::Forbidden));
    }
    // `app_my_memberships()` answers for this account only.
    infra::db::set_account(inner, member.account_id).await?;
    Ok(member)
}

/// The enabled service account `id` of the transaction's tenant, as the
/// member the request acts as, set as the account of the transaction; 401
/// `token_invalid` once disabled (L15-US04).
async fn enabled_service_account(inner: &mut PublicTenantTx, id: Uuid) -> Result<Member, Problem> {
    let account = infra::service_accounts::find(inner, id)
        .await?
        .filter(infra::service_accounts::ServiceAccount::enabled)
        .ok_or(Problem::new(ErrorCode::TokenInvalid))?;
    infra::db::set_account(inner, account.id).await?;
    Ok(service_account_member(account))
}

/// A service account as the member a request acts as: its name, its tenant
/// role, internal and active; no email, no preferences, no password.
fn service_account_member(account: infra::service_accounts::ServiceAccount) -> Member {
    Member {
        account_id: account.id,
        email: String::new(),
        display_name: account.name,
        locale: None,
        time_zone: None,
        account_type: domain::account::AccountType::Internal,
        tenant_role: account.tenant_role,
        active: true,
        local_account: false,
    }
}

/// Writes the last use of the token `id` of `tenant_id`, apart from the
/// request: a failure only delays it to the next use.
fn record_use(state: &AppState, tenant_id: Uuid, id: Uuid) {
    let pool = state.pool.clone();
    tokio::spawn(async move {
        let result = async {
            let mut tx = infra::db::begin_tenant_tx(&pool, tenant_id).await?;
            infra::api_tokens::record_use(&mut tx, id).await?;
            tx.commit().await
        }
        .await;
        if let Err(error) = result {
            tracing::warn!(%error, api_token = %id, "cannot record the use of an API token");
        }
    });
}

/// Writes the last use of the OAuth grant `id` of `tenant_id`, apart from
/// the request, as [`record_use`].
fn record_grant_use(state: &AppState, tenant_id: Uuid, id: Uuid) {
    let pool = state.pool.clone();
    tokio::spawn(async move {
        let result = async {
            let mut tx = infra::db::begin_tenant_tx(&pool, tenant_id).await?;
            infra::oauth::record_grant_use(&mut tx, id).await?;
            tx.commit().await
        }
        .await;
        if let Err(error) = result {
            tracing::warn!(%error, oauth_grant = %id, "cannot record the use of an OAuth grant");
        }
    });
}

/// The value of an `Authorization: Bearer` header, if the request has one;
/// another scheme is not ours (401).
fn bearer(parts: &Parts) -> Result<Option<String>, Problem> {
    let Some(header) = parts.headers.get(AUTHORIZATION) else {
        return Ok(None);
    };
    let value = header
        .to_str()
        .map_err(|_| Problem::new(ErrorCode::TokenInvalid))?;
    match value.split_once(' ') {
        Some((scheme, token)) if scheme.eq_ignore_ascii_case("bearer") => Ok(Some(token.trim().to_owned())),
        _ => Err(Problem::new(ErrorCode::TokenInvalid)),
    }
}

impl Deref for TenantTx {
    type Target = PgConnection;
    fn deref(&self) -> &PgConnection {
        &self.inner
    }
}

impl DerefMut for TenantTx {
    fn deref_mut(&mut self) -> &mut PgConnection {
        &mut self.inner
    }
}

impl FromRequestParts<AppState> for TenantTx {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Problem> {
        // A token wins over a cookie the client might also send.
        if let Some(value) = bearer(parts)? {
            return Self::load_token(parts, state, &value).await;
        }
        let tx = Self::load(parts, state).await?;
        if tx.stage() == SessionStage::Complete {
            Ok(tx)
        } else {
            // Password checked, second factor still expected: not signed in yet.
            Err(Problem::new(ErrorCode::Unauthenticated))
        }
    }
}

/// A [`TenantTx`] whose session may still wait for two-step verification:
/// only for the endpoints of that step (session, sign-out, code check,
/// enrollment). Each checks [`TenantTx::stage`].
#[derive(Debug)]
pub struct StagedTenantTx(pub TenantTx);

impl FromRequestParts<AppState> for StagedTenantTx {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Problem> {
        if bearer(parts)?.is_some() {
            // Signing in and its second step are the web front end's.
            return Err(Problem::new(ErrorCode::SessionRequired));
        }
        TenantTx::load(parts, state).await.map(Self)
    }
}

impl Deref for StagedTenantTx {
    type Target = TenantTx;
    fn deref(&self) -> &TenantTx {
        &self.0
    }
}

impl DerefMut for StagedTenantTx {
    fn deref_mut(&mut self) -> &mut TenantTx {
        &mut self.0
    }
}

/// A database transaction bound to the request's tenant on behalf of
/// whoever opens the request portal (L13): an active member of the tenant,
/// internal or external, whose session is complete; or nobody. A missing,
/// expired or half-open session counts as nobody; each portal decides with
/// [`domain::portals::access`] whom it lets in.
#[derive(Debug)]
pub struct PortalTx {
    inner: PublicTenantTx,
    /// The token of the request's session, if any (signing out).
    session_token: Option<String>,
    member: Option<Member>,
}

impl PortalTx {
    pub fn tenant_id(&self) -> Uuid {
        self.inner.tenant_id
    }

    /// The tenant's slug, part of its host name.
    pub fn slug(&self) -> &str {
        &self.inner.slug
    }

    /// The tenant's default language, fallback of translated labels.
    pub fn default_locale(&self) -> &str {
        &self.inner.default_locale
    }

    /// The signed-in member, if any.
    pub fn member(&self) -> Option<&Member> {
        self.member.as_ref()
    }

    /// The token of the request's session, complete or not, if any.
    pub(crate) fn session_token(&self) -> Option<&str> {
        self.session_token.as_deref()
    }

    pub async fn commit(self) -> Result<(), Problem> {
        self.inner.commit().await
    }
}

impl Deref for PortalTx {
    type Target = PgConnection;
    fn deref(&self) -> &PgConnection {
        &self.inner
    }
}

impl DerefMut for PortalTx {
    fn deref_mut(&mut self) -> &mut PgConnection {
        &mut self.inner
    }
}

impl FromRequestParts<AppState> for PortalTx {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Problem> {
        let mut inner = PublicTenantTx::open(parts, state).await?;
        let (session_token, session) = match state.auth.session_of(parts, inner.tenant_id).await {
            Ok((token, session)) => (Some(token), Some(session)),
            // No session in this tenant: an anonymous visitor.
            Err(problem) if problem.code == ErrorCode::Unauthenticated => (None, None),
            // A wrong CSRF token, or the session store down.
            Err(problem) => return Err(problem),
        };
        let member = match session.filter(|s| s.stage == SessionStage::Complete) {
            Some(session) => infra::accounts::find(&mut inner, session.account_id)
                .await?
                .filter(|member| member.active),
            None => None,
        };
        if let Some(member) = &member {
            infra::db::set_account(&mut inner, member.account_id).await?;
        }
        Ok(Self {
            inner,
            session_token,
            member,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_account_acts_as_an_internal_member_under_its_own_name_and_role() {
        let now = time::OffsetDateTime::now_utc();
        let account = infra::service_accounts::ServiceAccount {
            id: Uuid::from_u128(7),
            name: "ERP sync".to_owned(),
            description: None,
            tenant_role: domain::account::TenantRole::ConfigurationAdmin,
            disabled_at: None,
            created_by: Some(Uuid::from_u128(1)),
            created_by_name: Some("Claire Martin".to_owned()),
            active_tokens: 1,
            last_used_at: None,
            created_at: now,
            version: 1,
        };
        let member = service_account_member(account);
        assert_eq!(member.account_id, Uuid::from_u128(7));
        assert_eq!(member.display_name, "ERP sync");
        assert_eq!(
            member.tenant_role,
            domain::account::TenantRole::ConfigurationAdmin
        );
        assert_eq!(member.account_type, domain::account::AccountType::Internal);
        assert!(member.active);
        // Nothing of a person: no email, no preferences, no local password.
        assert!(member.email.is_empty());
        assert_eq!((member.locale, member.time_zone), (None, None));
        assert!(!member.local_account);
    }
}
