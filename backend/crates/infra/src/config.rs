//! Typed configuration read from environment variables.
//!
//! Every variable can also be provided through a mounted file: set
//! `NAME_FILE=/run/secrets/name` instead of `NAME`. This is how secrets are
//! passed in Docker and Kubernetes. Setting both is an error.
//!
//! Secrets never have a default value. Every variable is documented in
//! `deploy/.env.example`.

use std::collections::HashMap;
use std::fmt::Display;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;

use domain::tenancy::Tenancy;

/// A configuration problem. The message always names the variable.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("missing required environment variable {name}")]
    Missing { name: String },
    #[error("invalid value for environment variable {name}: {reason}")]
    Invalid { name: String, reason: String },
    #[error("both {name} and {name}_FILE are set; set only one of them")]
    Conflict { name: String },
    #[error("cannot read {name}_FILE at {}: {source}", path.display())]
    File {
        name: String,
        path: PathBuf,
        source: std::io::Error,
    },
}

/// A snapshot of the variables to read from.
///
/// Built from the process environment in production, and from a plain map in
/// tests, so tests never touch the global environment.
#[derive(Debug, Clone, Default)]
pub struct Env {
    vars: HashMap<String, String>,
}

impl Env {
    /// Snapshot of the current process environment.
    pub fn from_process() -> Self {
        Self {
            vars: std::env::vars().collect(),
        }
    }

    /// Environment made of the given pairs (for tests and tools).
    pub fn from_pairs<K: Into<String>, V: Into<String>>(pairs: impl IntoIterator<Item = (K, V)>) -> Self {
        Self {
            vars: pairs.into_iter().map(|(k, v)| (k.into(), v.into())).collect(),
        }
    }

    /// Raw value of `name`, read directly or from the file named by `name_FILE`.
    /// Empty values count as missing.
    pub fn get(&self, name: &str) -> Result<Option<String>, ConfigError> {
        let direct = self.vars.get(name).filter(|v| !v.is_empty());
        let file = self.vars.get(&format!("{name}_FILE")).filter(|v| !v.is_empty());
        match (direct, file) {
            (Some(_), Some(_)) => Err(ConfigError::Conflict {
                name: name.to_owned(),
            }),
            (Some(value), None) => Ok(Some(value.clone())),
            (None, Some(path)) => {
                let path = PathBuf::from(path);
                let content = std::fs::read_to_string(&path).map_err(|source| ConfigError::File {
                    name: name.to_owned(),
                    path,
                    source,
                })?;
                let value = content.trim_end_matches(['\n', '\r']).to_owned();
                Ok(Some(value).filter(|v| !v.is_empty()))
            }
            (None, None) => Ok(None),
        }
    }

    /// Required value, parsed.
    pub fn required<T>(&self, name: &str) -> Result<T, ConfigError>
    where
        T: FromStr,
        T::Err: Display,
    {
        let raw = self.get(name)?.ok_or_else(|| ConfigError::Missing {
            name: name.to_owned(),
        })?;
        parse(name, &raw)
    }

    /// Optional value, parsed, with a default when absent.
    pub fn optional<T>(&self, name: &str, default: T) -> Result<T, ConfigError>
    where
        T: FromStr,
        T::Err: Display,
    {
        match self.get(name)? {
            Some(raw) => parse(name, &raw),
            None => Ok(default),
        }
    }

    /// Optional duration expressed in whole seconds; zero is rejected.
    pub fn seconds(&self, name: &str, default_secs: u64) -> Result<Duration, ConfigError> {
        let secs: u64 = self.optional(name, default_secs)?;
        if secs == 0 {
            return Err(invalid(name, "must be greater than 0"));
        }
        Ok(Duration::from_secs(secs))
    }

    /// Optional duration expressed in milliseconds; zero is rejected.
    pub fn millis(&self, name: &str, default_ms: u64) -> Result<Duration, ConfigError> {
        let ms: u64 = self.optional(name, default_ms)?;
        if ms == 0 {
            return Err(invalid(name, "must be greater than 0"));
        }
        Ok(Duration::from_millis(ms))
    }
}

fn parse<T>(name: &str, raw: &str) -> Result<T, ConfigError>
where
    T: FromStr,
    T::Err: Display,
{
    raw.trim()
        .parse()
        .map_err(|e: T::Err| invalid(name, &e.to_string()))
}

fn invalid(name: &str, reason: &str) -> ConfigError {
    ConfigError::Invalid {
        name: name.to_owned(),
        reason: reason.to_owned(),
    }
}

/// Settings shared by every service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommonConfig {
    /// Maximum time given to in-flight requests or jobs after SIGTERM.
    pub shutdown_grace: Duration,
}

impl CommonConfig {
    pub fn from_env(env: &Env) -> Result<Self, ConfigError> {
        Ok(Self {
            shutdown_grace: env.seconds("SHUTDOWN_GRACE_SECS", 30)?,
        })
    }
}

/// A sensitive value (password, connection URL with credentials).
/// Its `Debug` output is redacted, so it never ends up in logs.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The actual value; pass it straight to the library that needs it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(***)")
    }
}

impl FromStr for Secret {
    type Err = std::convert::Infallible;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(s.to_owned()))
    }
}

/// PostgreSQL connection settings of a service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseConfig {
    /// Connection URL of the runtime role (`mlbpp_app`).
    pub url: Secret,
    pub max_connections: u32,
    pub acquire_timeout: Duration,
    /// How long PostgreSQL runs one statement of the service before it
    /// cancels it; `None`: as long as it takes (the worker's jobs).
    pub statement_timeout: Option<Duration>,
}

impl DatabaseConfig {
    pub fn from_env(env: &Env) -> Result<Self, ConfigError> {
        let max_connections: u32 = env.optional("DATABASE_MAX_CONNECTIONS", 10)?;
        if max_connections == 0 {
            return Err(invalid("DATABASE_MAX_CONNECTIONS", "must be greater than 0"));
        }
        Ok(Self {
            url: env.required("DATABASE_URL")?,
            max_connections,
            acquire_timeout: env.seconds("DATABASE_ACQUIRE_TIMEOUT_SECS", 5)?,
            statement_timeout: None,
        })
    }
}

/// Single- or multi-tenant mode (specification §3).
pub fn tenancy_from_env(env: &Env) -> Result<Tenancy, ConfigError> {
    let mode: String = env.optional("TENANCY_MODE", "single".to_owned())?;
    match mode.as_str() {
        "single" => {
            let default_slug: String = env.optional("TENANT_DEFAULT_SLUG", "default".to_owned())?;
            if !domain::tenancy::is_valid_slug(&default_slug) {
                return Err(invalid(
                    "TENANT_DEFAULT_SLUG",
                    "must be 1-63 characters among a-z, 0-9 and -, not starting or ending with -",
                ));
            }
            Ok(Tenancy::Single { default_slug })
        }
        "multi" => {
            let base_domain: String = env.required("TENANT_BASE_DOMAIN")?;
            let base_domain = base_domain.trim_end_matches('.').to_ascii_lowercase();
            if base_domain.is_empty() || base_domain.contains([':', '/', ' ']) {
                return Err(invalid(
                    "TENANT_BASE_DOMAIN",
                    "must be a bare domain such as example.org",
                ));
            }
            Ok(Tenancy::Multi { base_domain })
        }
        _ => Err(invalid("TENANCY_MODE", "must be single or multi")),
    }
}

/// Shared services a service depends on besides PostgreSQL. Each one is
/// optional until the code using it arrives (Valkey: L02, S3: L05); when
/// configured, `/health/ready` checks that it is reachable.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SharedServices {
    /// `host:port` of Valkey, from `VALKEY_URL` (secret: it holds the password).
    pub valkey: Option<String>,
    /// `host:port` of the S3 storage, from `S3_ENDPOINT`.
    pub s3: Option<String>,
}

impl SharedServices {
    pub fn from_env(env: &Env) -> Result<Self, ConfigError> {
        let address = |name: &str| -> Result<Option<String>, ConfigError> {
            match env.get(name)? {
                None => Ok(None),
                Some(url) => crate::health::address_of(&url)
                    .map(Some)
                    .ok_or_else(|| invalid(name, "must be a URL such as scheme://host:port")),
            }
        };
        Ok(Self {
            valkey: address("VALKEY_URL")?,
            s3: address("S3_ENDPOINT")?,
        })
    }

    /// The readiness checks of these services.
    pub fn dependencies(&self) -> Vec<crate::health::Dependency> {
        let mut dependencies = Vec::new();
        if let Some(address) = &self.valkey {
            dependencies.push(crate::health::Dependency::Tcp {
                name: "valkey",
                address: address.clone(),
            });
        }
        if let Some(address) = &self.s3 {
            dependencies.push(crate::health::Dependency::Tcp {
                name: "s3",
                address: address.clone(),
            });
        }
        dependencies
    }
}

/// Default name of the attachments' bucket. Browsers reach it on the
/// application's own origin, under `/<bucket>/` (path-style URLs): the
/// reverse proxy routes that prefix to the storage.
pub const DEFAULT_BUCKET: &str = "mlbpp-attachments";

/// Largest attachment allowed by default (specification §12): 50 MB.
pub const DEFAULT_MAX_ATTACHMENT_BYTES: u64 = 50 * 1024 * 1024;

/// Largest attachment ClamAV scans as a stream (its `StreamMaxLength`).
pub const MAX_SCANNED_BYTES: u64 = 100 * 1024 * 1024;

/// The S3 storage of attachments (L05-US05).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageConfig {
    /// `S3_ENDPOINT`: where the services reach the storage
    /// (`http://seaweedfs:8333`).
    pub endpoint: url::Url,
    /// `S3_BUCKET` (default `mlbpp-attachments`).
    pub bucket: String,
    /// `S3_REGION` (default `us-east-1`): part of the signatures.
    pub region: String,
    /// `S3_ACCESS_KEY` and `S3_SECRET_KEY` (secrets: prefer `_FILE`).
    pub access_key: Secret,
    pub secret_key: Secret,
    /// `ATTACHMENT_MAX_BYTES` (default 50 MB, at most 100 MB, what ClamAV
    /// scans).
    pub max_attachment_bytes: u64,
}

impl StorageConfig {
    /// The storage, if `S3_ENDPOINT` is set; its keys are then required.
    pub fn from_env(env: &Env) -> Result<Option<Self>, ConfigError> {
        let Some(raw) = env.get("S3_ENDPOINT")? else {
            return Ok(None);
        };
        let endpoint = url::Url::parse(&raw)
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
            .ok_or_else(|| invalid("S3_ENDPOINT", "must be a URL such as http://host:port"))?;
        let bucket: String = env.optional("S3_BUCKET", DEFAULT_BUCKET.to_owned())?;
        if !bucket
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            || !(3..=63).contains(&bucket.len())
        {
            return Err(invalid(
                "S3_BUCKET",
                "must be 3 to 63 lowercase letters, digits or hyphens",
            ));
        }
        let max_attachment_bytes: u64 = env.optional("ATTACHMENT_MAX_BYTES", DEFAULT_MAX_ATTACHMENT_BYTES)?;
        if !(1..=MAX_SCANNED_BYTES).contains(&max_attachment_bytes) {
            return Err(invalid(
                "ATTACHMENT_MAX_BYTES",
                "must be between 1 and 104857600 (100 MB, what the antivirus scans)",
            ));
        }
        Ok(Some(Self {
            endpoint,
            bucket,
            region: env.optional("S3_REGION", "us-east-1".to_owned())?,
            access_key: env.required("S3_ACCESS_KEY")?,
            secret_key: env.required("S3_SECRET_KEY")?,
            max_attachment_bytes,
        }))
    }
}

/// Configuration of the `api` service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiConfig {
    pub common: CommonConfig,
    pub bind_addr: SocketAddr,
    pub request_timeout: Duration,
    pub body_limit_bytes: usize,
    pub database: DatabaseConfig,
    /// Owner-role URL; when set, the api applies pending migrations at startup.
    pub migration_url: Option<Secret>,
    pub tenancy: Tenancy,
    pub shared: SharedServices,
    pub telemetry: TelemetryConfig,
    /// `VALKEY_URL`: sessions and rate limits.
    pub valkey: Secret,
    pub public_url: PublicUrl,
    pub sessions: SessionSettings,
    /// First tenant and super admin, created with the migrations.
    pub bootstrap: Option<BootstrapConfig>,
    /// `DATA_ENCRYPTION_KEY` (secret: prefer `_FILE`): 32 random bytes in
    /// base64, encrypting the secrets stored in the database (TOTP, OIDC
    /// client secrets).
    pub data_key: Secret,
    /// `OIDC_ALLOW_HTTP` (default false): accept plain-HTTP OIDC issuers.
    /// Development and tests only.
    pub oidc_allow_http: bool,
    /// `OIDC_ALLOW_PRIVATE_ADDRESSES` (default: with a single tenant only):
    /// identity providers of the internal network. Several tenants: their
    /// admins, who type the addresses, do not run the network.
    pub oidc_allow_private: bool,
    pub imports: ImportSources,
    /// The storage of attachments; without it, attachments answer 503.
    pub storage: Option<StorageConfig>,
    /// `PORTAL_ANONYMOUS_HOURLY_LIMIT` (default 5, 1 to 1000): requests
    /// without an account per hour, per address and per email (L13-US05).
    pub portal_anonymous_hourly_limit: u32,
    /// `PORTAL_RATE_LIMIT_PER_MINUTE` (default 300),
    /// `PORTAL_TENANT_RATE_LIMIT_PER_MINUTE` (default 1000) and
    /// `PORTAL_ADDRESS_RATE_LIMIT_PER_MINUTE` (default 120), 1 to 100,000:
    /// requests a minute to one portal unless it sets its own limit, to all
    /// the portals of a tenant together (L13-US07), and to portals from one
    /// address.
    pub portal_quota: domain::portal_branding::QuotaDefaults,
    /// `API_TOKEN_RATE_LIMIT_PER_MINUTE` (default 600),
    /// `API_USER_RATE_LIMIT_PER_MINUTE` (1200),
    /// `API_ADDRESS_RATE_LIMIT_PER_MINUTE` (300) and
    /// `API_TENANT_RATE_LIMIT_PER_MINUTE` (6000), 1 to 1,000,000: requests a
    /// minute of one API token or OAuth application, of one person's web
    /// sessions, without a valid credential from one address, and of all
    /// the tokens of a tenant that sets no quota (L15-US06).
    pub api_limits: domain::api_quota::ApiLimits,
    /// `HELP_URL` (default [`domain::help::DEFAULT_USER_GUIDE`]): the user
    /// guide of the help menu, `{lang}` and `{version}` replaced (L17-US06).
    pub help_url: String,
}

/// Public address of the front end, used to build the links of emails:
/// `https://planner.example.org`, or with a `{tenant}` placeholder in
/// multi-tenant mode (`https://{tenant}.example.org`). Never taken from the
/// request's Host header, which a client controls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicUrl(String);

impl PublicUrl {
    pub fn from_env(env: &Env, tenancy: &Tenancy) -> Result<Self, ConfigError> {
        let url: String = env.required("PUBLIC_URL")?;
        let url = url.trim_end_matches('/').to_owned();
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(invalid("PUBLIC_URL", "must start with https:// or http://"));
        }
        if matches!(tenancy, Tenancy::Multi { .. }) && !url.contains("{tenant}") {
            return Err(invalid(
                "PUBLIC_URL",
                "multi-tenant mode needs the {tenant} placeholder, e.g. https://{tenant}.example.org",
            ));
        }
        Ok(Self(url))
    }

    /// The front end's address for the tenant `slug`, without trailing slash.
    pub fn for_tenant(&self, slug: &str) -> String {
        self.0.replace("{tenant}", slug)
    }
}

/// Sessions of the web front end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionSettings {
    /// `SESSION_COOKIE_SECURE` (default true): cookies sent over HTTPS only.
    /// Only a development front end served over plain HTTP turns it off.
    pub cookie_secure: bool,
    /// `SESSION_IDLE_MINUTES` (default 480): ends after this time unused.
    pub idle: Duration,
    /// `SESSION_MAX_AGE_HOURS` (default 72): ends this long after sign-in.
    pub max_age: Duration,
}

impl SessionSettings {
    pub fn from_env(env: &Env) -> Result<Self, ConfigError> {
        let idle_minutes: u64 = env.optional("SESSION_IDLE_MINUTES", 480)?;
        let max_age_hours: u64 = env.optional("SESSION_MAX_AGE_HOURS", 72)?;
        if idle_minutes == 0 {
            return Err(invalid("SESSION_IDLE_MINUTES", "must be greater than 0"));
        }
        if max_age_hours == 0 || max_age_hours * 60 < idle_minutes {
            return Err(invalid(
                "SESSION_MAX_AGE_HOURS",
                "must be greater than 0 and not shorter than SESSION_IDLE_MINUTES",
            ));
        }
        Ok(Self {
            cookie_secure: env.optional("SESSION_COOKIE_SECURE", true)?,
            idle: Duration::from_secs(idle_minutes * 60),
            max_age: Duration::from_secs(max_age_hours * 3600),
        })
    }
}

/// SMTP sending of the worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailConfig {
    /// `SMTP_URL` (secret: it may hold credentials).
    pub smtp_url: Secret,
    /// `MAIL_FROM`, e.g. `Planner <noreply@example.org>`.
    pub from: String,
}

impl MailConfig {
    pub fn from_env(env: &Env) -> Result<Self, ConfigError> {
        Ok(Self {
            smtp_url: env.required("SMTP_URL")?,
            from: env.required("MAIL_FROM")?,
        })
    }
}

impl ApiConfig {
    pub fn from_env(env: &Env) -> Result<Self, ConfigError> {
        let body_limit_bytes: usize = env.optional("API_BODY_LIMIT_BYTES", 2 * 1024 * 1024)?;
        if body_limit_bytes == 0 {
            return Err(invalid("API_BODY_LIMIT_BYTES", "must be greater than 0"));
        }
        let tenancy = tenancy_from_env(env)?;
        let single_tenant = matches!(tenancy, Tenancy::Single { .. });
        let portal_anonymous_hourly_limit: u32 = env.optional(
            "PORTAL_ANONYMOUS_HOURLY_LIMIT",
            domain::anonymous_requests::DEFAULT_HOURLY_LIMIT,
        )?;
        if !domain::anonymous_requests::valid_limit(portal_anonymous_hourly_limit) {
            return Err(invalid(
                "PORTAL_ANONYMOUS_HOURLY_LIMIT",
                "must be between 1 and 1000",
            ));
        }
        let mut portal_quota = domain::portal_branding::QuotaDefaults::default();
        for (name, limit) in [
            ("PORTAL_RATE_LIMIT_PER_MINUTE", &mut portal_quota.portal),
            ("PORTAL_TENANT_RATE_LIMIT_PER_MINUTE", &mut portal_quota.tenant),
            ("PORTAL_ADDRESS_RATE_LIMIT_PER_MINUTE", &mut portal_quota.address),
        ] {
            *limit = env.optional(name, *limit)?;
            if !domain::portal_branding::valid_limit(*limit) {
                return Err(invalid(name, "must be between 1 and 100000"));
            }
        }
        let mut api_limits = domain::api_quota::ApiLimits::default();
        for (name, limit) in [
            ("API_TOKEN_RATE_LIMIT_PER_MINUTE", &mut api_limits.token),
            ("API_USER_RATE_LIMIT_PER_MINUTE", &mut api_limits.user),
            ("API_ADDRESS_RATE_LIMIT_PER_MINUTE", &mut api_limits.address),
            ("API_TENANT_RATE_LIMIT_PER_MINUTE", &mut api_limits.tenant),
        ] {
            *limit = env.optional(name, *limit)?;
            if !domain::api_quota::valid_limit(*limit) {
                return Err(invalid(name, "must be between 1 and 1000000"));
            }
        }
        let help_url: String = env.optional("HELP_URL", domain::help::DEFAULT_USER_GUIDE.to_owned())?;
        if !domain::help::valid_template(&help_url) {
            return Err(invalid(
                "HELP_URL",
                "must be an address starting with https:// or http://",
            ));
        }
        Ok(Self {
            common: CommonConfig::from_env(env)?,
            bind_addr: env.required("API_BIND_ADDR")?,
            request_timeout: env.seconds("API_REQUEST_TIMEOUT_SECS", 30)?,
            body_limit_bytes,
            // One statement never holds a request's connection for long.
            database: DatabaseConfig {
                statement_timeout: Some(env.seconds("DATABASE_STATEMENT_TIMEOUT_SECS", 30)?),
                ..DatabaseConfig::from_env(env)?
            },
            migration_url: env.get("DATABASE_MIGRATION_URL")?.map(Secret),
            public_url: PublicUrl::from_env(env, &tenancy)?,
            shared: SharedServices::from_env(env)?,
            telemetry: TelemetryConfig::from_env(env)?,
            valkey: env.required("VALKEY_URL")?,
            sessions: SessionSettings::from_env(env)?,
            bootstrap: BootstrapConfig::from_env(env, &tenancy)?,
            tenancy,
            data_key: env.required("DATA_ENCRYPTION_KEY")?,
            oidc_allow_http: env.optional("OIDC_ALLOW_HTTP", false)?,
            oidc_allow_private: env.optional("OIDC_ALLOW_PRIVATE_ADDRESSES", single_tenant)?,
            imports: ImportSources::from_env(env)?,
            storage: StorageConfig::from_env(env)?,
            portal_anonymous_hourly_limit,
            portal_quota,
            api_limits,
            help_url,
        })
    }
}

/// Configuration of the `api migrate` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrateConfig {
    /// Owner-role URL (`mlbpp_owner`).
    pub migration_url: Secret,
    /// First tenant and super admin, created after the migrations.
    pub bootstrap: Option<BootstrapConfig>,
}

impl MigrateConfig {
    pub fn from_env(env: &Env) -> Result<Self, ConfigError> {
        let migration_url = env.required("DATABASE_MIGRATION_URL")?;
        let bootstrap = match env.get("BOOTSTRAP_ADMIN_EMAIL")? {
            Some(_) => BootstrapConfig::from_env(env, &tenancy_from_env(env)?)?,
            None => None,
        };
        Ok(Self {
            migration_url,
            bootstrap,
        })
    }
}

/// The first tenant and its platform super admin, created once, on the first
/// start (`api migrate`, or `api serve` with `DATABASE_MIGRATION_URL`), when
/// no super admin exists yet. Set by `BOOTSTRAP_ADMIN_EMAIL`; nothing is
/// bootstrapped without it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootstrapConfig {
    /// `BOOTSTRAP_TENANT_SLUG`: in single-tenant mode, `TENANT_DEFAULT_SLUG`
    /// (the only accepted value); required in multi-tenant mode.
    pub tenant_slug: String,
    /// `BOOTSTRAP_TENANT_NAME` (default `Default`).
    pub tenant_name: String,
    /// `BOOTSTRAP_ADMIN_EMAIL`, normalized.
    pub admin_email: String,
    /// `BOOTSTRAP_ADMIN_NAME` (default `Administrator`).
    pub admin_name: String,
    /// `BOOTSTRAP_ADMIN_PASSWORD` (secret: prefer `_FILE`), 12 characters or more.
    pub admin_password: Secret,
}

impl BootstrapConfig {
    pub fn from_env(env: &Env, tenancy: &Tenancy) -> Result<Option<Self>, ConfigError> {
        let Some(raw_email) = env.get("BOOTSTRAP_ADMIN_EMAIL")? else {
            return Ok(None);
        };
        let admin_email = domain::account::normalize_email(&raw_email)
            .ok_or_else(|| invalid("BOOTSTRAP_ADMIN_EMAIL", "must be an email address"))?;
        let tenant_slug = match (tenancy, env.get("BOOTSTRAP_TENANT_SLUG")?) {
            (Tenancy::Single { default_slug }, None) => default_slug.clone(),
            (Tenancy::Single { default_slug }, Some(slug)) if slug != *default_slug => {
                return Err(invalid(
                    "BOOTSTRAP_TENANT_SLUG",
                    "must be TENANT_DEFAULT_SLUG in single-tenant mode (or unset)",
                ));
            }
            (_, Some(slug)) => slug,
            (Tenancy::Multi { .. }, None) => {
                return Err(ConfigError::Missing {
                    name: "BOOTSTRAP_TENANT_SLUG".to_owned(),
                });
            }
        };
        if !domain::tenancy::is_valid_slug(&tenant_slug) {
            return Err(invalid(
                "BOOTSTRAP_TENANT_SLUG",
                "must be 1-63 characters among a-z, 0-9 and -, not starting or ending with -",
            ));
        }
        let admin_password: Secret = env.required("BOOTSTRAP_ADMIN_PASSWORD")?;
        if let Err(errors) =
            domain::account::validate_password("password", admin_password.expose(), &admin_email)
        {
            let reason = match errors.first().map(|e| e.code) {
                Some("too_short") => "must be at least 12 characters",
                Some("too_long") => "must be at most 128 characters",
                _ => "must differ from BOOTSTRAP_ADMIN_EMAIL",
            };
            return Err(invalid("BOOTSTRAP_ADMIN_PASSWORD", reason));
        }
        let tenant_name: String = env.optional("BOOTSTRAP_TENANT_NAME", "Default".to_owned())?;
        let admin_name: String = env.optional("BOOTSTRAP_ADMIN_NAME", "Administrator".to_owned())?;
        if tenant_name.trim().is_empty() || tenant_name.chars().count() > 200 {
            return Err(invalid("BOOTSTRAP_TENANT_NAME", "must be 1 to 200 characters"));
        }
        if domain::account::validate_display_name("name", &admin_name).is_err() {
            return Err(invalid("BOOTSTRAP_ADMIN_NAME", "must be 1 to 200 characters"));
        }
        Ok(Some(Self {
            tenant_slug,
            tenant_name: tenant_name.trim().to_owned(),
            admin_email,
            admin_name: admin_name.trim().to_owned(),
            admin_password,
        }))
    }
}

/// Configuration of the `worker` service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerConfig {
    pub common: CommonConfig,
    /// Pause between two polls of the job queue when it is empty.
    pub poll_interval: Duration,
    /// `AUTOMATION_RUNS_PER_HOUR`: runs of automation rules an organization
    /// gets in an hour.
    pub automation_runs_per_hour: u32,
    /// Address of the health endpoint (the worker serves nothing else).
    pub health_addr: SocketAddr,
    /// The job queue lives in PostgreSQL.
    pub database: DatabaseConfig,
    pub mail: MailConfig,
    pub shared: SharedServices,
    pub telemetry: TelemetryConfig,
    /// `VALKEY_URL`: exports of personal data.
    pub valkey: Secret,
    /// The storage of attachments, scanned and given thumbnails here.
    pub storage: Option<StorageConfig>,
    /// `CLAMAV_ADDR` (`host:port` of clamd): the antivirus of attachments.
    pub clamav: Option<String>,
    /// `PUBLIC_URL`, as the api reads it: links of notification emails.
    /// Without it, emails name the ticket without a link.
    pub public_url: Option<String>,
    /// `DATA_ENCRYPTION_KEY`, as the api reads it: the tokens of the sources
    /// of imports. Without it, the imports wait.
    pub data_key: Option<Secret>,
    pub imports: ImportSources,
}

/// What the connections to the sources of imports may reach besides public
/// HTTPS addresses (`api` and `worker`). Tenant admins type the addresses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportSources {
    /// `IMPORT_ALLOW_HTTP` (default false): development and tests only.
    pub allow_http: bool,
    /// `IMPORT_ALLOW_PRIVATE_ADDRESSES` (default false): sources of the
    /// internal network.
    pub allow_private: bool,
}

impl ImportSources {
    pub fn from_env(env: &Env) -> Result<Self, ConfigError> {
        Ok(Self {
            allow_http: env.optional("IMPORT_ALLOW_HTTP", false)?,
            allow_private: env.optional("IMPORT_ALLOW_PRIVATE_ADDRESSES", false)?,
        })
    }

    pub const fn outbound(self) -> crate::http_client::Outbound {
        crate::http_client::Outbound {
            allow_http: self.allow_http,
            allow_private: self.allow_private,
        }
    }
}

/// Default address of the worker's health endpoint.
pub const WORKER_HEALTH_ADDR: &str = "0.0.0.0:8081";

impl WorkerConfig {
    pub fn from_env(env: &Env) -> Result<Self, ConfigError> {
        Ok(Self {
            common: CommonConfig::from_env(env)?,
            poll_interval: env.millis("WORKER_POLL_INTERVAL_MS", 1000)?,
            automation_runs_per_hour: env.optional(
                "AUTOMATION_RUNS_PER_HOUR",
                domain::automation::DEFAULT_RUNS_PER_HOUR,
            )?,
            health_addr: worker_health_addr(env)?,
            database: DatabaseConfig::from_env(env)?,
            mail: MailConfig::from_env(env)?,
            shared: SharedServices::from_env(env)?,
            telemetry: TelemetryConfig::from_env(env)?,
            valkey: env.required("VALKEY_URL")?,
            storage: StorageConfig::from_env(env)?,
            clamav: env.get("CLAMAV_ADDR")?,
            public_url: env
                .get("PUBLIC_URL")?
                .map(|url| url.trim_end_matches('/').to_owned()),
            data_key: env.get("DATA_ENCRYPTION_KEY")?.map(Secret),
            imports: ImportSources::from_env(env)?,
        })
    }
}

/// `WORKER_HEALTH_ADDR`, also read alone by `worker healthcheck`.
pub fn worker_health_addr(env: &Env) -> Result<SocketAddr, ConfigError> {
    let raw = env.get("WORKER_HEALTH_ADDR")?;
    parse("WORKER_HEALTH_ADDR", raw.as_deref().unwrap_or(WORKER_HEALTH_ADDR))
}

/// Configuration of the `mcp` service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpConfig {
    pub common: CommonConfig,
    pub bind_addr: SocketAddr,
    /// Base URL of the public API the MCP server calls, e.g. `http://api:8080`.
    pub api_base_url: String,
    pub telemetry: TelemetryConfig,
}

impl McpConfig {
    pub fn from_env(env: &Env) -> Result<Self, ConfigError> {
        let api_base_url: String = env.required("MCP_API_BASE_URL")?;
        if !(api_base_url.starts_with("http://") || api_base_url.starts_with("https://")) {
            return Err(invalid("MCP_API_BASE_URL", "must start with http:// or https://"));
        }
        Ok(Self {
            common: CommonConfig::from_env(env)?,
            bind_addr: env.required("MCP_BIND_ADDR")?,
            api_base_url: api_base_url.trim_end_matches('/').to_owned(),
            telemetry: TelemetryConfig::from_env(env)?,
        })
    }
}

/// Format of the log lines on standard output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    /// One JSON object per line (production, log collectors).
    Json,
    /// Human-readable lines (development).
    Text,
}

/// Logs, traces and metrics of a service (see `crate::telemetry`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelemetryConfig {
    /// `LOG_FORMAT`: `json` (default) or `text`.
    pub log_format: LogFormat,
    /// `OTEL_EXPORTER_OTLP_ENDPOINT`, e.g. `http://alloy:4318`: base URL of
    /// an OpenTelemetry collector (OTLP over HTTP). Traces and metrics are
    /// exported only when it is set.
    pub otlp_endpoint: Option<String>,
}

impl TelemetryConfig {
    pub fn from_env(env: &Env) -> Result<Self, ConfigError> {
        let log_format = match env.optional("LOG_FORMAT", "json".to_owned())?.as_str() {
            "json" => LogFormat::Json,
            "text" => LogFormat::Text,
            _ => return Err(invalid("LOG_FORMAT", "must be json or text")),
        };
        let otlp_endpoint = match env.get("OTEL_EXPORTER_OTLP_ENDPOINT")? {
            None => None,
            // Exports go to a collector of the same network (Alloy), in plain
            // HTTP; a remote backend is reached through that collector.
            Some(url) if url.starts_with("http://") => Some(url.trim_end_matches('/').to_owned()),
            Some(_) => {
                return Err(invalid(
                    "OTEL_EXPORTER_OTLP_ENDPOINT",
                    "must be an http:// URL of a collector on the same network, such as http://alloy:4318",
                ));
            }
        };
        Ok(Self {
            log_format,
            otlp_endpoint,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn missing_required_variable_names_it() {
        let err = ApiConfig::from_env(&Env::default()).unwrap_err();
        assert!(matches!(&err, ConfigError::Missing { name } if name == "API_BIND_ADDR"));
        assert_eq!(
            err.to_string(),
            "missing required environment variable API_BIND_ADDR"
        );
    }

    #[test]
    fn empty_value_counts_as_missing() {
        let env = Env::from_pairs([("API_BIND_ADDR", "")]);
        assert!(matches!(
            ApiConfig::from_env(&env),
            Err(ConfigError::Missing { .. })
        ));
    }

    #[test]
    fn malformed_value_is_rejected_with_its_name() {
        let env = Env::from_pairs([("API_BIND_ADDR", "not-an-address")]);
        let err = ApiConfig::from_env(&env).unwrap_err();
        assert!(matches!(&err, ConfigError::Invalid { name, .. } if name == "API_BIND_ADDR"));
        assert!(err.to_string().contains("API_BIND_ADDR"));
    }

    // Fake credentials, test only.
    const DB_URL: &str = "postgres://mlbpp_app:secret@db/mlbpp"; // gitleaks:allow
    const VALKEY_URL: &str = "redis://valkey:6379";

    /// `pairs` plus the other variables the api requires.
    fn api_required<'a, const N: usize>(pairs: [(&'a str, &'a str); N]) -> Vec<(&'a str, &'a str)> {
        let mut all = pairs.to_vec();
        all.extend([
            ("VALKEY_URL", VALKEY_URL),
            ("PUBLIC_URL", "https://planner.example.org/"),
            (
                "DATA_ENCRYPTION_KEY",
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
            ),
        ]);
        all
    }
    const OWNER_URL: &str = "postgres://mlbpp_owner:hunter2@db/mlbpp"; // gitleaks:allow

    #[test]
    fn defaults_apply_when_optional_values_are_absent() {
        let env = Env::from_pairs(api_required([
            ("API_BIND_ADDR", "0.0.0.0:8080"),
            ("DATABASE_URL", DB_URL),
        ]));
        let cfg = ApiConfig::from_env(&env).unwrap();
        assert_eq!(cfg.bind_addr, "0.0.0.0:8080".parse().unwrap());
        assert_eq!(cfg.request_timeout, Duration::from_secs(30));
        assert_eq!(cfg.body_limit_bytes, 2 * 1024 * 1024);
        assert_eq!(cfg.common.shutdown_grace, Duration::from_secs(30));
        assert_eq!(cfg.database.url.expose(), DB_URL);
        assert_eq!(cfg.database.max_connections, 10);
        assert_eq!(cfg.database.acquire_timeout, Duration::from_secs(5));
        assert_eq!(cfg.database.statement_timeout, Some(Duration::from_secs(30)));
        assert_eq!(cfg.migration_url, None);
        assert_eq!(
            cfg.tenancy,
            Tenancy::Single {
                default_slug: "default".to_owned()
            }
        );
        assert_eq!(cfg.portal_anonymous_hourly_limit, 5);
        assert_eq!(
            cfg.portal_quota,
            domain::portal_branding::QuotaDefaults {
                portal: 300,
                tenant: 1000,
                address: 120,
            }
        );
    }

    #[test]
    fn the_api_rate_limits_default_and_are_between_1_and_1000000() {
        let with = |name: &'static str, value: &'static str| {
            Env::from_pairs(api_required([
                ("API_BIND_ADDR", "0.0.0.0:8080"),
                ("DATABASE_URL", DB_URL),
                (name, value),
            ]))
        };
        let cfg = ApiConfig::from_env(&with("API_TOKEN_RATE_LIMIT_PER_MINUTE", "50")).unwrap();
        assert_eq!(
            cfg.api_limits,
            domain::api_quota::ApiLimits {
                token: 50,
                ..domain::api_quota::ApiLimits::default()
            }
        );
        let cfg = ApiConfig::from_env(&with("API_TENANT_RATE_LIMIT_PER_MINUTE", "1000000")).unwrap();
        assert_eq!(cfg.api_limits.tenant, 1_000_000);
        assert_eq!(cfg.api_limits.user, 1_200);
        assert_eq!(cfg.api_limits.address, 300);
        for name in [
            "API_TOKEN_RATE_LIMIT_PER_MINUTE",
            "API_USER_RATE_LIMIT_PER_MINUTE",
            "API_ADDRESS_RATE_LIMIT_PER_MINUTE",
            "API_TENANT_RATE_LIMIT_PER_MINUTE",
        ] {
            for value in ["0", "1000001", "many"] {
                let err = ApiConfig::from_env(&with(name, value)).unwrap_err();
                assert!(
                    matches!(&err, ConfigError::Invalid { name: n, .. } if n == name),
                    "{name}={value}: {err:?}"
                );
            }
        }
    }

    #[test]
    fn the_help_url_defaults_to_the_guide_on_github_and_must_be_an_address() {
        let with = |pairs: &[(&'static str, &'static str)]| {
            let mut all = api_required([("API_BIND_ADDR", "0.0.0.0:8080"), ("DATABASE_URL", DB_URL)]);
            all.extend_from_slice(pairs);
            Env::from_pairs(all)
        };
        let cfg = ApiConfig::from_env(&with(&[])).unwrap();
        assert_eq!(cfg.help_url, domain::help::DEFAULT_USER_GUIDE);
        let cfg = ApiConfig::from_env(&with(&[(
            "HELP_URL",
            "https://intranet.example.org/guide/{lang}/",
        )]))
        .unwrap();
        assert_eq!(cfg.help_url, "https://intranet.example.org/guide/{lang}/");
        for value in ["/guide", "javascript:alert(1)", "https://intranet/my guide"] {
            let err = ApiConfig::from_env(&with(&[("HELP_URL", value)])).unwrap_err();
            assert!(
                matches!(&err, ConfigError::Invalid { name, .. } if name == "HELP_URL"),
                "{value}: {err:?}"
            );
        }
    }

    #[test]
    fn the_portal_quotas_are_between_1_and_100000() {
        let with = |name: &'static str, value: &'static str| {
            Env::from_pairs(api_required([
                ("API_BIND_ADDR", "0.0.0.0:8080"),
                ("DATABASE_URL", DB_URL),
                (name, value),
            ]))
        };
        let cfg = ApiConfig::from_env(&with("PORTAL_RATE_LIMIT_PER_MINUTE", "50")).unwrap();
        assert_eq!(cfg.portal_quota.portal, 50);
        assert_eq!(cfg.portal_quota.tenant, 1000);
        let cfg = ApiConfig::from_env(&with("PORTAL_TENANT_RATE_LIMIT_PER_MINUTE", "100000")).unwrap();
        assert_eq!(cfg.portal_quota.tenant, 100_000);
        assert_eq!(cfg.portal_quota.address, 120);
        let cfg = ApiConfig::from_env(&with("PORTAL_ADDRESS_RATE_LIMIT_PER_MINUTE", "40")).unwrap();
        assert_eq!(cfg.portal_quota.address, 40);
        for name in [
            "PORTAL_RATE_LIMIT_PER_MINUTE",
            "PORTAL_TENANT_RATE_LIMIT_PER_MINUTE",
            "PORTAL_ADDRESS_RATE_LIMIT_PER_MINUTE",
        ] {
            for value in ["0", "100001", "many"] {
                let err = ApiConfig::from_env(&with(name, value)).unwrap_err();
                assert!(
                    matches!(&err, ConfigError::Invalid { name: n, .. } if n == name),
                    "{name}={value}: {err:?}"
                );
            }
        }
    }

    #[test]
    fn the_anonymous_portal_limit_is_between_1_and_1000() {
        let with = |value: &'static str| {
            Env::from_pairs(api_required([
                ("API_BIND_ADDR", "0.0.0.0:8080"),
                ("DATABASE_URL", DB_URL),
                ("PORTAL_ANONYMOUS_HOURLY_LIMIT", value),
            ]))
        };
        let cfg = ApiConfig::from_env(&with("20")).unwrap();
        assert_eq!(cfg.portal_anonymous_hourly_limit, 20);
        for value in ["0", "1001", "many"] {
            let err = ApiConfig::from_env(&with(value)).unwrap_err();
            assert!(
                matches!(&err, ConfigError::Invalid { name, .. } if name == "PORTAL_ANONYMOUS_HOURLY_LIMIT"),
                "{value}: {err:?}"
            );
        }
    }

    #[test]
    fn imports_reach_public_https_addresses_only_unless_told_otherwise() {
        let closed = ImportSources::from_env(&Env::from_pairs([("API_BIND_ADDR", "x")])).unwrap();
        assert_eq!(closed, ImportSources::default());
        assert!(!closed.outbound().allow_http && !closed.outbound().allow_private);

        // The worker has the same settings, and the key of the tokens.
        let worker = WorkerConfig::from_env(&Env::from_pairs(worker_required([]))).unwrap();
        assert_eq!(worker.imports, ImportSources::default());
        assert!(worker.data_key.is_none());
        let worker = WorkerConfig::from_env(&Env::from_pairs(worker_required([
            ("IMPORT_ALLOW_HTTP", "true"),
            ("IMPORT_ALLOW_PRIVATE_ADDRESSES", "true"),
            ("DATA_ENCRYPTION_KEY", "hunter2"),
        ])))
        .unwrap();
        assert!(worker.imports.allow_http && worker.imports.allow_private);
        assert!(worker.data_key.is_some());
        assert!(!format!("{worker:?}").contains("hunter2"));
    }

    #[test]
    fn api_requires_a_database_url() {
        let env = Env::from_pairs([("API_BIND_ADDR", "0.0.0.0:8080")]);
        let err = ApiConfig::from_env(&env).unwrap_err();
        assert!(matches!(&err, ConfigError::Missing { name } if name == "DATABASE_URL"));
    }

    #[test]
    fn secrets_are_redacted_in_debug_output() {
        let env = Env::from_pairs(api_required([
            ("API_BIND_ADDR", "0.0.0.0:8080"),
            ("DATABASE_URL", DB_URL),
            ("DATABASE_MIGRATION_URL", OWNER_URL),
        ]));
        let debug = format!("{:?}", ApiConfig::from_env(&env).unwrap());
        assert!(!debug.contains("secret") && !debug.contains("hunter2"), "{debug}");
        assert!(debug.contains("Secret(***)"));
    }

    #[test]
    fn multi_tenancy_requires_a_base_domain() {
        let env = Env::from_pairs([("TENANCY_MODE", "multi")]);
        let err = tenancy_from_env(&env).unwrap_err();
        assert!(matches!(&err, ConfigError::Missing { name } if name == "TENANT_BASE_DOMAIN"));

        let env = Env::from_pairs([("TENANCY_MODE", "multi"), ("TENANT_BASE_DOMAIN", "Example.ORG.")]);
        assert_eq!(
            tenancy_from_env(&env).unwrap(),
            Tenancy::Multi {
                base_domain: "example.org".to_owned()
            }
        );

        let env = Env::from_pairs([
            ("TENANCY_MODE", "multi"),
            ("TENANT_BASE_DOMAIN", "https://example.org"),
        ]);
        assert!(matches!(tenancy_from_env(&env), Err(ConfigError::Invalid { .. })));
    }

    #[test]
    fn tenancy_mode_and_default_slug_are_validated() {
        let env = Env::from_pairs([("TENANCY_MODE", "both")]);
        let err = tenancy_from_env(&env).unwrap_err();
        assert!(matches!(&err, ConfigError::Invalid { name, .. } if name == "TENANCY_MODE"));

        let env = Env::from_pairs([("TENANT_DEFAULT_SLUG", "Not Valid")]);
        let err = tenancy_from_env(&env).unwrap_err();
        assert!(matches!(&err, ConfigError::Invalid { name, .. } if name == "TENANT_DEFAULT_SLUG"));
    }

    #[test]
    fn migrate_command_requires_the_owner_url() {
        let err = MigrateConfig::from_env(&Env::default()).unwrap_err();
        assert!(matches!(&err, ConfigError::Missing { name } if name == "DATABASE_MIGRATION_URL"));
    }

    #[test]
    fn zero_durations_and_limits_are_rejected() {
        for (name, value) in [
            ("API_REQUEST_TIMEOUT_SECS", "0"),
            ("API_BODY_LIMIT_BYTES", "0"),
            ("SHUTDOWN_GRACE_SECS", "0"),
            ("DATABASE_MAX_CONNECTIONS", "0"),
            ("DATABASE_ACQUIRE_TIMEOUT_SECS", "0"),
        ] {
            let env = Env::from_pairs([
                ("API_BIND_ADDR", "127.0.0.1:1"),
                ("DATABASE_URL", DB_URL),
                (name, value),
            ]);
            let err = ApiConfig::from_env(&env).unwrap_err();
            assert!(
                matches!(&err, ConfigError::Invalid { name: n, .. } if n == name),
                "{name}"
            );
        }
    }

    #[test]
    fn value_can_come_from_a_mounted_file() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        writeln!(file, "127.0.0.1:9000").unwrap();
        let env = Env::from_pairs(api_required([
            ("API_BIND_ADDR_FILE", file.path().to_str().unwrap()),
            ("DATABASE_URL", DB_URL),
        ]));
        let cfg = ApiConfig::from_env(&env).unwrap();
        assert_eq!(cfg.bind_addr, "127.0.0.1:9000".parse().unwrap());
    }

    #[test]
    fn unreadable_file_is_reported_with_variable_and_path() {
        let env = Env::from_pairs([("API_BIND_ADDR_FILE", "/nonexistent/secret")]);
        let err = ApiConfig::from_env(&env).unwrap_err();
        assert!(matches!(&err, ConfigError::File { name, .. } if name == "API_BIND_ADDR"));
        assert!(err.to_string().contains("/nonexistent/secret"));
    }

    #[test]
    fn direct_value_and_file_together_are_a_conflict() {
        let env = Env::from_pairs([("API_BIND_ADDR", "127.0.0.1:1"), ("API_BIND_ADDR_FILE", "/tmp/x")]);
        assert!(matches!(
            ApiConfig::from_env(&env),
            Err(ConfigError::Conflict { .. })
        ));
    }

    #[test]
    fn worker_config_has_defaults_and_validates() {
        let cfg = WorkerConfig::from_env(&Env::from_pairs(worker_required([]))).unwrap();
        assert_eq!(cfg.poll_interval, Duration::from_millis(1000));
        assert_eq!(cfg.automation_runs_per_hour, 2_000);
        assert_eq!(cfg.health_addr, "0.0.0.0:8081".parse().unwrap());
        let custom = Env::from_pairs(worker_required([("WORKER_HEALTH_ADDR", "127.0.0.1:9100")]));
        assert_eq!(
            WorkerConfig::from_env(&custom).unwrap().health_addr,
            "127.0.0.1:9100".parse().unwrap()
        );
        let bad = Env::from_pairs(worker_required([("WORKER_HEALTH_ADDR", "nowhere")]));
        assert!(matches!(
            WorkerConfig::from_env(&bad),
            Err(ConfigError::Invalid { name, .. }) if name == "WORKER_HEALTH_ADDR"
        ));
        let env = Env::from_pairs([("WORKER_POLL_INTERVAL_MS", "abc")]);
        assert!(matches!(
            WorkerConfig::from_env(&env),
            Err(ConfigError::Invalid { .. })
        ));
    }

    #[test]
    fn telemetry_defaults_to_json_logs_without_export() {
        let cfg = TelemetryConfig::from_env(&Env::default()).unwrap();
        assert_eq!(cfg.log_format, LogFormat::Json);
        assert_eq!(cfg.otlp_endpoint, None);

        let text = Env::from_pairs([
            ("LOG_FORMAT", "text"),
            ("OTEL_EXPORTER_OTLP_ENDPOINT", "http://alloy:4318/"),
        ]);
        let cfg = TelemetryConfig::from_env(&text).unwrap();
        assert_eq!(cfg.log_format, LogFormat::Text);
        assert_eq!(cfg.otlp_endpoint.as_deref(), Some("http://alloy:4318"));
    }

    #[test]
    fn telemetry_settings_are_validated() {
        let bad_format = Env::from_pairs([("LOG_FORMAT", "xml")]);
        assert!(matches!(
            TelemetryConfig::from_env(&bad_format),
            Err(ConfigError::Invalid { name, .. }) if name == "LOG_FORMAT"
        ));
        let tls = Env::from_pairs([("OTEL_EXPORTER_OTLP_ENDPOINT", "https://otlp.example.org")]);
        assert!(matches!(
            TelemetryConfig::from_env(&tls),
            Err(ConfigError::Invalid { name, .. }) if name == "OTEL_EXPORTER_OTLP_ENDPOINT"
        ));
    }

    #[test]
    fn shared_services_are_optional_and_reduced_to_addresses() {
        assert_eq!(
            SharedServices::from_env(&Env::default()).unwrap(),
            SharedServices::default()
        );
        assert!(SharedServices::default().dependencies().is_empty());

        let both = Env::from_pairs([
            ("VALKEY_URL", "redis://:pw@valkey:6379/0"), // gitleaks:allow (fake test password)
            ("S3_ENDPOINT", "http://seaweedfs:8333"),
        ]);
        let shared = SharedServices::from_env(&both).unwrap();
        assert_eq!(
            shared.valkey.as_deref(),
            Some("valkey:6379"),
            "the password is dropped"
        );
        assert_eq!(shared.s3.as_deref(), Some("seaweedfs:8333"));
        let names: Vec<_> = shared
            .dependencies()
            .iter()
            .map(crate::health::Dependency::name)
            .collect();
        assert_eq!(names, ["valkey", "s3"]);

        let bad = Env::from_pairs([("S3_ENDPOINT", "seaweedfs:8333")]);
        assert!(matches!(
            SharedServices::from_env(&bad),
            Err(ConfigError::Invalid { name, .. }) if name == "S3_ENDPOINT"
        ));
    }

    #[test]
    fn worker_requires_its_database_and_mail_settings() {
        let cfg = WorkerConfig::from_env(&Env::from_pairs(worker_required([]))).unwrap();
        assert_eq!(cfg.database.url.expose(), DB_URL);
        assert_eq!(cfg.mail.from, "Planner <noreply@example.org>");
        for missing in ["DATABASE_URL", "SMTP_URL", "MAIL_FROM"] {
            let pairs: Vec<_> = worker_required([])
                .into_iter()
                .filter(|(k, _)| *k != missing)
                .collect();
            assert!(
                matches!(WorkerConfig::from_env(&Env::from_pairs(pairs)), Err(ConfigError::Missing { name }) if name == missing),
                "{missing}"
            );
        }
    }

    /// `pairs` plus the variables the worker requires.
    fn worker_required<'a, const N: usize>(pairs: [(&'a str, &'a str); N]) -> Vec<(&'a str, &'a str)> {
        let mut all = pairs.to_vec();
        all.extend([
            ("DATABASE_URL", DB_URL),
            ("SMTP_URL", "smtp://mailpit:1025"),
            ("MAIL_FROM", "Planner <noreply@example.org>"),
            ("VALKEY_URL", VALKEY_URL),
        ]);
        all
    }

    #[test]
    fn bootstrap_is_off_without_an_admin_email() {
        let single = Tenancy::Single {
            default_slug: "default".to_owned(),
        };
        assert_eq!(BootstrapConfig::from_env(&Env::default(), &single).unwrap(), None);
    }

    #[test]
    fn bootstrap_takes_the_default_tenant_in_single_mode() {
        let single = Tenancy::Single {
            default_slug: "default".to_owned(),
        };
        let env = Env::from_pairs([
            ("BOOTSTRAP_ADMIN_EMAIL", " Root@Example.org "),
            ("BOOTSTRAP_ADMIN_PASSWORD", "a long enough passphrase"),
        ]);
        let cfg = BootstrapConfig::from_env(&env, &single).unwrap().unwrap();
        assert_eq!(cfg.tenant_slug, "default");
        assert_eq!(cfg.tenant_name, "Default");
        assert_eq!(cfg.admin_email, "root@example.org");
        assert_eq!(cfg.admin_name, "Administrator");
        assert_eq!(cfg.admin_password.expose(), "a long enough passphrase");

        let other = Env::from_pairs([
            ("BOOTSTRAP_ADMIN_EMAIL", "root@example.org"),
            ("BOOTSTRAP_ADMIN_PASSWORD", "a long enough passphrase"),
            ("BOOTSTRAP_TENANT_SLUG", "acme"),
        ]);
        assert!(matches!(
            BootstrapConfig::from_env(&other, &single),
            Err(ConfigError::Invalid { name, .. }) if name == "BOOTSTRAP_TENANT_SLUG"
        ));
    }

    #[test]
    fn bootstrap_needs_a_tenant_slug_in_multi_mode_and_a_strong_password() {
        let multi = Tenancy::Multi {
            base_domain: "example.org".to_owned(),
        };
        let base = [
            ("BOOTSTRAP_ADMIN_EMAIL", "root@example.org"),
            ("BOOTSTRAP_ADMIN_PASSWORD", "a long enough passphrase"),
        ];
        assert!(matches!(
            BootstrapConfig::from_env(&Env::from_pairs(base), &multi),
            Err(ConfigError::Missing { name }) if name == "BOOTSTRAP_TENANT_SLUG"
        ));
        let mut with_slug = base.to_vec();
        with_slug.push(("BOOTSTRAP_TENANT_SLUG", "acme"));
        with_slug.push(("BOOTSTRAP_TENANT_NAME", "Acme Industrie"));
        let cfg = BootstrapConfig::from_env(&Env::from_pairs(with_slug), &multi)
            .unwrap()
            .unwrap();
        assert_eq!(
            (cfg.tenant_slug.as_str(), cfg.tenant_name.as_str()),
            ("acme", "Acme Industrie")
        );

        for (name, value) in [
            ("BOOTSTRAP_ADMIN_PASSWORD", "short"),
            ("BOOTSTRAP_ADMIN_PASSWORD", "root@example.org"),
            ("BOOTSTRAP_ADMIN_EMAIL", "not an email"),
            ("BOOTSTRAP_TENANT_SLUG", "Not A Slug"),
        ] {
            // The valid settings, with `name` replaced by `value`.
            let mut env: Vec<(&str, &str)> = vec![
                ("BOOTSTRAP_ADMIN_EMAIL", "root@example.org"),
                ("BOOTSTRAP_ADMIN_PASSWORD", "a long enough passphrase"),
                ("BOOTSTRAP_TENANT_SLUG", "acme"),
            ];
            env.retain(|(n, _)| *n != name);
            env.push((name, value));
            let result = BootstrapConfig::from_env(&Env::from_pairs(env), &multi);
            assert!(
                matches!(&result, Err(ConfigError::Invalid { name: n, .. }) if n == name),
                "{name}={value}: {result:?}"
            );
        }
        let no_password = Env::from_pairs([
            ("BOOTSTRAP_ADMIN_EMAIL", "root@example.org"),
            ("BOOTSTRAP_TENANT_SLUG", "acme"),
        ]);
        assert!(matches!(
            BootstrapConfig::from_env(&no_password, &multi),
            Err(ConfigError::Missing { name }) if name == "BOOTSTRAP_ADMIN_PASSWORD"
        ));
    }

    #[test]
    fn migrate_reads_the_bootstrap_with_the_tenancy() {
        let env = Env::from_pairs([
            ("DATABASE_MIGRATION_URL", OWNER_URL),
            ("BOOTSTRAP_ADMIN_EMAIL", "root@example.org"),
            ("BOOTSTRAP_ADMIN_PASSWORD", "a long enough passphrase"),
            ("TENANT_DEFAULT_SLUG", "planner"),
        ]);
        let cfg = MigrateConfig::from_env(&env).unwrap();
        assert_eq!(cfg.bootstrap.unwrap().tenant_slug, "planner");
        let plain = Env::from_pairs([("DATABASE_MIGRATION_URL", OWNER_URL)]);
        assert_eq!(MigrateConfig::from_env(&plain).unwrap().bootstrap, None);
    }

    #[test]
    fn public_url_builds_tenant_addresses() {
        let single = Tenancy::Single {
            default_slug: "default".to_owned(),
        };
        let multi = Tenancy::Multi {
            base_domain: "example.org".to_owned(),
        };
        let url = PublicUrl::from_env(
            &Env::from_pairs([("PUBLIC_URL", "https://planner.example.org/")]),
            &single,
        )
        .unwrap();
        assert_eq!(url.for_tenant("default"), "https://planner.example.org");
        let url = PublicUrl::from_env(
            &Env::from_pairs([("PUBLIC_URL", "https://{tenant}.example.org")]),
            &multi,
        )
        .unwrap();
        assert_eq!(url.for_tenant("acme"), "https://acme.example.org");

        let no_placeholder = Env::from_pairs([("PUBLIC_URL", "https://planner.example.org")]);
        assert!(matches!(
            PublicUrl::from_env(&no_placeholder, &multi),
            Err(ConfigError::Invalid { .. })
        ));
        let no_scheme = Env::from_pairs([("PUBLIC_URL", "planner.example.org")]);
        assert!(matches!(
            PublicUrl::from_env(&no_scheme, &single),
            Err(ConfigError::Invalid { .. })
        ));
        assert!(matches!(
            PublicUrl::from_env(&Env::default(), &single),
            Err(ConfigError::Missing { .. })
        ));
    }

    #[test]
    fn session_settings_have_defaults_and_are_validated() {
        let cfg = SessionSettings::from_env(&Env::default()).unwrap();
        assert!(cfg.cookie_secure);
        assert_eq!(cfg.idle, Duration::from_secs(8 * 3600));
        assert_eq!(cfg.max_age, Duration::from_secs(3 * 24 * 3600));
        let dev = Env::from_pairs([("SESSION_COOKIE_SECURE", "false"), ("SESSION_IDLE_MINUTES", "30")]);
        let cfg = SessionSettings::from_env(&dev).unwrap();
        assert!(!cfg.cookie_secure);
        assert_eq!(cfg.idle, Duration::from_secs(1800));
        for (name, value) in [("SESSION_IDLE_MINUTES", "0"), ("SESSION_MAX_AGE_HOURS", "0")] {
            assert!(
                SessionSettings::from_env(&Env::from_pairs([(name, value)])).is_err(),
                "{name}"
            );
        }
        let shorter = Env::from_pairs([("SESSION_IDLE_MINUTES", "600"), ("SESSION_MAX_AGE_HOURS", "1")]);
        assert!(SessionSettings::from_env(&shorter).is_err());
    }

    #[test]
    fn mcp_config_requires_an_http_base_url() {
        let ok = Env::from_pairs([
            ("MCP_BIND_ADDR", "0.0.0.0:8090"),
            ("MCP_API_BASE_URL", "http://api:8080/"),
        ]);
        assert_eq!(McpConfig::from_env(&ok).unwrap().api_base_url, "http://api:8080");

        let bad = Env::from_pairs([
            ("MCP_BIND_ADDR", "0.0.0.0:8090"),
            ("MCP_API_BASE_URL", "api:8080"),
        ]);
        let err = McpConfig::from_env(&bad).unwrap_err();
        assert!(matches!(&err, ConfigError::Invalid { name, .. } if name == "MCP_API_BASE_URL"));

        let no_api = Env::from_pairs([("MCP_BIND_ADDR", "0.0.0.0:8090")]);
        let err = McpConfig::from_env(&no_api).unwrap_err();
        assert!(matches!(&err, ConfigError::Missing { name } if name == "MCP_API_BASE_URL"));
        let no_bind = Env::from_pairs([("MCP_API_BASE_URL", "http://api:8080")]);
        let err = McpConfig::from_env(&no_bind).unwrap_err();
        assert!(matches!(&err, ConfigError::Missing { name } if name == "MCP_BIND_ADDR"));
        let bad_bind = Env::from_pairs([
            ("MCP_BIND_ADDR", "everywhere"),
            ("MCP_API_BASE_URL", "http://api:8080"),
        ]);
        assert!(matches!(
            McpConfig::from_env(&bad_bind).unwrap_err(),
            ConfigError::Invalid { name, .. } if name == "MCP_BIND_ADDR"
        ));
    }

    #[test]
    fn storage_is_optional_and_needs_its_keys_once_configured() {
        assert_eq!(StorageConfig::from_env(&Env::default()).unwrap(), None);
        let only_endpoint = Env::from_pairs([("S3_ENDPOINT", "http://seaweedfs:8333")]);
        let err = StorageConfig::from_env(&only_endpoint).unwrap_err();
        assert!(matches!(&err, ConfigError::Missing { name } if name == "S3_ACCESS_KEY"));
        let env = |extra: &[(&str, &str)]| {
            let mut pairs = vec![
                ("S3_ENDPOINT", "http://seaweedfs:8333"),
                ("S3_ACCESS_KEY", "key"),
                ("S3_SECRET_KEY", "s3cr3t-value"),
            ];
            pairs.extend_from_slice(extra);
            Env::from_pairs(pairs)
        };
        let storage = StorageConfig::from_env(&env(&[])).unwrap().unwrap();
        assert_eq!(
            (
                storage.bucket.as_str(),
                storage.region.as_str(),
                storage.max_attachment_bytes
            ),
            ("mlbpp-attachments", "us-east-1", 50 * 1024 * 1024)
        );
        assert!(
            !format!("{storage:?}").contains("s3cr3t-value"),
            "the keys stay out of the logs"
        );
        let custom = StorageConfig::from_env(&env(&[
            ("S3_BUCKET", "files-2"),
            ("ATTACHMENT_MAX_BYTES", "1048576"),
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(
            (custom.bucket.as_str(), custom.max_attachment_bytes),
            ("files-2", 1_048_576)
        );
        for (name, value) in [
            ("S3_ENDPOINT", "seaweedfs:8333"),
            ("S3_BUCKET", "Files"),
            ("ATTACHMENT_MAX_BYTES", "0"),
            ("ATTACHMENT_MAX_BYTES", "104857601"),
        ] {
            let mut pairs = vec![
                ("S3_ENDPOINT", "http://seaweedfs:8333"),
                ("S3_ACCESS_KEY", "key"),
                ("S3_SECRET_KEY", "secret"),
            ];
            pairs.retain(|(n, _)| *n != name);
            pairs.push((name, value));
            let err = StorageConfig::from_env(&Env::from_pairs(pairs)).unwrap_err();
            assert!(
                matches!(&err, ConfigError::Invalid { name: n, .. } if n == name),
                "{name}={value}: {err}"
            );
        }
    }
}
