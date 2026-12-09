//! Request portals (specification §11, L13-US01): a portal is attached to a
//! project, has a slug unique in the tenant (its address is
//! `/portal/<slug>`) and a visibility deciding who reaches it. Tenant admins
//! manage portals and can always open one, a draft included, to preview it.

use crate::validation::{FieldError, Violations};

/// Longest name, in characters.
pub const NAME_MAX_CHARS: usize = 100;

/// Shortest and longest slug, in characters.
pub const SLUG_MIN_CHARS: usize = 2;
pub const SLUG_MAX_CHARS: usize = 40;

/// Who can reach a portal (§11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    /// Everyone; without an account only if anonymous access is enabled.
    Public,
    /// Any member of the tenant, internal or external.
    Authenticated,
    /// Internal members of the tenant only.
    Internal,
    /// Invited accounts only, internal or external.
    InvitationOnly,
}

impl Visibility {
    pub const ALL: [Self; 4] = [
        Self::Public,
        Self::Authenticated,
        Self::Internal,
        Self::InvitationOnly,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Authenticated => "authenticated",
            Self::Internal => "internal",
            Self::InvitationOnly => "invitation_only",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == value)
    }

    /// Requesters without an account may be let in (if the portal enables it).
    pub const fn allows_anonymous(self) -> bool {
        matches!(self, Self::Public)
    }

    /// External accounts may sign themselves up.
    pub const fn allows_self_signup(self) -> bool {
        matches!(self, Self::Public | Self::Authenticated)
    }
}

/// What an admin writes of a portal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortalInput {
    pub name: String,
    pub slug: String,
    pub visibility: Visibility,
    pub anonymous_enabled: bool,
    pub self_signup_enabled: bool,
}

impl PortalInput {
    pub fn name(&self) -> &str {
        self.name.trim()
    }

    pub fn slug(&self) -> &str {
        self.slug.trim()
    }
}

/// Whether `slug` is 2 to 40 lower-case letters, digits and single hyphens,
/// starting and ending with a letter or a digit.
pub fn is_valid_slug(slug: &str) -> bool {
    let len = slug.chars().count();
    (SLUG_MIN_CHARS..=SLUG_MAX_CHARS).contains(&len)
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && !slug.contains("--")
}

/// Checks the fields of `input`, each on its own. The options the visibility
/// does not allow are [`options_not_allowed`]'s to report.
pub fn validate(input: &PortalInput) -> Result<(), Vec<FieldError>> {
    let mut v = Violations::new();
    let name = input.name();
    if name.is_empty() {
        v.add("name", "required");
    } else if name.chars().count() > NAME_MAX_CHARS {
        v.add("name", "too_long");
    }
    let slug = input.slug();
    if slug.is_empty() {
        v.add("slug", "required");
    } else if !is_valid_slug(slug) {
        v.add("slug", "format");
    }
    v.into_result()
}

/// The options turned on that the visibility does not allow: anonymous
/// access outside Public, self sign-up outside Public and Authenticated.
pub fn options_not_allowed(input: &PortalInput) -> Vec<FieldError> {
    let mut errors = Vec::new();
    if input.anonymous_enabled && !input.visibility.allows_anonymous() {
        errors.push(FieldError::new("anonymousEnabled", "not_allowed"));
    }
    if input.self_signup_enabled && !input.visibility.allows_self_signup() {
        errors.push(FieldError::new("selfSignupEnabled", "not_allowed"));
    }
    errors
}

/// Who opens a portal, as the tenant sees them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visitor {
    /// No session in this tenant.
    Anonymous,
    /// An internal member of the tenant.
    Internal {
        tenant_admin: bool,
        /// Invited to this portal (L13-US04).
        invited: bool,
    },
    /// An external member of the tenant (customer, supplier).
    External {
        /// Invited to this portal (L13-US04).
        invited: bool,
    },
}

/// What a portal says of itself to decide access.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortalAccess {
    pub visibility: Visibility,
    pub published: bool,
    pub anonymous_enabled: bool,
}

/// The answer to a visitor opening a portal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Granted,
    /// Signing in (or signing up) may let the visitor in.
    SignInRequired,
    /// Signed in, but not allowed in this portal.
    Denied,
    /// Unpublished: requesters cannot tell it from a portal that does not exist.
    NotFound,
}

/// Decides whether `visitor` reaches `portal`. Tenant admins reach every
/// portal, published or not (preview). Otherwise an unpublished portal does
/// not exist; then the visibility decides, an anonymous visitor being asked
/// to sign in wherever an account may get in.
pub fn access(portal: PortalAccess, visitor: Visitor) -> Access {
    if let Visitor::Internal {
        tenant_admin: true, ..
    } = visitor
    {
        return Access::Granted;
    }
    if !portal.published {
        return Access::NotFound;
    }
    match (portal.visibility, visitor) {
        (Visibility::Public, Visitor::Anonymous) if portal.anonymous_enabled => Access::Granted,
        (_, Visitor::Anonymous) => Access::SignInRequired,
        (Visibility::Public | Visibility::Authenticated, _)
        | (Visibility::Internal, Visitor::Internal { .. }) => Access::Granted,
        (Visibility::Internal, Visitor::External { .. }) => Access::Denied,
        (Visibility::InvitationOnly, Visitor::Internal { invited, .. } | Visitor::External { invited }) => {
            if invited {
                Access::Granted
            } else {
                Access::Denied
            }
        }
    }
}

/// Whether a requester (`account`) reaches, on a portal whose project is
/// `portal_project`, the ticket of `project` reported by `reporter`: only
/// the tickets they reported in that project (L13-US03), whatever their
/// permissions on projects.
pub fn reaches_request(project: u128, reporter: Option<u128>, portal_project: u128, account: u128) -> bool {
    project == portal_project && reporter == Some(account)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_requester_reaches_only_the_tickets_they_reported_in_the_portal_project() {
        let (portal_project, other_project, me, someone) = (1, 2, 10, 11);
        assert!(reaches_request(portal_project, Some(me), portal_project, me));
        // Someone else's, even in the same project.
        assert!(!reaches_request(
            portal_project,
            Some(someone),
            portal_project,
            me
        ));
        // Theirs, in another project.
        assert!(!reaches_request(other_project, Some(me), portal_project, me));
        // A reporter erased.
        assert!(!reaches_request(portal_project, None, portal_project, me));
    }

    fn input(visibility: Visibility, anonymous: bool, signup: bool) -> PortalInput {
        PortalInput {
            name: " Support informatique ".to_owned(),
            slug: "support".to_owned(),
            visibility,
            anonymous_enabled: anonymous,
            self_signup_enabled: signup,
        }
    }

    fn portal(visibility: Visibility, published: bool, anonymous_enabled: bool) -> PortalAccess {
        PortalAccess {
            visibility,
            published,
            anonymous_enabled,
        }
    }

    const ANONYMOUS: Visitor = Visitor::Anonymous;
    const INTERNAL: Visitor = Visitor::Internal {
        tenant_admin: false,
        invited: false,
    };
    const INTERNAL_INVITED: Visitor = Visitor::Internal {
        tenant_admin: false,
        invited: true,
    };
    const ADMIN: Visitor = Visitor::Internal {
        tenant_admin: true,
        invited: false,
    };
    const EXTERNAL: Visitor = Visitor::External { invited: false };
    const EXTERNAL_INVITED: Visitor = Visitor::External { invited: true };

    #[test]
    fn visibilities_round_trip() {
        for v in Visibility::ALL {
            assert_eq!(Visibility::parse(v.as_str()), Some(v));
        }
        assert_eq!(Visibility::parse("everyone"), None);
    }

    #[test]
    fn slugs_are_lower_case_words_joined_by_single_hyphens() {
        for ok in [
            "it",
            "support",
            "support-it",
            "a1",
            "2026-helpdesk",
            &"a".repeat(40),
        ] {
            assert!(is_valid_slug(ok), "{ok}");
        }
        for bad in [
            "",
            "a",
            "Support",
            "-it",
            "it-",
            "support--it",
            "support it",
            "café",
            "a_b",
            &"a".repeat(41),
        ] {
            assert!(!is_valid_slug(bad), "{bad}");
        }
    }

    #[test]
    fn a_valid_portal_passes_and_names_are_trimmed() {
        let portal = input(Visibility::Public, true, true);
        assert_eq!(validate(&portal), Ok(()));
        assert_eq!(portal.name(), "Support informatique");
    }

    #[test]
    fn name_and_slug_are_checked() {
        let mut portal = input(Visibility::Public, false, false);
        portal.name = "  ".to_owned();
        portal.slug = String::new();
        let errors = validate(&portal).unwrap_err();
        assert_eq!(
            errors,
            vec![
                FieldError::new("name", "required"),
                FieldError::new("slug", "required")
            ]
        );
        portal.name = "x".repeat(NAME_MAX_CHARS + 1);
        portal.slug = "Support IT".to_owned();
        let errors = validate(&portal).unwrap_err();
        assert_eq!(
            errors,
            vec![
                FieldError::new("name", "too_long"),
                FieldError::new("slug", "format")
            ]
        );
        portal.name = "x".repeat(NAME_MAX_CHARS);
        portal.slug = " support-it ".to_owned();
        assert_eq!(validate(&portal), Ok(()));
        assert_eq!(portal.slug(), "support-it");
    }

    #[test]
    fn anonymous_access_needs_a_public_portal() {
        assert!(options_not_allowed(&input(Visibility::Public, true, false)).is_empty());
        for visibility in [
            Visibility::Authenticated,
            Visibility::Internal,
            Visibility::InvitationOnly,
        ] {
            assert_eq!(
                options_not_allowed(&input(visibility, true, false)),
                vec![FieldError::new("anonymousEnabled", "not_allowed")],
                "{visibility:?}"
            );
        }
    }

    #[test]
    fn self_signup_needs_a_public_or_authenticated_portal() {
        for visibility in [Visibility::Public, Visibility::Authenticated] {
            assert!(options_not_allowed(&input(visibility, false, true)).is_empty());
        }
        assert_eq!(
            options_not_allowed(&input(Visibility::InvitationOnly, true, true)),
            vec![
                FieldError::new("anonymousEnabled", "not_allowed"),
                FieldError::new("selfSignupEnabled", "not_allowed"),
            ]
        );
        assert_eq!(
            options_not_allowed(&input(Visibility::Internal, false, true)),
            vec![FieldError::new("selfSignupEnabled", "not_allowed")]
        );
        // Off is always allowed.
        for visibility in Visibility::ALL {
            assert!(options_not_allowed(&input(visibility, false, false)).is_empty());
        }
    }

    #[test]
    fn tenant_admins_open_every_portal_even_unpublished() {
        for visibility in Visibility::ALL {
            for published in [false, true] {
                for anonymous in [false, true] {
                    assert_eq!(
                        access(portal(visibility, published, anonymous), ADMIN),
                        Access::Granted,
                        "{visibility:?} published={published}"
                    );
                }
            }
        }
    }

    #[test]
    fn an_unpublished_portal_does_not_exist_for_anyone_else() {
        for visibility in Visibility::ALL {
            for visitor in [ANONYMOUS, INTERNAL, INTERNAL_INVITED, EXTERNAL, EXTERNAL_INVITED] {
                assert_eq!(
                    access(portal(visibility, false, true), visitor),
                    Access::NotFound,
                    "{visibility:?} {visitor:?}"
                );
            }
        }
    }

    /// Every cell of the published matrix: visibility × visitor, with
    /// anonymous access on and off.
    #[test]
    fn the_visibility_decides_for_a_published_portal() {
        use Access::{Denied, Granted, SignInRequired};
        let visitors = [ANONYMOUS, INTERNAL, INTERNAL_INVITED, EXTERNAL, EXTERNAL_INVITED];
        let expected: [(Visibility, bool, [Access; 5]); 8] = [
            (
                Visibility::Public,
                true,
                [Granted, Granted, Granted, Granted, Granted],
            ),
            (
                Visibility::Public,
                false,
                [SignInRequired, Granted, Granted, Granted, Granted],
            ),
            (
                Visibility::Authenticated,
                true,
                [SignInRequired, Granted, Granted, Granted, Granted],
            ),
            (
                Visibility::Authenticated,
                false,
                [SignInRequired, Granted, Granted, Granted, Granted],
            ),
            (
                Visibility::Internal,
                true,
                [SignInRequired, Granted, Granted, Denied, Denied],
            ),
            (
                Visibility::Internal,
                false,
                [SignInRequired, Granted, Granted, Denied, Denied],
            ),
            (
                Visibility::InvitationOnly,
                true,
                [SignInRequired, Denied, Granted, Denied, Granted],
            ),
            (
                Visibility::InvitationOnly,
                false,
                [SignInRequired, Denied, Granted, Denied, Granted],
            ),
        ];
        for (visibility, anonymous, answers) in expected {
            for (visitor, answer) in visitors.iter().zip(answers) {
                assert_eq!(
                    access(portal(visibility, true, anonymous), *visitor),
                    answer,
                    "{visibility:?} anonymous={anonymous} {visitor:?}"
                );
            }
        }
    }
}
