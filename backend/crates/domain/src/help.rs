//! The user guide the help menu opens (L17-US06).
//!
//! `HELP_URL` is a template: `{version}` becomes the installed version and
//! `{lang}` each language of the product. By default, the guide in the
//! repository, at the tag of the installed version, so that the guide
//! matches the application.

use std::collections::BTreeMap;

use crate::i18n::SUPPORTED_LOCALES;

/// The guide on GitHub, at the tag of the installed version.
pub const DEFAULT_USER_GUIDE: &str =
    "https://github.com/argoleon/MyLittleBigProjectPlanner/blob/v{version}/docs/{lang}/user-guide/README.md";

/// Whether `template` can be a `HELP_URL`: an absolute HTTP(S) address,
/// without spaces.
pub fn valid_template(template: &str) -> bool {
    (template.starts_with("https://") || template.starts_with("http://"))
        && template.len() > "https://".len()
        && !template.chars().any(char::is_whitespace)
}

/// The guide's address in each language of the product, for `version`.
pub fn user_guide(template: &str, version: &str) -> BTreeMap<&'static str, String> {
    SUPPORTED_LOCALES
        .iter()
        .map(|lang| {
            (
                *lang,
                template.replace("{version}", version).replace("{lang}", lang),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_guide_is_the_repository_at_the_installed_version() {
        let guide = user_guide(DEFAULT_USER_GUIDE, "0.17.0");
        assert_eq!(
            guide["en"],
            "https://github.com/argoleon/MyLittleBigProjectPlanner/blob/v0.17.0/docs/en/user-guide/README.md"
        );
        assert_eq!(
            guide["fr"],
            "https://github.com/argoleon/MyLittleBigProjectPlanner/blob/v0.17.0/docs/fr/user-guide/README.md"
        );
    }

    #[test]
    fn every_language_of_the_product_has_its_guide() {
        let guide = user_guide("https://intranet.example.org/guide/{lang}/", "1.0.0");
        assert_eq!(guide.len(), SUPPORTED_LOCALES.len());
        assert_eq!(guide["fr"], "https://intranet.example.org/guide/fr/");
    }

    #[test]
    fn a_template_without_placeholders_is_the_same_address_everywhere() {
        let guide = user_guide("https://intranet.example.org/guide.pdf", "1.0.0");
        assert!(
            guide
                .values()
                .all(|url| url == "https://intranet.example.org/guide.pdf")
        );
    }

    #[test]
    fn only_absolute_http_addresses_are_templates() {
        assert!(valid_template(DEFAULT_USER_GUIDE));
        assert!(valid_template("http://intranet/guide/{lang}"));
        assert!(!valid_template("/guide/{lang}"));
        assert!(!valid_template("javascript:alert(1)"));
        assert!(!valid_template("https://"));
        assert!(!valid_template("https://intranet/my guide"));
    }
}
