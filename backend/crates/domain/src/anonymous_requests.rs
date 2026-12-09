//! Requests without an account on a portal (specification §11, §14,
//! L13-US05).
//!
//! A public portal with anonymous access takes requests from an email
//! alone. The requester gets an emailed tracking link: it shows the request
//! (public status, public comments, clean attachments) and takes their
//! comments, never any other ticket. Abuse is held back by a proof-of-work
//! captcha ([`crate::captcha`]), an invisible honeypot field and limits per
//! address and per email.
//!
//! Once the email is proven by an account of the tenant (a verified
//! sign-up, an accepted invitation, or a member opening the emailed link),
//! the requester's tickets are attached to that account: it becomes their
//! reporter, and the author of their comments.

use std::time::Duration;

/// Default number of anonymous requests per address, and per email, in
/// [`ANONYMOUS_WINDOW`] (`PORTAL_ANONYMOUS_HOURLY_LIMIT`).
pub const DEFAULT_HOURLY_LIMIT: u32 = 5;

/// Highest value accepted for the hourly limit.
pub const MAX_HOURLY_LIMIT: u32 = 1000;

/// The window of the anonymous request limits.
pub const ANONYMOUS_WINDOW: Duration = Duration::from_secs(60 * 60);

/// Captcha challenges one address may ask for in [`ANONYMOUS_WINDOW`]: a
/// form opened, a solution refused or a request rejected asks for another.
pub const MAX_CHALLENGES_PER_IP: u32 = 60;

/// What an anonymous submission gets, checked in this order: a filled
/// honeypot, the captcha, then the limits. The proof of work comes before
/// the limits, so that nothing is told without it; the limits count the
/// requests received, not the attempts, so that a form corrected after an
/// error does not use up the budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screening {
    Accepted,
    /// The honeypot field holds something: only a bot fills it.
    Honeypot,
    /// No challenge, an expired or used one, or a wrong solution.
    CaptchaInvalid,
    /// The address or the email sent `limit` requests already in the window.
    TooMany,
}

/// Screens an anonymous submission: `honeypot` is the hidden field as
/// sent, `captcha_solved` whether its challenge was solved, `ip_count` and
/// `email_count` the requests received from the address and the email in
/// the window, before this one.
pub fn screen(
    honeypot: Option<&str>,
    captcha_solved: bool,
    ip_count: u32,
    email_count: u32,
    limit: u32,
) -> Screening {
    if honeypot.is_some_and(|value| !value.is_empty()) {
        Screening::Honeypot
    } else if !captcha_solved {
        Screening::CaptchaInvalid
    } else if ip_count >= limit || email_count >= limit {
        Screening::TooMany
    } else {
        Screening::Accepted
    }
}

/// Whether `limit` is an accepted hourly limit.
pub const fn valid_limit(limit: u32) -> bool {
    limit >= 1 && limit <= MAX_HOURLY_LIMIT
}

/// What opening a tracking link does about the account of its email.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnOpen {
    /// No active member has this email.
    Nothing,
    /// The link proves the email of an active member: attach the
    /// requester's tickets that have no reporter yet (those sent without an
    /// account since the last time included).
    Attach,
}

/// What opening a link does: `member_active` is `None` when no member of
/// the tenant has the requester's email.
pub const fn on_open(member_active: Option<bool>) -> OnOpen {
    match member_active {
        Some(true) => OnOpen::Attach,
        _ => OnOpen::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_limit_is_five_an_hour() {
        assert_eq!(DEFAULT_HOURLY_LIMIT, 5);
        assert_eq!(ANONYMOUS_WINDOW.as_secs(), 3600);
        assert!(valid_limit(DEFAULT_HOURLY_LIMIT));
        assert!(valid_limit(1));
        assert!(valid_limit(MAX_HOURLY_LIMIT));
        assert!(!valid_limit(0));
        assert!(!valid_limit(MAX_HOURLY_LIMIT + 1));
    }

    #[test]
    fn a_filled_honeypot_is_rejected_before_anything_else() {
        assert_eq!(screen(Some("http://spam"), false, 99, 99, 5), Screening::Honeypot);
        assert_eq!(screen(Some("x"), true, 0, 0, 5), Screening::Honeypot);
        // An empty honeypot is what a person sends.
        assert_eq!(screen(Some(""), true, 0, 0, 5), Screening::Accepted);
        assert_eq!(screen(None, true, 0, 0, 5), Screening::Accepted);
    }

    #[test]
    fn the_captcha_comes_before_the_limits() {
        assert_eq!(screen(None, false, 0, 0, 5), Screening::CaptchaInvalid);
        assert_eq!(screen(None, false, 99, 99, 5), Screening::CaptchaInvalid);
    }

    #[test]
    fn the_limits_count_the_requests_received_per_address_and_per_email() {
        assert_eq!(screen(None, true, 4, 4, 5), Screening::Accepted);
        assert_eq!(screen(None, true, 5, 0, 5), Screening::TooMany);
        assert_eq!(screen(None, true, 0, 5, 5), Screening::TooMany);
        assert_eq!(screen(None, true, 0, 0, 1), Screening::Accepted);
        assert_eq!(screen(None, true, 1, 0, 1), Screening::TooMany);
    }

    #[test]
    fn opening_a_link_attaches_the_tickets_to_an_active_member() {
        assert_eq!(on_open(None), OnOpen::Nothing);
        assert_eq!(on_open(Some(true)), OnOpen::Attach);
        // A suspended member gets nothing.
        assert_eq!(on_open(Some(false)), OnOpen::Nothing);
    }
}
