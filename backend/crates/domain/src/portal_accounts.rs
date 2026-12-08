//! External accounts of the request portal (specification §11, §14,
//! L13-US04): invitations to a portal, self sign-up with a verified email,
//! sign-in with a password or a magic link.
//!
//! Internal members keep signing in through the application, under the
//! tenant's policy (SSO, two-step verification): the portal's own sign-in,
//! its magic links and its password resets serve external accounts only.
//! Proving an email (opening an invitation or a sign-up link) signs an
//! external account in, as a magic link does.

use std::time::Duration;

use crate::members::INVITATION_LIFETIME;
use crate::portals::{Access, PortalAccess, Visibility, Visitor, access};

/// Lifetime of a portal invitation link: the one of tenant invitations.
pub const PORTAL_INVITATION_LIFETIME: Duration = INVITATION_LIFETIME;

/// Lifetime of the link verifying the email of a self sign-up.
pub const SIGN_UP_LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);

/// Lifetime of a magic link.
pub const MAGIC_LINK_LIFETIME: Duration = Duration::from_secs(15 * 60);

/// Most sign-up, magic link or password reset emails per email address and
/// tenant in a sign-in window: more requests are accepted, nothing is sent.
pub const MAX_EMAILS_PER_ADDRESS: u32 = 3;

/// Whether a portal of this visibility takes invitations: every one but
/// Internal, which external accounts never reach and every internal member
/// already does.
pub const fn takes_invitations(visibility: Visibility) -> bool {
    !matches!(visibility, Visibility::Internal)
}

/// The account behind an email, as the tenant sees it, when its owner
/// proves the email (invitation, sign-up link).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    /// No account has this email.
    Nobody,
    /// An account of other tenants only.
    OtherTenants,
    /// A member of this tenant.
    Member { internal: bool, active: bool },
}

/// What proving the email does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Joining {
    /// Creates the external account, with the name and password chosen
    /// then, and signs it in.
    CreateAccount,
    /// The existing account joins the tenant as an external member, its
    /// password unchanged, and is signed in.
    JoinTenant,
    /// An external member already: signed in.
    SignIn,
    /// An internal member: signs in through the application (its policy).
    OrganizationSignIn,
    /// A suspended member: nothing opens.
    Suspended,
}

/// What proving the email of `holder` does.
pub const fn joining(holder: Holder) -> Joining {
    match holder {
        Holder::Nobody => Joining::CreateAccount,
        Holder::OtherTenants => Joining::JoinTenant,
        Holder::Member { active: false, .. } => Joining::Suspended,
        Holder::Member { internal: true, .. } => Joining::OrganizationSignIn,
        Holder::Member { internal: false, .. } => Joining::SignIn,
    }
}

impl Joining {
    /// The person chooses a name and a password first.
    pub const fn needs_credentials(self) -> bool {
        matches!(self, Self::CreateAccount)
    }

    /// An external session opens.
    pub const fn signs_in(self) -> bool {
        matches!(self, Self::CreateAccount | Self::JoinTenant | Self::SignIn)
    }
}

/// The answer to a password typed on the portal's sign-in page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordSignIn {
    /// An active external member with the right password.
    SignedIn,
    /// The right password of an active internal member: sign in through
    /// the application. Told only once the password is right.
    OrganizationSignIn,
    /// Unknown email, wrong password or suspended member, all alike.
    Invalid,
}

/// The answer to a password sign-in of a member (`None`: unknown email).
pub const fn password_sign_in(member: Option<(bool, bool)>, password_matches: bool) -> PasswordSignIn {
    match member {
        Some((internal, true)) if password_matches => {
            if internal {
                PasswordSignIn::OrganizationSignIn
            } else {
                PasswordSignIn::SignedIn
            }
        }
        _ => PasswordSignIn::Invalid,
    }
}

/// Whether a member gets a magic link, or a password reset link, for a
/// portal: an active external member the portal lets in.
pub fn gets_portal_link(portal: PortalAccess, internal: bool, active: bool, invited: bool) -> bool {
    !internal && active && access(portal, Visitor::External { invited }) == Access::Granted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_portal_but_internal_takes_invitations() {
        assert!(takes_invitations(Visibility::Public));
        assert!(takes_invitations(Visibility::Authenticated));
        assert!(takes_invitations(Visibility::InvitationOnly));
        assert!(!takes_invitations(Visibility::Internal));
    }

    #[test]
    fn lifetimes_are_minutes_for_magic_links_a_day_for_sign_ups_a_week_for_invitations() {
        assert_eq!(MAGIC_LINK_LIFETIME.as_secs(), 15 * 60);
        assert_eq!(SIGN_UP_LIFETIME.as_secs(), 24 * 3600);
        assert_eq!(PORTAL_INVITATION_LIFETIME.as_secs(), 7 * 24 * 3600);
    }

    #[test]
    fn proving_an_email_creates_joins_or_signs_in() {
        assert_eq!(joining(Holder::Nobody), Joining::CreateAccount);
        assert_eq!(joining(Holder::OtherTenants), Joining::JoinTenant);
        let external = Holder::Member {
            internal: false,
            active: true,
        };
        assert_eq!(joining(external), Joining::SignIn);
        let internal = Holder::Member {
            internal: true,
            active: true,
        };
        assert_eq!(joining(internal), Joining::OrganizationSignIn);
        for internal in [true, false] {
            let suspended = Holder::Member {
                internal,
                active: false,
            };
            assert_eq!(joining(suspended), Joining::Suspended);
        }
    }

    #[test]
    fn only_a_new_account_chooses_credentials_and_internal_members_never_get_a_portal_session() {
        assert!(Joining::CreateAccount.needs_credentials());
        assert!(!Joining::JoinTenant.needs_credentials());
        assert!(Joining::CreateAccount.signs_in());
        assert!(Joining::JoinTenant.signs_in());
        assert!(Joining::SignIn.signs_in());
        assert!(!Joining::OrganizationSignIn.signs_in());
        assert!(!Joining::Suspended.signs_in());
    }

    #[test]
    fn the_portal_password_signs_in_active_external_members_only() {
        let external = Some((false, true));
        let internal = Some((true, true));
        let suspended = Some((false, false));
        assert_eq!(password_sign_in(external, true), PasswordSignIn::SignedIn);
        assert_eq!(password_sign_in(external, false), PasswordSignIn::Invalid);
        assert_eq!(
            password_sign_in(internal, true),
            PasswordSignIn::OrganizationSignIn
        );
        // A wrong password tells nothing about the account.
        assert_eq!(password_sign_in(internal, false), PasswordSignIn::Invalid);
        assert_eq!(password_sign_in(suspended, true), PasswordSignIn::Invalid);
        assert_eq!(password_sign_in(None, true), PasswordSignIn::Invalid);
    }

    fn portal(visibility: Visibility) -> PortalAccess {
        PortalAccess {
            visibility,
            published: true,
            anonymous_enabled: false,
        }
    }

    #[test]
    fn portal_links_go_to_active_external_members_the_portal_lets_in() {
        let open = portal(Visibility::Authenticated);
        assert!(gets_portal_link(open, false, true, false));
        // Internal members sign in through the application.
        assert!(!gets_portal_link(open, true, true, false));
        assert!(!gets_portal_link(open, false, false, false), "suspended");
        // An invitation-only portal: invited accounts only.
        let invited_only = portal(Visibility::InvitationOnly);
        assert!(!gets_portal_link(invited_only, false, true, false));
        assert!(gets_portal_link(invited_only, false, true, true));
        // Neither an internal portal nor an unpublished one.
        assert!(!gets_portal_link(portal(Visibility::Internal), false, true, true));
        let draft = PortalAccess {
            published: false,
            ..open
        };
        assert!(!gets_portal_link(draft, false, true, true));
    }
}
