//! The OAuth 2.1 authorization server of each tenant (specification §15
//! and §16, L15-US03).
//!
//! - Every tenant is its own authorization server: its issuer is the
//!   tenant's address, the flow runs on its host, with its session and its
//!   authentication policy. A token works in that tenant only.
//! - Applications are clients of one tenant, registered by its admin, or by
//!   themselves (dynamic registration, RFC 7591, public clients only) unless
//!   the admin turned it off.
//! - Only the authorization code grant with PKCE (`S256`) and the refresh
//!   token grant exist. Codes are single-use and short-lived; access tokens
//!   live [`ACCESS_TOKEN_LIFETIME_SECS`]; refresh tokens change at every
//!   use and expire after [`REFRESH_TOKEN_IDLE_DAYS`] unused. Presenting a
//!   refresh token already used revokes its whole family.
//! - A token acts with its owner's permissions, narrowed to the scopes they
//!   granted ([`crate::api_tokens::Scope`]), exactly as a personal token.

use crate::account::{AccountType, TenantRole};
use crate::api_tokens::Scope;
use crate::validation::{FieldError, Violations};

/// Lifetime of an access token, in seconds.
pub const ACCESS_TOKEN_LIFETIME_SECS: i64 = 3600;

/// A refresh token expires after this many days without being used.
pub const REFRESH_TOKEN_IDLE_DAYS: i64 = 30;

/// Lifetime of an authorization code, in seconds.
pub const CODE_LIFETIME_SECS: i64 = 300;

/// Start of access tokens, refresh tokens, codes and client secrets: they
/// are told apart at a glance, and by secret scanners.
pub const ACCESS_TOKEN_PREFIX: &str = "mlbpp_oat_";
pub const REFRESH_TOKEN_PREFIX: &str = "mlbpp_ort_";
pub const CODE_PREFIX: &str = "mlbpp_oac_";
pub const CLIENT_SECRET_PREFIX: &str = "mlbpp_ocs_";

/// Start of client identifiers.
pub const CLIENT_ID_PREFIX: &str = "mlbpp_client_";

/// Longest client name, in characters.
pub const CLIENT_NAME_MAX_CHARS: usize = 100;

/// Most redirect URIs of a client.
pub const MAX_REDIRECT_URIS: usize = 10;

/// Dynamic registrations from one address in [`REGISTRATION_WINDOW`]: an
/// assistant registers once per user setup, a flood of clients is refused
/// (L17-US03).
pub const MAX_REGISTRATIONS_PER_ADDRESS: u32 = 20;
pub const REGISTRATION_WINDOW: std::time::Duration = std::time::Duration::from_secs(3600);

/// Longest redirect URI, in bytes.
pub const REDIRECT_URI_MAX_LEN: usize = 2000;

/// How a client authenticates at the token endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientKind {
    /// No secret: a native, browser or MCP application (`none`). PKCE alone
    /// protects its codes.
    Public,
    /// A server application holding a secret (`client_secret_basic` or
    /// `client_secret_post`).
    Confidential,
}

impl ClientKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Confidential => "confidential",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "public" => Some(Self::Public),
            "confidential" => Some(Self::Confidential),
            _ => None,
        }
    }
}

/// Why a redirect URI cannot be registered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedirectUriError {
    /// Not an absolute URI, too long, with spaces or a dangerous scheme.
    Invalid,
    /// A fragment (`#…`): forbidden by OAuth.
    Fragment,
    /// Plain `http` to another host than the machine itself.
    Insecure,
}

impl RedirectUriError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::Fragment => "fragment",
            Self::Insecure => "insecure",
        }
    }
}

/// Schemes never accepted, whatever the application.
const FORBIDDEN_SCHEMES: [&str; 4] = ["javascript", "data", "file", "vbscript"];

/// The scheme of `uri` and what follows its `:`, if it has a valid scheme.
fn split_scheme(uri: &str) -> Option<(String, &str)> {
    let (scheme, rest) = uri.split_once(':')?;
    let mut chars = scheme.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic()
        || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return None;
    }
    Some((scheme.to_ascii_lowercase(), rest))
}

/// The host and port of an `http(s)` URI's authority (`rest` starts after
/// the scheme's `:`), without user info.
fn authority(rest: &str) -> Option<(&str, Option<&str>)> {
    let rest = rest.strip_prefix("//")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.contains('@') {
        return None;
    }
    if let Some(v6) = authority.strip_prefix('[') {
        let (host, after) = v6.split_once(']')?;
        let port = after.strip_prefix(':');
        if !after.is_empty() && port.is_none() {
            return None;
        }
        return Some((host, port));
    }
    match authority.split_once(':') {
        Some((host, port)) => Some((host, Some(port))),
        None => Some((authority, None)),
    }
}

/// Whether `host` is the machine itself.
fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

/// Checks a redirect URI a client registers: absolute, without fragment;
/// `https`, `http` to the machine itself (native applications), or an
/// application's own scheme (`com.example.app:/callback`).
pub fn validate_redirect_uri(uri: &str) -> Result<(), RedirectUriError> {
    if uri.is_empty()
        || uri.len() > REDIRECT_URI_MAX_LEN
        || uri.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(RedirectUriError::Invalid);
    }
    let (scheme, rest) = split_scheme(uri).ok_or(RedirectUriError::Invalid)?;
    if FORBIDDEN_SCHEMES.contains(&scheme.as_str()) || rest.is_empty() {
        return Err(RedirectUriError::Invalid);
    }
    if uri.contains('#') {
        return Err(RedirectUriError::Fragment);
    }
    if scheme == "http" || scheme == "https" {
        let (host, port) = authority(rest).ok_or(RedirectUriError::Invalid)?;
        if host.is_empty() || port.is_some_and(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
            return Err(RedirectUriError::Invalid);
        }
        if scheme == "http" && !is_loopback(host) {
            return Err(RedirectUriError::Insecure);
        }
    }
    Ok(())
}

/// `uri` without the port of its authority, for a valid loopback `http`
/// URI: an authority with user info, or a port that is not a number, is
/// none (`http://127.0.0.1:1@evil.example/` goes to evil.example).
fn without_loopback_port(uri: &str) -> Option<String> {
    validate_redirect_uri(uri).ok()?;
    let rest = uri.strip_prefix("http:")?;
    let (host, port) = authority(rest)?;
    if !is_loopback(host) || port.is_some_and(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let after = &rest[2..];
    let path = &after[after.find(['/', '?']).unwrap_or(after.len())..];
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    Some(format!("http://{host}{path}"))
}

/// Whether `requested` is one of the client's `registered` redirect URIs:
/// the exact string, except the port of a loopback `http` URI, which a
/// native application picks when it starts (RFC 8252).
pub fn redirect_uri_matches(registered: &[String], requested: &str) -> bool {
    registered.iter().any(|uri| {
        uri == requested
            || without_loopback_port(uri)
                .zip(without_loopback_port(requested))
                .is_some_and(|(a, b)| a == b)
    })
}

/// A client an admin registers, or that registers itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewClient {
    pub name: String,
    pub redirect_uris: Vec<String>,
    pub kind: ClientKind,
}

/// Checks a new client. Returns it with its name trimmed and its redirect
/// URIs without duplicates, in their order. Field names are those of the
/// admin's form (`name`, `redirectUris`, `redirectUris[i]`).
pub fn validate_new_client(client: NewClient) -> Result<NewClient, Vec<FieldError>> {
    let NewClient {
        name,
        redirect_uris: asked,
        kind,
    } = client;
    let mut violations = Violations::new();
    let name = name.trim().to_owned();
    if name.is_empty() {
        violations.add("name", "required");
    } else if name.chars().count() > CLIENT_NAME_MAX_CHARS {
        violations.add("name", "too_long");
    }
    let mut redirect_uris: Vec<String> = Vec::new();
    for (i, uri) in asked.iter().enumerate() {
        let uri = uri.trim();
        match validate_redirect_uri(uri) {
            Ok(()) if !redirect_uris.iter().any(|u| u == uri) => redirect_uris.push(uri.to_owned()),
            Ok(()) => {}
            Err(error) => violations.add(format!("redirectUris[{i}]"), error.code()),
        }
    }
    if asked.is_empty() {
        violations.add("redirectUris", "required");
    } else if redirect_uris.len() > MAX_REDIRECT_URIS {
        violations.add("redirectUris", "too_many");
    }
    violations.into_result().map(|()| NewClient {
        name,
        redirect_uris,
        kind,
    })
}

/// The scopes of a `scope` parameter (space-separated codes); `None` for a
/// code outside the catalog.
pub fn parse_scope_param(param: &str) -> Option<Vec<Scope>> {
    param
        .split(' ')
        .filter(|code| !code.is_empty())
        .map(Scope::parse)
        .collect()
}

/// The `scope` parameter of `scopes`.
pub fn format_scope_param(scopes: &[Scope]) -> String {
    scopes.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" ")
}

/// What an application gets of the scopes it asked (`None`: it named
/// none), for a member of `account_type` with `role`: those the member may
/// hold, sorted. Naming none asks for everything but administration, which
/// an application must ask for explicitly.
pub fn offered_scopes(
    requested: Option<&[Scope]>,
    account_type: AccountType,
    role: TenantRole,
) -> Vec<Scope> {
    let mut scopes: Vec<Scope> = match requested {
        Some(requested) => requested.to_vec(),
        None => Scope::ALL.into_iter().filter(|s| *s != Scope::Admin).collect(),
    };
    scopes.retain(|scope| scope.entitled(account_type, role));
    scopes.sort_unstable();
    scopes.dedup();
    scopes
}

/// Whether `scopes` narrows `granted`: every one of them is given by a
/// granted scope (a refresh asking for fewer).
pub fn narrows(scopes: &[Scope], granted: &[Scope]) -> bool {
    scopes.iter().all(|s| granted.iter().any(|g| g.gives(*s)))
}

/// Whether `verifier` is a PKCE code verifier: 43 to 128 unreserved
/// characters (RFC 7636).
pub fn valid_code_verifier(verifier: &str) -> bool {
    (43..=128).contains(&verifier.len())
        && verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
}

/// Whether `challenge` is an `S256` code challenge: the 43 URL-safe base64
/// characters of a SHA-256 hash.
pub fn valid_code_challenge(challenge: &str) -> bool {
    challenge.len() == 43
        && challenge
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// The parameters of an authorization request, as the client sent them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuthorizationRequest {
    pub response_type: Option<String>,
    pub redirect_uri: Option<String>,
    pub scope: Option<String>,
    pub code_challenge: Option<String>,
    pub code_challenge_method: Option<String>,
    /// RFC 8707: the resource the token is for, one of the tenant's.
    pub resource: Option<String>,
}

/// An authorization request refused: the error code sent back to the
/// client's redirect URI (RFC 6749 §4.1.2.1), and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthorizationError {
    pub error: &'static str,
    pub description: &'static str,
}

impl AuthorizationError {
    const fn new(error: &'static str, description: &'static str) -> Self {
        Self { error, description }
    }
}

/// The resource a token is for (RFC 8707), one of its tenant's, which the
/// token keeps (L16-US01). The MCP server accepts only tokens issued for it;
/// the API accepts them all, and records what an MCP token changes as done
/// through MCP.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Audience {
    /// The tenant as a whole: its address, or no `resource` named.
    #[default]
    Tenant,
    /// The REST API, `/api/v1`.
    Api,
    /// The MCP server, `/mcp`.
    Mcp,
}

impl Audience {
    pub const ALL: [Self; 3] = [Self::Tenant, Self::Api, Self::Mcp];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tenant => "tenant",
            Self::Api => "api",
            Self::Mcp => "mcp",
        }
    }

    pub fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.as_str() == code)
    }

    /// The path of the resource under the tenant's address.
    pub const fn path(self) -> &'static str {
        match self {
            Self::Tenant => "",
            Self::Api => "/api/v1",
            Self::Mcp => "/mcp",
        }
    }

    /// The resource identifier (RFC 8707) under the tenant's address `issuer`.
    pub fn resource(self, issuer: &str) -> String {
        format!("{}{}", issuer.trim_end_matches('/'), self.path())
    }

    /// The audience a `resource` names under the tenant's address `issuer`,
    /// a trailing slash aside. `None`: not one of the tenant's resources.
    pub fn of_resource(resource: &str, issuer: &str) -> Option<Self> {
        let resource = resource.trim_end_matches('/');
        Self::ALL
            .into_iter()
            .find(|a| a.resource(issuer).trim_end_matches('/') == resource)
    }
}

/// What the request asks once checked: where to send the answer, which
/// scopes (`None`: none named), the PKCE challenge and the resource the
/// token will be for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedRequest {
    pub redirect_uri: String,
    pub scopes: Option<Vec<Scope>>,
    pub code_challenge: String,
    pub audience: Audience,
}

/// Where the answer of an authorization request goes: the redirect URI it
/// names if the client registered it, or its only one when it names none.
/// `None`: the user must not be sent anywhere (an unknown or unregistered
/// address could be an attacker's).
pub fn answer_uri(request: &AuthorizationRequest, registered: &[String]) -> Option<String> {
    match &request.redirect_uri {
        Some(uri) => redirect_uri_matches(registered, uri).then(|| uri.clone()),
        None => match registered {
            [only] => Some(only.clone()),
            _ => None,
        },
    }
}

/// Checks an authorization request of a client whose redirect URIs are
/// `registered`, once [`answer_uri`] found where to answer, on the tenant of
/// address `issuer` (its resources, RFC 8707, are under it).
pub fn check_authorization(
    request: &AuthorizationRequest,
    redirect_uri: String,
    issuer: &str,
) -> Result<CheckedRequest, AuthorizationError> {
    match request.response_type.as_deref() {
        Some("code") => {}
        None => {
            return Err(AuthorizationError::new(
                "invalid_request",
                "response_type is required",
            ));
        }
        Some(_) => {
            return Err(AuthorizationError::new(
                "unsupported_response_type",
                "only the authorization code flow is supported",
            ));
        }
    }
    let challenge = request.code_challenge.as_deref().ok_or(AuthorizationError::new(
        "invalid_request",
        "PKCE code_challenge is required",
    ))?;
    if request.code_challenge_method.as_deref() != Some("S256") {
        return Err(AuthorizationError::new(
            "invalid_request",
            "code_challenge_method must be S256",
        ));
    }
    if !valid_code_challenge(challenge) {
        return Err(AuthorizationError::new(
            "invalid_request",
            "code_challenge is malformed",
        ));
    }
    let scopes = match request.scope.as_deref() {
        None => None,
        Some(param) => {
            let scopes =
                parse_scope_param(param).ok_or(AuthorizationError::new("invalid_scope", "unknown scope"))?;
            if scopes.is_empty() { None } else { Some(scopes) }
        }
    };
    let audience = match &request.resource {
        None => Audience::Tenant,
        Some(resource) => Audience::of_resource(resource, issuer)
            .ok_or(AuthorizationError::new("invalid_target", "unknown resource"))?,
    };
    Ok(CheckedRequest {
        redirect_uri,
        scopes,
        code_challenge: challenge.to_owned(),
        audience,
    })
}

/// What becomes of a refresh token presented at the token endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshOutcome {
    /// Valid: replaced by a new one of the same family.
    Rotate,
    /// Already used: stolen or replayed. Its whole family is revoked.
    Reused,
    /// Expired or revoked: refused.
    Refused,
}

/// The outcome of a refresh token used at `now` (Unix seconds), last
/// valid until `expires_at`, used at `used_at`, revoked at `revoked_at`.
pub fn refresh_outcome(
    used_at: Option<i64>,
    revoked_at: Option<i64>,
    expires_at: i64,
    now: i64,
) -> RefreshOutcome {
    if revoked_at.is_some() {
        RefreshOutcome::Refused
    } else if used_at.is_some() {
        RefreshOutcome::Reused
    } else if now >= expires_at {
        RefreshOutcome::Refused
    } else {
        RefreshOutcome::Rotate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_uris_must_be_safe_absolute_uris() {
        for ok in [
            "https://claude.ai/api/mcp/auth_callback",
            "https://example.org:8443/cb?x=1",
            "http://127.0.0.1/callback",
            "http://127.0.0.1:33418/callback",
            "http://localhost:6274/oauth/callback",
            "http://[::1]:8080/cb",
            "cursor://anysphere.cursor-retrieval/oauth/callback",
            "com.example.app:/oauth2redirect",
        ] {
            assert_eq!(validate_redirect_uri(ok), Ok(()), "{ok}");
        }
        for (bad, error) in [
            ("", RedirectUriError::Invalid),
            ("/callback", RedirectUriError::Invalid),
            ("callback", RedirectUriError::Invalid),
            ("https://example.org/cb#frag", RedirectUriError::Fragment),
            ("http://example.org/cb", RedirectUriError::Insecure),
            ("http://127.0.0.1.example.org/cb", RedirectUriError::Insecure),
            ("javascript:alert(1)", RedirectUriError::Invalid),
            ("JavaScript:alert(1)", RedirectUriError::Invalid),
            ("data:text/html,x", RedirectUriError::Invalid),
            ("https:///cb", RedirectUriError::Invalid),
            ("https://user@example.org/cb", RedirectUriError::Invalid),
            ("https://example.org:x/cb", RedirectUriError::Invalid),
            ("https://example.org/a b", RedirectUriError::Invalid),
            ("1http://x", RedirectUriError::Invalid),
        ] {
            assert_eq!(validate_redirect_uri(bad), Err(error), "{bad}");
        }
        let long = format!("https://example.org/{}", "a".repeat(REDIRECT_URI_MAX_LEN));
        assert_eq!(validate_redirect_uri(&long), Err(RedirectUriError::Invalid));
    }

    #[test]
    fn redirect_uris_match_exactly_but_the_port_of_the_machine_itself() {
        let registered = vec![
            "https://app.example.org/cb".to_owned(),
            "http://127.0.0.1/callback".to_owned(),
            "http://[::1]:9000/cb".to_owned(),
        ];
        assert!(redirect_uri_matches(&registered, "https://app.example.org/cb"));
        assert!(!redirect_uri_matches(&registered, "https://app.example.org/cb/"));
        assert!(!redirect_uri_matches(
            &registered,
            "https://app.example.org/cb?x=1"
        ));
        assert!(!redirect_uri_matches(
            &registered,
            "https://app.example.org:443/cb"
        ));
        assert!(!redirect_uri_matches(&registered, "HTTPS://app.example.org/cb"));
        assert!(redirect_uri_matches(
            &registered,
            "http://127.0.0.1:51234/callback"
        ));
        assert!(redirect_uri_matches(&registered, "http://127.0.0.1/callback"));
        assert!(!redirect_uri_matches(&registered, "http://127.0.0.1:51234/other"));
        assert!(!redirect_uri_matches(
            &registered,
            "http://localhost:51234/callback"
        ));
        assert!(redirect_uri_matches(&registered, "http://[::1]:1234/cb"));
        assert!(!redirect_uri_matches(&registered, "https://evil.example/cb"));
        // The machine itself in user info: the browser goes to the host
        // after the `@` (L17-US03).
        for evil in [
            "http://127.0.0.1:1@evil.example/callback",
            "http://127.0.0.1@evil.example/callback",
            "http://127.0.0.1:@evil.example/callback",
            "http://[::1]:1@evil.example/cb",
            "http://127.0.0.1:1\\@evil.example/callback",
            "http://127.0.0.1:1%40evil.example/callback",
            "http://127.0.0.1:80\\evil.example/callback",
            "http://127.0.0.1:x/callback",
        ] {
            assert!(!redirect_uri_matches(&registered, evil), "{evil}");
        }
    }

    #[test]
    fn a_new_client_is_trimmed_and_its_uris_checked_one_by_one() {
        let client = validate_new_client(NewClient {
            name: "  Claude ".to_owned(),
            redirect_uris: vec![
                " https://claude.ai/api/mcp/auth_callback ".to_owned(),
                "https://claude.ai/api/mcp/auth_callback".to_owned(),
            ],
            kind: ClientKind::Public,
        })
        .unwrap();
        assert_eq!(client.name, "Claude");
        assert_eq!(
            client.redirect_uris,
            vec!["https://claude.ai/api/mcp/auth_callback"]
        );

        let errors = validate_new_client(NewClient {
            name: " ".to_owned(),
            redirect_uris: vec![
                "https://ok.example/cb".to_owned(),
                "http://evil.example/cb".to_owned(),
            ],
            kind: ClientKind::Confidential,
        })
        .unwrap_err();
        assert_eq!(
            errors,
            vec![
                FieldError::new("name", "required"),
                FieldError::new("redirectUris[1]", "insecure"),
            ]
        );
        let errors = validate_new_client(NewClient {
            name: "x".repeat(CLIENT_NAME_MAX_CHARS + 1),
            redirect_uris: vec![],
            kind: ClientKind::Public,
        })
        .unwrap_err();
        assert_eq!(
            errors,
            vec![
                FieldError::new("name", "too_long"),
                FieldError::new("redirectUris", "required")
            ]
        );
        let many = (0..=MAX_REDIRECT_URIS)
            .map(|i| format!("https://a.example/{i}"))
            .collect();
        let errors = validate_new_client(NewClient {
            name: "Many".to_owned(),
            redirect_uris: many,
            kind: ClientKind::Public,
        })
        .unwrap_err();
        assert_eq!(errors, vec![FieldError::new("redirectUris", "too_many")]);
    }

    #[test]
    fn the_scope_parameter_holds_codes_of_the_catalog() {
        assert_eq!(
            parse_scope_param("tickets:read  time:write"),
            Some(vec![Scope::TicketsRead, Scope::TimeWrite])
        );
        assert_eq!(parse_scope_param(""), Some(vec![]));
        assert_eq!(parse_scope_param("tickets:read openid"), None);
        assert_eq!(
            format_scope_param(&[Scope::TicketsRead, Scope::TimeWrite]),
            "tickets:read time:write"
        );
    }

    #[test]
    fn an_application_gets_what_the_member_may_hold() {
        let internal = AccountType::Internal;
        let all_but_admin: Vec<Scope> = Scope::ALL.into_iter().filter(|s| *s != Scope::Admin).collect();
        assert_eq!(
            offered_scopes(None, internal, TenantRole::TenantAdmin),
            all_but_admin
        );
        assert_eq!(
            offered_scopes(
                Some(&[Scope::Admin, Scope::TimeWrite, Scope::TimeWrite]),
                internal,
                TenantRole::TenantAdmin
            ),
            vec![Scope::TimeWrite, Scope::Admin]
        );
        assert_eq!(
            offered_scopes(
                Some(&[Scope::Admin, Scope::TimeWrite]),
                internal,
                TenantRole::Member
            ),
            vec![Scope::TimeWrite]
        );
        assert_eq!(
            offered_scopes(None, AccountType::External, TenantRole::Member),
            vec![]
        );
    }

    #[test]
    fn a_refresh_may_narrow_the_granted_scopes_only() {
        let granted = [Scope::TicketsWrite, Scope::TimeRead];
        assert!(narrows(&[Scope::TicketsRead], &granted));
        assert!(narrows(&[Scope::TicketsWrite, Scope::TimeRead], &granted));
        assert!(!narrows(&[Scope::TimeWrite], &granted));
        assert!(narrows(&[], &granted));
    }

    #[test]
    fn pkce_verifiers_and_challenges_have_their_rfc_shape() {
        assert!(valid_code_verifier(&"a".repeat(43)));
        assert!(valid_code_verifier(&format!("{}-._~", "Z9".repeat(62))));
        assert!(!valid_code_verifier(&"a".repeat(42)));
        assert!(!valid_code_verifier(&"a".repeat(129)));
        assert!(!valid_code_verifier(&format!("{}+", "a".repeat(43))));
        assert!(valid_code_challenge(
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        ));
        assert!(!valid_code_challenge(
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-c"
        ));
        assert!(!valid_code_challenge(
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw+cM"
        ));
    }

    fn request() -> AuthorizationRequest {
        AuthorizationRequest {
            response_type: Some("code".to_owned()),
            redirect_uri: Some("https://app.example/cb".to_owned()),
            scope: Some("tickets:read".to_owned()),
            code_challenge: Some("E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM".to_owned()),
            code_challenge_method: Some("S256".to_owned()),
            resource: None,
        }
    }

    #[test]
    fn the_answer_goes_to_a_registered_uri_only() {
        let registered = vec!["https://app.example/cb".to_owned()];
        assert_eq!(
            answer_uri(&request(), &registered).as_deref(),
            Some("https://app.example/cb")
        );
        let unnamed = AuthorizationRequest {
            redirect_uri: None,
            ..request()
        };
        assert_eq!(
            answer_uri(&unnamed, &registered).as_deref(),
            Some("https://app.example/cb")
        );
        let two = vec![
            "https://app.example/cb".to_owned(),
            "https://app.example/b".to_owned(),
        ];
        assert_eq!(answer_uri(&unnamed, &two), None, "which one?");
        let other = AuthorizationRequest {
            redirect_uri: Some("https://evil.example/cb".to_owned()),
            ..request()
        };
        assert_eq!(answer_uri(&other, &registered), None);
    }

    #[test]
    fn an_authorization_request_needs_the_code_flow_and_pkce_s256() {
        let issuer = "https://acme.example.org";
        let uri = || "https://app.example/cb".to_owned();
        let checked = check_authorization(&request(), uri(), issuer).unwrap();
        assert_eq!(checked.scopes, Some(vec![Scope::TicketsRead]));
        assert_eq!(checked.audience, Audience::Tenant, "no resource named");
        assert_eq!(
            checked.code_challenge,
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );

        let error = |r: AuthorizationRequest| check_authorization(&r, uri(), issuer).unwrap_err().error;
        assert_eq!(
            error(AuthorizationRequest {
                response_type: None,
                ..request()
            }),
            "invalid_request"
        );
        assert_eq!(
            error(AuthorizationRequest {
                response_type: Some("token".to_owned()),
                ..request()
            }),
            "unsupported_response_type"
        );
        assert_eq!(
            error(AuthorizationRequest {
                code_challenge: None,
                ..request()
            }),
            "invalid_request"
        );
        assert_eq!(
            error(AuthorizationRequest {
                code_challenge_method: Some("plain".to_owned()),
                ..request()
            }),
            "invalid_request"
        );
        assert_eq!(
            error(AuthorizationRequest {
                code_challenge_method: None,
                ..request()
            }),
            "invalid_request",
            "S256 must be named: the default is plain"
        );
        assert_eq!(
            error(AuthorizationRequest {
                scope: Some("tickets:read email".to_owned()),
                ..request()
            }),
            "invalid_scope"
        );
        assert_eq!(
            error(AuthorizationRequest {
                resource: Some("https://evil.example/mcp".to_owned()),
                ..request()
            }),
            "invalid_target"
        );
        let unnamed = check_authorization(
            &AuthorizationRequest {
                scope: Some(" ".to_owned()),
                ..request()
            },
            uri(),
            issuer,
        )
        .unwrap();
        assert_eq!(unnamed.scopes, None);
        let mcp = AuthorizationRequest {
            resource: Some("https://acme.example.org/mcp/".to_owned()),
            ..request()
        };
        assert_eq!(
            check_authorization(&mcp, uri(), issuer).unwrap().audience,
            Audience::Mcp
        );
        assert_eq!(
            error(AuthorizationRequest {
                resource: Some("https://other.example.org/mcp".to_owned()),
                ..request()
            }),
            "invalid_target",
            "another tenant's MCP server"
        );
    }

    #[test]
    fn a_resource_names_its_audience_under_the_tenants_address() {
        let issuer = "https://acme.example.org";
        assert_eq!(
            Audience::of_resource("https://acme.example.org", issuer),
            Some(Audience::Tenant)
        );
        assert_eq!(
            Audience::of_resource("https://acme.example.org/", issuer),
            Some(Audience::Tenant)
        );
        assert_eq!(
            Audience::of_resource("https://acme.example.org/api/v1", issuer),
            Some(Audience::Api)
        );
        assert_eq!(
            Audience::of_resource("https://acme.example.org/mcp", issuer),
            Some(Audience::Mcp)
        );
        assert_eq!(
            Audience::of_resource("https://acme.example.org/mcp/tools", issuer),
            None
        );
        assert_eq!(Audience::of_resource("http://acme.example.org/mcp", issuer), None);
        assert_eq!(
            Audience::of_resource("https://acme.example.org.evil/mcp", issuer),
            None
        );
        assert_eq!(
            Audience::Mcp.resource("https://acme.example.org/"),
            "https://acme.example.org/mcp"
        );
        for audience in Audience::ALL {
            assert_eq!(Audience::parse(audience.as_str()), Some(audience));
        }
        assert_eq!(Audience::parse("MCP"), None);
    }

    #[test]
    fn a_refresh_token_rotates_once_and_a_reuse_is_caught() {
        assert_eq!(refresh_outcome(None, None, 100, 50), RefreshOutcome::Rotate);
        assert_eq!(refresh_outcome(Some(40), None, 100, 50), RefreshOutcome::Reused);
        assert_eq!(refresh_outcome(Some(40), None, 100, 150), RefreshOutcome::Reused);
        assert_eq!(refresh_outcome(None, None, 100, 100), RefreshOutcome::Refused);
        assert_eq!(refresh_outcome(None, Some(40), 100, 50), RefreshOutcome::Refused);
        assert_eq!(
            refresh_outcome(Some(40), Some(45), 100, 50),
            RefreshOutcome::Refused
        );
    }
}
