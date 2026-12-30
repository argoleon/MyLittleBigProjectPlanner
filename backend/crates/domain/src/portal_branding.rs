//! Appearance and quotas of a request portal (specification §11,
//! L13-US07): its brand color, welcome headline and logo, and the rate
//! limits of its routes, kept apart from the application's.

use std::collections::BTreeMap;

use crate::attachments::ImageKind;
use crate::validation::FieldError;

/// Longest welcome headline, in characters once trimmed.
pub const WELCOME_MAX_CHARS: usize = 120;

/// Largest logo accepted, in bytes.
pub const LOGO_MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Largest logo read: wider or taller images are refused.
pub const LOGO_SOURCE_MAX_PIXELS: u32 = 4096;
/// The re-encoded logo fits this box (twice the header's size, for sharp
/// screens); smaller logos keep their size.
pub const LOGO_MAX_WIDTH: u32 = 480;
pub const LOGO_MAX_HEIGHT: u32 = 128;

/// The brand color `input` as stored, `#rrggbb` in lower case; none if it
/// is not a six-digit hexadecimal color.
pub fn parse_color(input: &str) -> Option<String> {
    let hex = input.trim().strip_prefix('#')?;
    (hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("#{}", hex.to_ascii_lowercase()))
}

/// The welcome headline as stored: each text trimmed, its line breaks and
/// runs of spaces made single spaces, empty ones left out.
pub fn clean_welcome(translations: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    translations
        .iter()
        .map(|(locale, text)| {
            (
                locale.clone(),
                text.split_whitespace().collect::<Vec<_>>().join(" "),
            )
        })
        .filter(|(_, text)| !text.is_empty())
        .collect()
}

/// Checks an appearance: the color, when given, and the welcome headline
/// (`welcomeTranslations`, optional, in supported languages).
pub fn validate(color: Option<&str>, welcome: &BTreeMap<String, String>) -> Result<(), Vec<FieldError>> {
    let mut errors = Vec::new();
    if color.is_some_and(|c| parse_color(c).is_none()) {
        errors.push(FieldError::new("brandColor", "format"));
    }
    if let Err(more) = crate::request_types::validate_optional(
        "welcomeTranslations",
        &clean_welcome(welcome),
        WELCOME_MAX_CHARS,
    ) {
        errors.extend(more);
    }
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

/// Whether a logo of `kind` is taken: PNG, JPEG or WebP (no animation).
pub const fn logo_kind_accepted(kind: ImageKind) -> bool {
    matches!(kind, ImageKind::Png | ImageKind::Jpeg | ImageKind::WebP)
}

/// Why a logo is not announced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogoRefusal {
    Empty,
    TooLarge,
    /// Not announced as a PNG, JPEG or WebP image.
    Unsupported,
}

impl LogoRefusal {
    /// The field it is about, and its code.
    pub const fn error(self) -> (&'static str, &'static str) {
        match self {
            Self::Empty => ("size", "empty"),
            Self::TooLarge => ("size", "too_large"),
            Self::Unsupported => ("mediaType", "unsupported"),
        }
    }
}

/// Checks a logo announced with `size` bytes of `media_type`.
pub fn check_logo(size: u64, media_type: &str) -> Result<(), LogoRefusal> {
    if size == 0 {
        return Err(LogoRefusal::Empty);
    }
    if size > LOGO_MAX_BYTES {
        return Err(LogoRefusal::TooLarge);
    }
    match media_type.trim().to_ascii_lowercase().as_str() {
        "image/png" | "image/jpeg" | "image/webp" => Ok(()),
        _ => Err(LogoRefusal::Unsupported),
    }
}

/// The size of a logo of `width` × `height` once fitted in
/// [`LOGO_MAX_WIDTH`] × [`LOGO_MAX_HEIGHT`], its proportions kept; never
/// enlarged.
pub fn fitted_size(width: u32, height: u32) -> (u32, u32) {
    if width <= LOGO_MAX_WIDTH && height <= LOGO_MAX_HEIGHT {
        return (width.max(1), height.max(1));
    }
    let scale = f64::min(
        f64::from(LOGO_MAX_WIDTH) / f64::from(width),
        f64::from(LOGO_MAX_HEIGHT) / f64::from(height),
    );
    // In range: both factors are below one and the sides fit in u32.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let fit = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
    (fit(width), fit(height))
}

// --- Quotas -----------------------------------------------------------------

/// Default requests a minute to one portal (`PORTAL_RATE_LIMIT_PER_MINUTE`).
pub const DEFAULT_PORTAL_LIMIT: u32 = 300;
/// Default requests a minute to all the portals of a tenant
/// (`PORTAL_TENANT_RATE_LIMIT_PER_MINUTE`).
pub const DEFAULT_TENANT_LIMIT: u32 = 1000;
/// Default requests a minute to portals from one address
/// (`PORTAL_ADDRESS_RATE_LIMIT_PER_MINUTE`): under a portal's own limit, so
/// that one visitor never uses it up for the others.
pub const DEFAULT_ADDRESS_LIMIT: u32 = 120;
/// The window of the counters.
pub const QUOTA_WINDOW_SECS: u64 = 60;

/// Whether `limit` requests a minute is a limit a portal or the
/// configuration may set.
pub const fn valid_limit(limit: u32) -> bool {
    limit >= 1 && limit <= 100_000
}

/// The limits of portal traffic the configuration sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuotaDefaults {
    /// Of one portal, unless it sets its own.
    pub portal: u32,
    /// Of all the portals of a tenant together.
    pub tenant: u32,
    /// Of one address, on every portal.
    pub address: u32,
}

impl Default for QuotaDefaults {
    fn default() -> Self {
        Self {
            portal: DEFAULT_PORTAL_LIMIT,
            tenant: DEFAULT_TENANT_LIMIT,
            address: DEFAULT_ADDRESS_LIMIT,
        }
    }
}

/// The limits applying to a portal: its own if it sets one, else the
/// default; and the tenant's, shared by its portals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub portal: u32,
    pub tenant: u32,
}

/// The limits of a portal setting `own` (none: the default).
pub fn limits(own: Option<u32>, defaults: QuotaDefaults) -> Limits {
    Limits {
        portal: own.filter(|l| valid_limit(*l)).unwrap_or(defaults.portal),
        tenant: defaults.tenant,
    }
}

/// What the counters of a request say, for its `RateLimit-*` headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quota {
    /// Served, or answered 429.
    pub allowed: bool,
    /// The limit of the counter closest to its end.
    pub limit: u32,
    pub remaining: u32,
    /// Seconds before the window ends.
    pub reset: u64,
}

/// The quota of a request that made the portal's counter `portal` and the
/// tenant's `tenant` in this window, `reset` seconds before its end: allowed
/// while both are within their limits; the headers tell of the counter with
/// the fewest requests left.
pub fn quota(portal: u32, tenant: u32, limits: Limits, reset: u64) -> Quota {
    let left = |count: u32, limit: u32| limit.saturating_sub(count);
    let (limit, remaining) = if left(portal, limits.portal) <= left(tenant, limits.tenant) {
        (limits.portal, left(portal, limits.portal))
    } else {
        (limits.tenant, left(tenant, limits.tenant))
    };
    Quota {
        allowed: portal <= limits.portal && tenant <= limits.tenant,
        limit,
        remaining,
        reset,
    }
}

/// The quota of a request that made the counter of its address `count` in
/// this window, `reset` seconds before its end.
pub const fn address_quota(count: u32, limit: u32, reset: u64) -> Quota {
    Quota {
        allowed: count <= limit,
        limit,
        remaining: limit.saturating_sub(count),
        reset,
    }
}

/// Of two quotas a request fits in, the one with the fewest requests left.
#[must_use]
pub const fn tightest(a: Quota, b: Quota) -> Quota {
    if a.remaining <= b.remaining { a } else { b }
}

/// The window an instant `epoch_secs` falls in, and the seconds left in it:
/// windows are aligned on the minute, the same on every API instance.
pub const fn window_of(epoch_secs: u64) -> (u64, u64) {
    (
        epoch_secs / QUOTA_WINDOW_SECS,
        QUOTA_WINDOW_SECS - epoch_secs % QUOTA_WINDOW_SECS,
    )
}

/// The slug of the portal a request path (`/api/v1/portal/<slug>/…`)
/// addresses; none for any other route, the portals' administration
/// (`/api/v1/portals/…`) included.
pub fn portal_of_path(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("/api/v1/portal/")?;
    let slug = rest.split('/').next()?;
    (!slug.is_empty()).then_some(slug)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_has_a_quota_of_its_own() {
        let within = address_quota(120, 120, 30);
        assert!(within.allowed);
        assert_eq!((within.limit, within.remaining, within.reset), (120, 0, 30));
        let over = address_quota(121, 120, 30);
        assert!(!over.allowed);
        assert_eq!(over.remaining, 0);
        // One address alone never reaches a portal's default limit.
        const { assert!(DEFAULT_ADDRESS_LIMIT < DEFAULT_PORTAL_LIMIT) };
    }

    #[test]
    fn answers_tell_of_the_quota_with_the_fewest_requests_left() {
        let (few, many) = (address_quota(9, 10, 30), address_quota(1, 10, 30));
        assert_eq!(tightest(few, many), few);
        assert_eq!(tightest(many, few), few);
    }

    fn labels(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(l, t)| ((*l).to_owned(), (*t).to_owned()))
            .collect()
    }

    #[test]
    fn colors_are_six_hexadecimal_digits_stored_in_lower_case() {
        assert_eq!(parse_color("#0B6E4F").as_deref(), Some("#0b6e4f"));
        assert_eq!(parse_color(" #769cdf ").as_deref(), Some("#769cdf"));
        for wrong in [
            "0b6e4f",
            "#0b6e4",
            "#0b6e4f0",
            "#0b6e4g",
            "#fff",
            "",
            "#",
            "rgb(0,0,0)",
            "#０b6e4f",
        ] {
            assert_eq!(parse_color(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn the_welcome_headline_is_one_line_and_optional() {
        let cleaned = clean_welcome(&labels(&[
            ("fr", "  Comment\npouvons-nous   vous aider ? "),
            ("en", "   "),
        ]));
        assert_eq!(cleaned, labels(&[("fr", "Comment pouvons-nous vous aider ?")]));
        assert!(validate(None, &BTreeMap::new()).is_ok());
        assert!(validate(Some("#769CDF"), &labels(&[("en", "How can we help?")])).is_ok());
    }

    #[test]
    fn a_wrong_color_and_wrong_headlines_are_named() {
        let long = "x".repeat(WELCOME_MAX_CHARS + 1);
        let errors = validate(Some("blue"), &labels(&[("de", "Hallo"), ("en", &long)])).unwrap_err();
        let named: Vec<(String, &str)> = errors.into_iter().map(|e| (e.field, e.code)).collect();
        assert_eq!(
            named,
            vec![
                ("brandColor".to_owned(), "format"),
                ("welcomeTranslations.de".to_owned(), "unsupported_locale"),
                ("welcomeTranslations.en".to_owned(), "too_long"),
            ]
        );
        let exact = "x".repeat(WELCOME_MAX_CHARS);
        assert!(validate(None, &labels(&[("fr", &exact)])).is_ok());
    }

    #[test]
    fn logos_are_small_png_jpeg_or_webp_images() {
        assert_eq!(check_logo(1, "image/png"), Ok(()));
        assert_eq!(check_logo(LOGO_MAX_BYTES, "IMAGE/JPEG"), Ok(()));
        assert_eq!(check_logo(10, "image/webp"), Ok(()));
        assert_eq!(check_logo(0, "image/png"), Err(LogoRefusal::Empty));
        assert_eq!(
            check_logo(LOGO_MAX_BYTES + 1, "image/png"),
            Err(LogoRefusal::TooLarge)
        );
        for refused in ["image/svg+xml", "image/gif", "text/html", ""] {
            assert_eq!(
                check_logo(10, refused),
                Err(LogoRefusal::Unsupported),
                "{refused}"
            );
        }
        assert!(logo_kind_accepted(ImageKind::Png) && logo_kind_accepted(ImageKind::WebP));
        assert!(!logo_kind_accepted(ImageKind::Gif));
        assert_eq!(LogoRefusal::Unsupported.error(), ("mediaType", "unsupported"));
    }

    #[test]
    fn logos_fit_their_box_without_being_enlarged() {
        assert_eq!(fitted_size(200, 50), (200, 50));
        assert_eq!(fitted_size(960, 128), (480, 64));
        assert_eq!(fitted_size(400, 400), (128, 128));
        assert_eq!(fitted_size(4096, 10), (480, 1));
        assert_eq!(fitted_size(LOGO_MAX_WIDTH, LOGO_MAX_HEIGHT), (480, 128));
    }

    #[test]
    fn a_portal_takes_its_own_limit_or_the_default_and_shares_the_tenants() {
        let defaults = QuotaDefaults {
            portal: 300,
            tenant: 1000,
            address: 120,
        };
        assert_eq!(
            limits(None, defaults),
            Limits {
                portal: 300,
                tenant: 1000
            }
        );
        assert_eq!(
            limits(Some(20), defaults),
            Limits {
                portal: 20,
                tenant: 1000
            }
        );
        assert_eq!(
            limits(Some(0), defaults),
            Limits {
                portal: 300,
                tenant: 1000
            },
            "invalid: default"
        );
        assert_eq!(
            QuotaDefaults::default(),
            QuotaDefaults {
                portal: 300,
                tenant: 1000,
                address: 120,
            }
        );
        assert!(valid_limit(1) && valid_limit(100_000));
        assert!(!valid_limit(0) && !valid_limit(100_001));
    }

    #[test]
    fn a_request_passes_while_both_counters_are_within_their_limits() {
        let limits = Limits {
            portal: 3,
            tenant: 10,
        };
        assert_eq!(
            quota(1, 1, limits, 42),
            Quota {
                allowed: true,
                limit: 3,
                remaining: 2,
                reset: 42
            }
        );
        assert_eq!(
            quota(3, 5, limits, 42),
            Quota {
                allowed: true,
                limit: 3,
                remaining: 0,
                reset: 42
            }
        );
        assert_eq!(
            quota(4, 5, limits, 42),
            Quota {
                allowed: false,
                limit: 3,
                remaining: 0,
                reset: 42
            }
        );
        // The tenant's counter, fuller, is the one told; and it refuses.
        assert_eq!(
            quota(1, 11, limits, 7),
            Quota {
                allowed: false,
                limit: 10,
                remaining: 0,
                reset: 7
            }
        );
        assert_eq!(
            quota(1, 9, limits, 7),
            Quota {
                allowed: true,
                limit: 10,
                remaining: 1,
                reset: 7
            }
        );
    }

    #[test]
    fn windows_are_aligned_on_the_minute() {
        assert_eq!(window_of(0), (0, 60));
        assert_eq!(window_of(59), (0, 1));
        assert_eq!(window_of(60), (1, 60));
        assert_eq!(window_of(125), (2, 55));
    }

    #[test]
    fn only_the_routes_of_a_portal_count() {
        assert_eq!(portal_of_path("/api/v1/portal/it-support"), Some("it-support"));
        assert_eq!(
            portal_of_path("/api/v1/portal/it-support/requests/SUP-1"),
            Some("it-support")
        );
        assert_eq!(portal_of_path("/api/v1/portal/"), None);
        assert_eq!(portal_of_path("/api/v1/portals/0193"), None);
        assert_eq!(portal_of_path("/api/v1/portals"), None);
        assert_eq!(portal_of_path("/api/v1/issues/SUP-1"), None);
    }
}
