//! Personal API tokens and the scopes of the public API (specification §15,
//! L15-US01 and L15-US02).
//!
//! - A token belongs to one member of one tenant. It carries a name, some
//!   [`Scope`]s and an expiry date, mandatory and at most the tenant's
//!   maximum ([`DEFAULT_MAX_LIFETIME_DAYS`] days unless its admin changed
//!   it) ahead. It acts with exactly its owner's permissions, narrowed to its
//!   scopes: a call needs both.
//! - Every operation of the API declares what a token needs to call it: a
//!   scope, any token at all, or a session of the web front end (account
//!   security, the tokens themselves). A cookie session is never restricted
//!   by scopes.
//! - Its value, `mlbpp_pat_` then a lookup id then the secret, is shown once;
//!   only a hash of the secret is stored ([`parse_token`]).

use crate::account::{AccountType, TenantRole};
use crate::dates::Date;
use crate::validation::{FieldError, Violations};

/// Longest token name, in characters.
pub const NAME_MAX_CHARS: usize = 100;

/// Most active tokens one member holds in one tenant.
pub const MAX_ACTIVE_TOKENS: usize = 50;

/// The tenant's maximum lifetime of a token until its admin changes it.
pub const DEFAULT_MAX_LIFETIME_DAYS: i32 = 365;

/// The maximum lifetime a tenant admin may set, in days.
pub const MAX_LIFETIME_DAYS_RANGE: std::ops::RangeInclusive<i32> = 1..=365;

/// The last use of a token is written at most once per this many seconds.
pub const LAST_USE_PRECISION_SECS: i64 = 60;

/// Start of every token value.
pub const TOKEN_PREFIX: &str = "mlbpp_pat_";

/// Characters of the lookup id, after [`TOKEN_PREFIX`].
pub const LOOKUP_CHARS: usize = 12;

/// Characters of the secret, after the lookup id (256 bits, URL-safe
/// base64 without padding).
pub const SECRET_CHARS: usize = 43;

/// What a token may do. Codes are stable: they appear in the contract,
/// in stored tokens and in clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Scope {
    /// Tickets, comments, attachments, links, history, search, saved
    /// filters, boards, sprints, versions, exports.
    TicketsRead,
    TicketsWrite,
    /// Portfolios, programs and projects, their aggregates.
    ProjectsRead,
    ProjectsWrite,
    /// Resources, teams, calendars, capacities, absences, assignments, load,
    /// recurring series, the Gantt chart.
    WorkloadRead,
    WorkloadWrite,
    /// Time entries.
    TimeRead,
    TimeWrite,
    /// Dashboards and their gadgets.
    DashboardsRead,
    DashboardsWrite,
    /// Notifications, their preferences, watching tickets.
    NotificationsRead,
    NotificationsWrite,
    /// Administration of the tenant: members, groups, roles, access grants,
    /// project configurations, portals, authentication policy.
    Admin,
}

impl Scope {
    /// Every scope, in the order of the catalog.
    pub const ALL: [Self; 13] = [
        Self::TicketsRead,
        Self::TicketsWrite,
        Self::ProjectsRead,
        Self::ProjectsWrite,
        Self::WorkloadRead,
        Self::WorkloadWrite,
        Self::TimeRead,
        Self::TimeWrite,
        Self::DashboardsRead,
        Self::DashboardsWrite,
        Self::NotificationsRead,
        Self::NotificationsWrite,
        Self::Admin,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TicketsRead => "tickets:read",
            Self::TicketsWrite => "tickets:write",
            Self::ProjectsRead => "projects:read",
            Self::ProjectsWrite => "projects:write",
            Self::WorkloadRead => "workload:read",
            Self::WorkloadWrite => "workload:write",
            Self::TimeRead => "time:read",
            Self::TimeWrite => "time:write",
            Self::DashboardsRead => "dashboards:read",
            Self::DashboardsWrite => "dashboards:write",
            Self::NotificationsRead => "notifications:read",
            Self::NotificationsWrite => "notifications:write",
            Self::Admin => "admin",
        }
    }

    pub fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|scope| scope.as_str() == code)
    }

    /// The read scope a write scope also gives, if any.
    pub const fn implied(self) -> Option<Self> {
        match self {
            Self::TicketsWrite => Some(Self::TicketsRead),
            Self::ProjectsWrite => Some(Self::ProjectsRead),
            Self::WorkloadWrite => Some(Self::WorkloadRead),
            Self::TimeWrite => Some(Self::TimeRead),
            Self::DashboardsWrite => Some(Self::DashboardsRead),
            Self::NotificationsWrite => Some(Self::NotificationsRead),
            _ => None,
        }
    }

    /// Whether holding `self` gives `required`: itself, and a write scope
    /// gives the read scope of its family.
    pub fn gives(self, required: Self) -> bool {
        self == required || self.implied() == Some(required)
    }

    /// Whether a member of `account_type` with `role` in the tenant may hold
    /// this scope, whatever gives it (a personal token, later an OAuth
    /// grant). Every scope opens the internal application's API and the
    /// request portal has none, so an external member gets no scope at all,
    /// whatever its role. Administration needs a tenant or configuration
    /// admin; any internal member may take the others, their permissions
    /// still applying on every call.
    pub fn entitled(self, account_type: AccountType, role: TenantRole) -> bool {
        if !account_type.reaches_internal_app() {
            return false;
        }
        match self {
            Self::Admin => matches!(role, TenantRole::TenantAdmin | TenantRole::ConfigurationAdmin),
            _ => true,
        }
    }
}

/// What a token needs to call an operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Requirement {
    /// Each of these scopes; none listed: any valid token.
    Scopes(Vec<Scope>),
    /// A session of the web front end: tokens are refused.
    SessionOnly,
}

/// Why a token may not call an operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The operation is for the web front end only.
    SessionOnly,
    /// A scope it requires is missing.
    InsufficientScope,
}

impl Requirement {
    /// Whether a token holding `granted` may call the operation. The
    /// owner's permissions are checked afterwards, as for a session.
    pub fn check(&self, granted: &[Scope]) -> Result<(), Refusal> {
        match self {
            Self::SessionOnly => Err(Refusal::SessionOnly),
            Self::Scopes(required) => {
                if required
                    .iter()
                    .all(|needed| granted.iter().any(|held| held.gives(*needed)))
                {
                    Ok(())
                } else {
                    Err(Refusal::InsufficientScope)
                }
            }
        }
    }
}

/// A token as its owner asks for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewToken {
    pub name: String,
    pub scopes: Vec<Scope>,
    /// Last day the token works, in its owner's time zone.
    pub expires_on: Date,
}

/// Checks a new token of a member of `account_type` with `role`, on `today`
/// in their time zone, in a tenant allowing `max_lifetime_days`. Returns it
/// with its name trimmed and its scopes sorted without duplicates.
pub fn validate_new(
    token: NewToken,
    account_type: AccountType,
    role: TenantRole,
    today: Date,
    max_lifetime_days: i32,
) -> Result<NewToken, Vec<FieldError>> {
    let mut violations = Violations::new();
    let name = token.name.trim().to_owned();
    if name.is_empty() {
        violations.add("name", "required");
    } else if name.chars().count() > NAME_MAX_CHARS {
        violations.add("name", "too_long");
    }
    let mut scopes = token.scopes;
    scopes.sort_unstable();
    scopes.dedup();
    if scopes.is_empty() {
        violations.add("scopes", "required");
    } else if scopes.iter().any(|scope| !scope.entitled(account_type, role)) {
        violations.add("scopes", "not_entitled");
    }
    if token.expires_on < today {
        violations.add("expiresOn", "in_past");
    } else if token.expires_on > today.add_days(max_lifetime_days) {
        violations.add("expiresOn", "too_far");
    }
    violations.into_result().map(|()| NewToken {
        name,
        scopes,
        expires_on: token.expires_on,
    })
}

/// Checks the maximum lifetime a tenant admin sets.
pub fn validate_max_lifetime(days: i32) -> Result<(), Vec<FieldError>> {
    if MAX_LIFETIME_DAYS_RANGE.contains(&days) {
        Ok(())
    } else {
        Err(vec![FieldError::new("apiTokenMaxLifetimeDays", "out_of_range")])
    }
}

/// The lookup id and the secret of a token value, if it has the shape of
/// one: [`TOKEN_PREFIX`], [`LOOKUP_CHARS`] then [`SECRET_CHARS`] URL-safe
/// base64 characters.
pub fn parse_token(value: &str) -> Option<(&str, &str)> {
    let rest = value.strip_prefix(TOKEN_PREFIX)?;
    if rest.len() != LOOKUP_CHARS + SECRET_CHARS
        || !rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    Some(rest.split_at(LOOKUP_CHARS))
}

/// The token value of a lookup id and a secret.
pub fn format_token(lookup: &str, secret: &str) -> String {
    format!("{TOKEN_PREFIX}{lookup}{secret}")
}

/// Whether a use at `now` must be written, the last one written being at
/// `last_used` (Unix seconds): at most once per [`LAST_USE_PRECISION_SECS`].
pub fn records_use(last_used: Option<i64>, now: i64) -> bool {
    last_used.is_none_or(|last| now - last >= LAST_USE_PRECISION_SECS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i32, m: u32, d: u32) -> Date {
        Date::from_ymd(y, m, d).unwrap()
    }

    fn new(name: &str, scopes: &[Scope], expires_on: Date) -> NewToken {
        NewToken {
            name: name.to_owned(),
            scopes: scopes.to_vec(),
            expires_on,
        }
    }

    fn codes(result: Result<NewToken, Vec<FieldError>>) -> Vec<(String, &'static str)> {
        result
            .unwrap_err()
            .into_iter()
            .map(|e| (e.field, e.code))
            .collect()
    }

    #[test]
    fn every_scope_parses_from_its_code_and_codes_are_unique() {
        for scope in Scope::ALL {
            assert_eq!(Scope::parse(scope.as_str()), Some(scope));
        }
        let mut codes: Vec<_> = Scope::ALL.iter().map(|s| s.as_str()).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), Scope::ALL.len());
        assert_eq!(Scope::parse("tickets:delete"), None);
        assert_eq!(Scope::parse("TICKETS:READ"), None);
        assert_eq!(Scope::parse(""), None);
    }

    #[test]
    fn write_gives_the_read_of_its_family_only() {
        assert!(Scope::TicketsWrite.gives(Scope::TicketsRead));
        assert!(Scope::TicketsWrite.gives(Scope::TicketsWrite));
        assert!(Scope::TimeWrite.gives(Scope::TimeRead));
        assert!(!Scope::TicketsRead.gives(Scope::TicketsWrite));
        assert!(!Scope::TicketsWrite.gives(Scope::WorkloadRead));
        assert!(!Scope::WorkloadWrite.gives(Scope::TimeWrite));
    }

    #[test]
    fn admin_gives_administration_only() {
        for scope in Scope::ALL {
            assert_eq!(Scope::Admin.gives(scope), scope == Scope::Admin, "{scope:?}");
        }
    }

    #[test]
    fn a_requirement_needs_every_listed_scope() {
        let need = Requirement::Scopes(vec![Scope::TicketsWrite]);
        assert_eq!(need.check(&[Scope::TicketsWrite]), Ok(()));
        assert_eq!(
            need.check(&[Scope::TicketsRead, Scope::TimeWrite]),
            Err(Refusal::InsufficientScope)
        );
        assert_eq!(need.check(&[]), Err(Refusal::InsufficientScope));

        let read = Requirement::Scopes(vec![Scope::TicketsRead]);
        assert_eq!(read.check(&[Scope::TicketsWrite]), Ok(()), "write implies read");

        let both = Requirement::Scopes(vec![Scope::TicketsRead, Scope::WorkloadRead]);
        assert_eq!(both.check(&[Scope::TicketsRead]), Err(Refusal::InsufficientScope));
        assert_eq!(both.check(&[Scope::WorkloadWrite, Scope::TicketsRead]), Ok(()));
    }

    #[test]
    fn any_token_passes_an_empty_requirement_and_none_a_session_only_one() {
        assert_eq!(Requirement::Scopes(vec![]).check(&[Scope::TimeRead]), Ok(()));
        assert_eq!(
            Requirement::SessionOnly.check(&Scope::ALL),
            Err(Refusal::SessionOnly)
        );
    }

    #[test]
    fn administration_is_for_tenant_and_configuration_admins() {
        assert!(Scope::Admin.entitled(AccountType::Internal, TenantRole::TenantAdmin));
        assert!(Scope::Admin.entitled(AccountType::Internal, TenantRole::ConfigurationAdmin));
        assert!(!Scope::Admin.entitled(AccountType::Internal, TenantRole::ResourceManager));
        assert!(!Scope::Admin.entitled(AccountType::Internal, TenantRole::Member));
        for scope in Scope::ALL.into_iter().filter(|s| *s != Scope::Admin) {
            assert!(
                scope.entitled(AccountType::Internal, TenantRole::Member),
                "{scope:?}"
            );
        }
    }

    #[test]
    fn an_external_member_gets_no_scope_whatever_its_role() {
        for role in [
            TenantRole::TenantAdmin,
            TenantRole::ConfigurationAdmin,
            TenantRole::ResourceManager,
            TenantRole::Member,
        ] {
            for scope in Scope::ALL {
                assert!(!scope.entitled(AccountType::External, role), "{scope:?} {role:?}");
            }
        }
        let today = day(2026, 12, 11);
        assert_eq!(
            codes(validate_new(
                new("Portal script", &[Scope::TicketsRead], today),
                AccountType::External,
                TenantRole::Member,
                today,
                365
            )),
            vec![("scopes".to_owned(), "not_entitled")]
        );
    }

    #[test]
    fn a_valid_token_is_trimmed_and_its_scopes_sorted_once() {
        let today = day(2026, 12, 11);
        let token = validate_new(
            new(
                "  ERP sync ",
                &[Scope::TimeWrite, Scope::TicketsRead, Scope::TimeWrite],
                day(2027, 3, 31),
            ),
            AccountType::Internal,
            TenantRole::Member,
            today,
            DEFAULT_MAX_LIFETIME_DAYS,
        )
        .unwrap();
        assert_eq!(token.name, "ERP sync");
        assert_eq!(token.scopes, vec![Scope::TicketsRead, Scope::TimeWrite]);
        assert_eq!(token.expires_on, day(2027, 3, 31));
    }

    #[test]
    fn name_and_scopes_are_required() {
        let today = day(2026, 12, 11);
        assert_eq!(
            codes(validate_new(
                new("  ", &[], today),
                AccountType::Internal,
                TenantRole::Member,
                today,
                365
            )),
            vec![("name".to_owned(), "required"), ("scopes".to_owned(), "required")]
        );
        let long = "x".repeat(NAME_MAX_CHARS + 1);
        assert_eq!(
            codes(validate_new(
                new(&long, &[Scope::TicketsRead], today),
                AccountType::Internal,
                TenantRole::Member,
                today,
                365
            )),
            vec![("name".to_owned(), "too_long")]
        );
        let longest = "é".repeat(NAME_MAX_CHARS);
        assert!(
            validate_new(
                new(&longest, &[Scope::TicketsRead], today),
                AccountType::Internal,
                TenantRole::Member,
                today,
                365
            )
            .is_ok(),
            "characters, not bytes"
        );
    }

    #[test]
    fn a_member_cannot_take_administration() {
        let today = day(2026, 12, 11);
        let asked = new("Admin script", &[Scope::TicketsRead, Scope::Admin], today);
        assert_eq!(
            codes(validate_new(
                asked.clone(),
                AccountType::Internal,
                TenantRole::ResourceManager,
                today,
                365
            )),
            vec![("scopes".to_owned(), "not_entitled")]
        );
        assert!(
            validate_new(
                asked,
                AccountType::Internal,
                TenantRole::ConfigurationAdmin,
                today,
                365
            )
            .is_ok()
        );
    }

    #[test]
    fn expiry_runs_from_today_to_the_tenant_maximum() {
        let today = day(2026, 12, 11);
        let check = |expires_on, max| {
            validate_new(
                new("t", &[Scope::TicketsRead], expires_on),
                AccountType::Internal,
                TenantRole::Member,
                today,
                max,
            )
        };
        assert!(check(today, 365).is_ok(), "today: works until tonight");
        assert!(check(day(2027, 12, 11), 365).is_ok(), "the last day allowed");
        assert_eq!(
            codes(check(day(2027, 12, 12), 365)),
            vec![("expiresOn".to_owned(), "too_far")]
        );
        assert_eq!(
            codes(check(day(2026, 12, 10), 365)),
            vec![("expiresOn".to_owned(), "in_past")]
        );
        assert!(check(day(2027, 1, 10), 30).is_ok());
        assert_eq!(
            codes(check(day(2027, 1, 11), 30)),
            vec![("expiresOn".to_owned(), "too_far")]
        );
    }

    #[test]
    fn the_maximum_lifetime_runs_from_one_day_to_a_year() {
        assert!(validate_max_lifetime(1).is_ok());
        assert!(validate_max_lifetime(365).is_ok());
        for days in [0, -1, 366] {
            assert_eq!(
                validate_max_lifetime(days).unwrap_err()[0].code,
                "out_of_range",
                "{days}"
            );
        }
    }

    #[test]
    fn token_values_split_into_lookup_id_and_secret() {
        let lookup = "AbCdEf012-_z";
        let secret = "s".repeat(SECRET_CHARS);
        let value = format_token(lookup, &secret);
        assert!(value.starts_with("mlbpp_pat_"));
        assert_eq!(parse_token(&value), Some((lookup, secret.as_str())));
    }

    #[test]
    fn malformed_token_values_are_rejected() {
        let secret = "s".repeat(SECRET_CHARS);
        for value in [
            String::new(),
            "mlbpp_pat_".to_owned(),
            format!("mlbpp_pat_AbCdEf012345{}", &secret[1..]),
            format!("mlbpp_pat_AbCdEf012345{secret}x"),
            format!("mlbpp_xyz_AbCdEf012345{secret}"),
            format!("mlbpp_pat_AbCdEf01234!{secret}"),
            format!("mlbpp_pat_AbCdEf01234é{}", &secret[1..]),
        ] {
            assert_eq!(parse_token(&value), None, "{value}");
        }
    }

    #[test]
    fn the_last_use_is_written_once_a_minute() {
        assert!(records_use(None, 1_000));
        assert!(!records_use(Some(1_000), 1_059));
        assert!(records_use(Some(1_000), 1_060));
    }
}
