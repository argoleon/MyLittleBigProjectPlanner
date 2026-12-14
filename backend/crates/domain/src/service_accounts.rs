//! Service accounts (L15-US04, specification §3, §14, §15): principals of one
//! tenant that automations act as. A service account is not a person: it has
//! no password and no email, never signs in to the web interface, and holds
//! no personal data (notifications, watched tickets, time entries,
//! dashboards, saved filters, exports). Tenant admins give it a tenant role
//! and node roles, and issue it API tokens like personal ones.

use crate::account::TenantRole;
use crate::validation::{FieldError, Violations};

/// The longest name, in characters.
pub const NAME_MAX_CHARS: usize = 100;
/// The longest description, in characters.
pub const DESCRIPTION_MAX_CHARS: usize = 500;
/// The most tokens of a service account that still work at once, as for a
/// member's personal tokens.
pub const MAX_ACTIVE_TOKENS: i64 = 50;

/// What a tenant admin sets on a service account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Details {
    pub name: String,
    pub description: Option<String>,
    pub tenant_role: TenantRole,
}

/// `details` trimmed, an empty description left out, if its name is given
/// and both fit; else the field errors (`name` `required` or `too_long`,
/// `description` `too_long`).
pub fn validate(details: Details) -> Result<Details, Vec<FieldError>> {
    let Details {
        name,
        description,
        tenant_role,
    } = details;
    let mut violations = Violations::new();
    let name = name.trim().to_owned();
    if name.is_empty() {
        violations.add("name", "required");
    } else if name.chars().count() > NAME_MAX_CHARS {
        violations.add("name", "too_long");
    }
    let description = description
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty());
    if description
        .as_ref()
        .is_some_and(|text| text.chars().count() > DESCRIPTION_MAX_CHARS)
    {
        violations.add("description", "too_long");
    }
    violations.into_result().map(|()| Details {
        name,
        description,
        tenant_role,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn details(name: &str, description: Option<&str>) -> Details {
        Details {
            name: name.to_owned(),
            description: description.map(str::to_owned),
            tenant_role: TenantRole::Member,
        }
    }

    #[test]
    fn a_service_account_is_named_and_may_be_described() {
        let checked = validate(details("  ERP sync  ", Some("  Nightly import  "))).unwrap();
        assert_eq!(checked.name, "ERP sync");
        assert_eq!(checked.description.as_deref(), Some("Nightly import"));
        assert_eq!(
            validate(details("ERP sync", Some("   "))).unwrap().description,
            None
        );
        assert_eq!(
            validate(details(
                &"é".repeat(NAME_MAX_CHARS),
                Some(&"d".repeat(DESCRIPTION_MAX_CHARS))
            ))
            .unwrap()
            .name
            .chars()
            .count(),
            NAME_MAX_CHARS
        );
    }

    #[test]
    fn a_missing_name_or_too_long_texts_are_refused() {
        let codes = |details: Details| -> Vec<(String, &'static str)> {
            validate(details)
                .unwrap_err()
                .into_iter()
                .map(|error| (error.field, error.code))
                .collect()
        };
        assert_eq!(codes(details("  ", None)), vec![("name".to_owned(), "required")]);
        assert_eq!(
            codes(details(
                &"n".repeat(NAME_MAX_CHARS + 1),
                Some(&"d".repeat(DESCRIPTION_MAX_CHARS + 1))
            )),
            vec![
                ("name".to_owned(), "too_long"),
                ("description".to_owned(), "too_long")
            ]
        );
    }
}
