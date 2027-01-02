//! Request types of a portal (specification §11, L13-US02): what a
//! requester picks on a portal, each with a form built from the fields of
//! the portal's project.
//!
//! A request type targets an issue type of the project's configuration
//! (neither a sub-task type, which needs a parent, nor a milestone type)
//! and lists the fields of its form, in their order:
//!
//! * the built-in ones: the summary (always there, always required), the
//!   description, the priority and the due date;
//! * the custom fields of the configuration that apply to the type and are
//!   not hidden at creation, except the kinds that would show requesters
//!   internal data (people, groups, tickets) and the system fields, which
//!   are the team's estimates.
//!
//! A field required at creation by the configuration stays on the form and
//! stays required ([`validate`]). The configuration may change after the
//! form was built: the form is resolved when it is read ([`effective`]),
//! like a screen, the fields now required added at the end and those now
//! hidden or gone left out; a request type whose issue type is gone, or
//! that needs a field a portal cannot offer, is unavailable.
//!
//! Requesters see a public label for each status: the portal's own if it
//! set one, else the configuration's portal label, else the label of the
//! status category ([`public_status_label`]); never the internal name.

use std::collections::{BTreeMap, BTreeSet};

use crate::fields::{Kind, Mode, Rules, Step, mode};
use crate::i18n;
use crate::validation::{FieldError, Violations};
use crate::workflows::Category;

/// Translations: one text per language.
pub type Labels = BTreeMap<String, String>;

/// Longest name of a request type, in characters, per language.
pub const NAME_MAX_CHARS: usize = 80;
/// Longest description of a request type, per language.
pub const DESCRIPTION_MAX_CHARS: usize = 300;
/// Longest label of a field on a form, per language.
pub const LABEL_MAX_CHARS: usize = 80;
/// Longest help text of a field on a form, per language.
pub const HELP_MAX_CHARS: usize = 200;
/// Longest public label of a status, per language.
pub const STATUS_LABEL_MAX_CHARS: usize = 60;
/// Most fields on a form.
pub const MAX_FIELDS: usize = 30;
/// Most request types on a portal.
pub const MAX_REQUEST_TYPES: usize = 50;

/// A ticket attribute a form may hold, outside the configuration's fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Builtin {
    Summary,
    Description,
    Priority,
    DueDate,
}

impl Builtin {
    pub const ALL: [Self; 4] = [Self::Summary, Self::Description, Self::Priority, Self::DueDate];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Summary => "summary",
            Self::Description => "description",
            Self::Priority => "priority",
            Self::DueDate => "due_date",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.as_str() == raw)
    }

    /// Its label on a form in `locale` (French or English).
    pub const fn label(self, locale: &str) -> &'static str {
        let french = matches!(locale.as_bytes(), b"fr");
        match (self, french) {
            (Self::Summary, true) => "Résumé",
            (Self::Summary, false) => "Summary",
            (Self::Description, _) => "Description",
            (Self::Priority, true) => "Priorité",
            (Self::Priority, false) => "Priority",
            (Self::DueDate, true) => "Échéance",
            (Self::DueDate, false) => "Due date",
        }
    }
}

/// A field of a form: a built-in one, or a field of the configuration (by
/// its item id).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FieldRef {
    Builtin(Builtin),
    Custom(u128),
}

/// A field of a request type's form, as the admin set it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub field: FieldRef,
    /// Its label on the form; empty: the field's own.
    pub label: Labels,
    /// A help text under it; may be empty.
    pub help: Labels,
    /// Whether the requester must fill it in.
    pub required: bool,
}

/// An issue type of the configuration, as request types see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypeInfo {
    pub id: u128,
    pub is_subtask: bool,
    pub is_milestone: bool,
}

impl TypeInfo {
    /// Whether a request type may create tickets of this type.
    pub const fn allowed(&self) -> bool {
        !self.is_subtask && !self.is_milestone
    }
}

/// A custom field of the configuration with its rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfigField<'a> {
    pub id: u128,
    pub kind: Kind,
    pub is_system: bool,
    /// Nobody enters its value: it is on no form.
    pub is_calculated: bool,
    pub rules: Rules<'a>,
}

/// Whether a field of `kind` may be on a portal form: not the kinds that
/// list the organization's people, groups or tickets, and not the system
/// fields (the team's estimates).
pub const fn offerable(kind: Kind, is_system: bool) -> bool {
    !is_system && !matches!(kind, Kind::User | Kind::Group | Kind::IssueLink)
}

/// A field a request type of some issue type may put on its form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offer {
    pub field: FieldRef,
    /// Required at creation by the configuration (the summary always is):
    /// it stays on the form, and required.
    pub required_by_configuration: bool,
}

/// Why a request type cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unavailable {
    /// Its issue type is gone from the configuration, or became a sub-task
    /// or milestone type.
    IssueType,
    /// The configuration requires at creation this field, which a portal
    /// cannot offer.
    RequiredField(u128),
}

/// The fields a request type of `issue_type` may put on its form, in the
/// order of the configuration, built-in ones first; or why none fits.
pub fn offers(fields: &[ConfigField<'_>], issue_type: u128) -> Result<Vec<Offer>, Unavailable> {
    let mut offered: Vec<Offer> = Builtin::ALL
        .into_iter()
        .map(|b| Offer {
            field: FieldRef::Builtin(b),
            required_by_configuration: b == Builtin::Summary,
        })
        .collect();
    for field in fields {
        let at_creation = mode(&field.rules, issue_type, Step::Creation);
        if at_creation == Mode::Hidden || field.is_calculated {
            continue;
        }
        let required = at_creation == Mode::Required;
        if offerable(field.kind, field.is_system) {
            offered.push(Offer {
                field: FieldRef::Custom(field.id),
                required_by_configuration: required,
            });
        } else if required {
            return Err(Unavailable::RequiredField(field.id));
        }
    }
    Ok(offered)
}

/// What an admin sends for a request type.
#[derive(Debug, Clone, Copy)]
pub struct RequestTypeInput<'a> {
    pub name: &'a Labels,
    pub description: &'a Labels,
    pub icon: &'a str,
    pub issue_type: u128,
    pub items: &'a [Item],
}

/// Whether `icon` is a Material Symbols name.
pub fn is_icon(icon: &str) -> bool {
    (1..=60).contains(&icon.len())
        && icon
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Every error of `input` against the configuration's `types` and
/// `fields`, by the path of the request body.
pub fn validate(
    input: &RequestTypeInput<'_>,
    types: &[TypeInfo],
    fields: &[ConfigField<'_>],
) -> Result<(), Vec<FieldError>> {
    let mut errors = Vec::new();
    collect(
        &mut errors,
        i18n::validate_translations("nameTranslations", input.name, NAME_MAX_CHARS),
    );
    collect(
        &mut errors,
        validate_optional(
            "descriptionTranslations",
            input.description,
            DESCRIPTION_MAX_CHARS,
        ),
    );
    let mut v = Violations::new();
    if !is_icon(input.icon) {
        v.add("icon", "invalid");
    }
    match types.iter().find(|t| t.id == input.issue_type) {
        None => v.add("issueTypeId", "not_found"),
        Some(t) if !t.allowed() => v.add("issueTypeId", "not_allowed"),
        Some(_) => match offers(fields, input.issue_type) {
            Err(_) => v.add("issueTypeId", "required_field_not_offerable"),
            Ok(offered) => {
                collect(&mut errors, validate_items(input.items, &offered));
            }
        },
    }
    collect(&mut errors, v.into_result());
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

fn validate_items(items: &[Item], offered: &[Offer]) -> Result<(), Vec<FieldError>> {
    let mut errors = Vec::new();
    let mut v = Violations::new();
    if items.len() > MAX_FIELDS {
        v.add("fields", "too_many");
    }
    let mut seen = BTreeSet::new();
    for (i, item) in items.iter().enumerate() {
        collect(
            &mut errors,
            validate_optional(
                &format!("fields[{i}].labelTranslations"),
                &item.label,
                LABEL_MAX_CHARS,
            ),
        );
        collect(
            &mut errors,
            validate_optional(
                &format!("fields[{i}].helpTranslations"),
                &item.help,
                HELP_MAX_CHARS,
            ),
        );
        if !seen.insert(item.field) {
            v.add(format!("fields[{i}]"), "duplicate");
            continue;
        }
        match offered.iter().find(|o| o.field == item.field) {
            None => v.add(format!("fields[{i}].field"), "not_offered"),
            Some(o) if o.required_by_configuration && !item.required => {
                v.add(format!("fields[{i}].required"), "required_by_configuration");
            }
            Some(_) => {}
        }
    }
    if offered
        .iter()
        .any(|o| o.required_by_configuration && !seen.contains(&o.field))
    {
        v.add("fields", "missing_required");
    }
    collect(&mut errors, v.into_result());
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

/// Optional translations (`field` of the request): none, or texts in
/// supported languages of `max_chars` at most once trimmed.
pub fn validate_optional(
    field: &str,
    translations: &Labels,
    max_chars: usize,
) -> Result<(), Vec<FieldError>> {
    let mut v = Violations::new();
    for (locale, text) in translations {
        if !i18n::is_supported(locale) {
            v.add(format!("{field}.{locale}"), "unsupported_locale");
        } else if text.trim().chars().count() > max_chars {
            v.add(format!("{field}.{locale}"), "too_long");
        }
    }
    v.into_result()
}

fn collect(errors: &mut Vec<FieldError>, result: Result<(), Vec<FieldError>>) {
    if let Err(more) = result {
        errors.extend(more);
    }
}

/// A field of a form as requesters get it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Effective<'a> {
    pub field: FieldRef,
    /// The admin's label; empty: the field's own.
    pub label: &'a Labels,
    pub help: &'a Labels,
    pub required: bool,
    /// Required by the configuration but missing from the form: added at
    /// the end.
    pub added: bool,
}

/// The form of a request type with `items`, resolved against the
/// configuration as it is now: its items still offered, required if the
/// admin or the configuration says so, then the fields the configuration
/// requires that it lacks; or why the request type cannot be used.
/// `issue_type` is the configuration's type with its id, if any.
pub fn effective<'a>(
    items: &'a [Item],
    issue_type: Option<&TypeInfo>,
    fields: &[ConfigField<'_>],
    empty: &'a Labels,
) -> Result<Vec<Effective<'a>>, Unavailable> {
    let issue_type = issue_type.filter(|t| t.allowed()).ok_or(Unavailable::IssueType)?;
    let offered = offers(fields, issue_type.id)?;
    let mut form: Vec<Effective<'a>> = items
        .iter()
        .filter_map(|item| {
            let offer = offered.iter().find(|o| o.field == item.field)?;
            Some(Effective {
                field: item.field,
                label: &item.label,
                help: &item.help,
                required: item.required || offer.required_by_configuration,
                added: false,
            })
        })
        .collect();
    let listed: BTreeSet<FieldRef> = items.iter().map(|i| i.field).collect();
    form.extend(
        offered
            .iter()
            .filter(|o| o.required_by_configuration && !listed.contains(&o.field))
            .map(|o| Effective {
                field: o.field,
                label: empty,
                help: empty,
                required: true,
                added: true,
            }),
    );
    Ok(form)
}

/// The label of a field on a form in `locale`: the admin's if they set
/// one (in `locale`, else in the tenant's `fallback`, else any), else the
/// field's own.
pub fn field_label<'a>(custom: &'a Labels, own: &'a Labels, locale: &str, fallback: &str) -> Option<&'a str> {
    i18n::resolve(custom, locale, fallback).or_else(|| i18n::resolve(own, locale, fallback))
}

/// The label requesters see for a status category with no public label.
pub const fn category_label(category: Category, locale: &str) -> &'static str {
    let french = matches!(locale.as_bytes(), b"fr");
    match (category, french) {
        (Category::Todo, true) => "Reçue",
        (Category::Todo, false) => "Open",
        (Category::InProgress, true) => "En cours",
        (Category::InProgress, false) => "In progress",
        (Category::Done, true) => "Terminée",
        (Category::Done, false) => "Done",
    }
}

/// The label requesters see for a status: the portal's (`portal`) if set,
/// else the configuration's portal label (`configuration`), else the label
/// of its `category`; each in `locale`, else the tenant's `fallback`.
pub fn public_status_label<'a>(
    portal: &'a Labels,
    configuration: &'a Labels,
    category: Category,
    locale: &str,
    fallback: &str,
) -> &'a str {
    i18n::resolve(portal, locale, fallback)
        .or_else(|| i18n::resolve(configuration, locale, fallback))
        .unwrap_or_else(|| category_label(category, locale))
}

/// Every error of the public labels an admin sets for a portal's statuses
/// (`labels[i]`), against the statuses its request types use (`known`).
pub fn validate_status_labels(labels: &[(u128, Labels)], known: &[u128]) -> Result<(), Vec<FieldError>> {
    let mut errors = Vec::new();
    let mut v = Violations::new();
    let mut seen = BTreeSet::new();
    for (i, (status, label)) in labels.iter().enumerate() {
        if !known.contains(status) {
            v.add(format!("labels[{i}].statusId"), "not_found");
        } else if !seen.insert(*status) {
            v.add(format!("labels[{i}].statusId"), "duplicate");
        }
        collect(
            &mut errors,
            validate_optional(
                &format!("labels[{i}].labelTranslations"),
                label,
                STATUS_LABEL_MAX_CHARS,
            ),
        );
    }
    collect(&mut errors, v.into_result());
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

/// What a requester filled in (L13-US03): the fields given a value, built-in
/// or of the configuration. The summary counts once it holds more than
/// spaces, the description once it holds text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Submitted {
    pub given: BTreeSet<FieldRef>,
}

/// Why a request does not fit the `form` of its request type, by field: a
/// value for a field the form does not hold (`not_offered`), or none for a
/// field it requires (`required`). The ticket's own rules (the
/// configuration's) are checked when it is created.
pub fn check_submission(form: &[Effective<'_>], submitted: &Submitted) -> Vec<(FieldRef, &'static str)> {
    let on_form: BTreeSet<FieldRef> = form.iter().map(|e| e.field).collect();
    let mut refusals: Vec<(FieldRef, &'static str)> = submitted
        .given
        .iter()
        .filter(|field| !on_form.contains(field))
        .map(|field| (*field, "not_offered"))
        .collect();
    refusals.extend(
        form.iter()
            .filter(|e| e.required && !submitted.given.contains(&e.field))
            .map(|e| (e.field, "required")),
    );
    refusals
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fields::Rule;

    const REQUEST: u128 = 1;
    const SUBTASK: u128 = 2;
    const MILESTONE: u128 = 3;
    const OTHER: u128 = 4;

    const TEXT: u128 = 10;
    const REQUIRED_TEXT: u128 = 11;
    const HIDDEN_TEXT: u128 = 12;
    const PERSON: u128 = 13;
    const POINTS: u128 = 14;
    const OTHER_TYPE_ONLY: u128 = 15;

    const TYPES: [TypeInfo; 3] = [
        TypeInfo {
            id: REQUEST,
            is_subtask: false,
            is_milestone: false,
        },
        TypeInfo {
            id: SUBTASK,
            is_subtask: true,
            is_milestone: false,
        },
        TypeInfo {
            id: MILESTONE,
            is_subtask: false,
            is_milestone: true,
        },
    ];

    const REQUIRED_RULE: [Rule; 1] = [Rule {
        issue_type: REQUEST,
        step: Step::Creation,
        mode: Mode::Required,
    }];
    const HIDDEN_RULE: [Rule; 1] = [Rule {
        issue_type: REQUEST,
        step: Step::Creation,
        mode: Mode::Hidden,
    }];
    const OTHER_ONLY: [u128; 1] = [OTHER];

    fn every_type(rules: &'static [Rule]) -> Rules<'static> {
        Rules {
            all_types: true,
            issue_types: &[],
            rules,
        }
    }

    fn field(id: u128, kind: Kind, rules: Rules<'static>) -> ConfigField<'static> {
        ConfigField {
            id,
            kind,
            is_system: false,
            is_calculated: false,
            rules,
        }
    }

    fn fields() -> Vec<ConfigField<'static>> {
        vec![
            field(TEXT, Kind::ShortText, every_type(&[])),
            field(REQUIRED_TEXT, Kind::SingleSelect, every_type(&REQUIRED_RULE)),
            field(HIDDEN_TEXT, Kind::ShortText, every_type(&HIDDEN_RULE)),
            field(PERSON, Kind::User, every_type(&[])),
            ConfigField {
                id: POINTS,
                kind: Kind::Number,
                is_system: true,
                is_calculated: false,
                rules: every_type(&[]),
            },
            field(
                OTHER_TYPE_ONLY,
                Kind::Url,
                Rules {
                    all_types: false,
                    issue_types: &OTHER_ONLY,
                    rules: &[],
                },
            ),
        ]
    }

    fn labels(pairs: &[(&str, &str)]) -> Labels {
        pairs
            .iter()
            .map(|(l, t)| ((*l).to_owned(), (*t).to_owned()))
            .collect()
    }

    fn item(field: FieldRef, required: bool) -> Item {
        Item {
            field,
            label: Labels::new(),
            help: Labels::new(),
            required,
        }
    }

    fn summary() -> Item {
        item(FieldRef::Builtin(Builtin::Summary), true)
    }

    fn valid_items() -> Vec<Item> {
        vec![
            summary(),
            item(FieldRef::Builtin(Builtin::Description), false),
            item(FieldRef::Custom(REQUIRED_TEXT), true),
            item(FieldRef::Custom(TEXT), false),
        ]
    }

    fn check(items: &[Item]) -> Result<(), Vec<FieldError>> {
        let name = labels(&[("fr", "Signaler un incident"), ("en", "Report an incident")]);
        let description = Labels::new();
        let input = RequestTypeInput {
            name: &name,
            description: &description,
            icon: "report",
            issue_type: REQUEST,
            items,
        };
        validate(&input, &TYPES, &fields())
    }

    fn codes(result: Result<(), Vec<FieldError>>) -> Vec<(String, &'static str)> {
        result
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|e| (e.field, e.code))
            .collect()
    }

    #[test]
    fn builtins_parse_back() {
        for b in Builtin::ALL {
            assert_eq!(Builtin::parse(b.as_str()), Some(b));
            assert!(!b.label("fr").is_empty() && !b.label("en").is_empty());
        }
        assert_eq!(Builtin::Summary.label("fr"), "Résumé");
        assert_eq!(Builtin::DueDate.label("en"), "Due date");
        assert_eq!(Builtin::parse("assignee"), None);
    }

    #[test]
    fn offers_builtins_then_the_fields_a_requester_may_fill() {
        let offered = offers(&fields(), REQUEST).expect("offerable");
        let refs: Vec<FieldRef> = offered.iter().map(|o| o.field).collect();
        assert_eq!(
            refs,
            vec![
                FieldRef::Builtin(Builtin::Summary),
                FieldRef::Builtin(Builtin::Description),
                FieldRef::Builtin(Builtin::Priority),
                FieldRef::Builtin(Builtin::DueDate),
                FieldRef::Custom(TEXT),
                FieldRef::Custom(REQUIRED_TEXT),
            ],
            "hidden, people, system and other types' fields are not offered"
        );
        let required: Vec<FieldRef> = offered
            .iter()
            .filter(|o| o.required_by_configuration)
            .map(|o| o.field)
            .collect();
        assert_eq!(
            required,
            vec![
                FieldRef::Builtin(Builtin::Summary),
                FieldRef::Custom(REQUIRED_TEXT)
            ]
        );
    }

    #[test]
    fn a_calculated_field_is_not_offered() {
        let mut all = fields();
        let before = offers(&all, REQUEST);
        all.push(ConfigField {
            is_calculated: true,
            ..field(999, Kind::Number, every_type(&[]))
        });
        assert_eq!(offers(&all, REQUEST), before);
    }

    #[test]
    fn a_required_field_a_portal_cannot_offer_makes_the_type_unavailable() {
        let mut fields = fields();
        fields[3] = field(PERSON, Kind::User, every_type(&REQUIRED_RULE));
        assert_eq!(offers(&fields, REQUEST), Err(Unavailable::RequiredField(PERSON)));
        // Group and issue link pickers, and system fields, are not offered either.
        for kind in [Kind::Group, Kind::IssueLink] {
            assert!(!offerable(kind, false));
        }
        assert!(!offerable(Kind::Number, true));
        assert!(offerable(Kind::CascadingSelect, false));
    }

    #[test]
    fn a_valid_request_type_passes() {
        assert_eq!(check(&valid_items()), Ok(()));
    }

    #[test]
    fn a_field_required_by_the_configuration_cannot_be_removed_or_made_optional() {
        let mut items = valid_items();
        items.remove(2);
        assert_eq!(
            codes(check(&items)),
            vec![("fields".to_owned(), "missing_required")]
        );
        let mut items = valid_items();
        items[2].required = false;
        assert_eq!(
            codes(check(&items)),
            vec![("fields[2].required".to_owned(), "required_by_configuration")]
        );
        let mut items = valid_items();
        items[0].required = false;
        assert_eq!(
            codes(check(&items)),
            vec![("fields[0].required".to_owned(), "required_by_configuration")],
            "the summary is always required"
        );
        items.remove(0);
        assert_eq!(
            codes(check(&items)),
            vec![("fields".to_owned(), "missing_required")]
        );
    }

    #[test]
    fn an_optional_field_may_be_made_required() {
        let mut items = valid_items();
        items[3].required = true;
        items[1].required = true;
        assert_eq!(check(&items), Ok(()));
    }

    #[test]
    fn hidden_people_system_unknown_and_duplicate_fields_are_refused() {
        let mut items = valid_items();
        items.push(item(FieldRef::Custom(HIDDEN_TEXT), false));
        items.push(item(FieldRef::Custom(PERSON), false));
        items.push(item(FieldRef::Custom(POINTS), false));
        items.push(item(FieldRef::Custom(OTHER_TYPE_ONLY), false));
        items.push(item(FieldRef::Custom(99), false));
        items.push(item(FieldRef::Custom(TEXT), false));
        assert_eq!(
            codes(check(&items)),
            vec![
                ("fields[4].field".to_owned(), "not_offered"),
                ("fields[5].field".to_owned(), "not_offered"),
                ("fields[6].field".to_owned(), "not_offered"),
                ("fields[7].field".to_owned(), "not_offered"),
                ("fields[8].field".to_owned(), "not_offered"),
                ("fields[9]".to_owned(), "duplicate"),
            ]
        );
    }

    #[test]
    fn labels_help_and_count_are_bounded() {
        let mut items = valid_items();
        items[1].label = labels(&[("en", &"x".repeat(LABEL_MAX_CHARS + 1)), ("de", "Beschreibung")]);
        items[1].help = labels(&[("fr", &"y".repeat(HELP_MAX_CHARS + 1))]);
        assert_eq!(
            codes(check(&items)),
            vec![
                ("fields[1].labelTranslations.de".to_owned(), "unsupported_locale"),
                ("fields[1].labelTranslations.en".to_owned(), "too_long"),
                ("fields[1].helpTranslations.fr".to_owned(), "too_long"),
            ]
        );
        let many: Vec<Item> = std::iter::once(summary())
            .chain(std::iter::once(item(FieldRef::Custom(REQUIRED_TEXT), true)))
            .chain((0..MAX_FIELDS).map(|_| item(FieldRef::Builtin(Builtin::Priority), false)))
            .collect();
        assert!(codes(check(&many)).contains(&("fields".to_owned(), "too_many")));
    }

    #[test]
    fn name_icon_and_issue_type_are_checked() {
        let empty = Labels::new();
        let long = labels(&[("fr", &"d".repeat(DESCRIPTION_MAX_CHARS + 1))]);
        let items = valid_items();
        let input = RequestTypeInput {
            name: &empty,
            description: &long,
            icon: "Bad Icon",
            issue_type: 99,
            items: &items,
        };
        assert_eq!(
            codes(validate(&input, &TYPES, &fields())),
            vec![
                ("nameTranslations".to_owned(), "required"),
                ("descriptionTranslations.fr".to_owned(), "too_long"),
                ("icon".to_owned(), "invalid"),
                ("issueTypeId".to_owned(), "not_found"),
            ]
        );
        let name = labels(&[("en", "Order")]);
        for refused in [SUBTASK, MILESTONE] {
            let input = RequestTypeInput {
                name: &name,
                description: &empty,
                icon: "devices",
                issue_type: refused,
                items: &items,
            };
            assert_eq!(
                codes(validate(&input, &TYPES, &fields())),
                vec![("issueTypeId".to_owned(), "not_allowed")]
            );
        }
        let mut fields = fields();
        fields[3] = field(PERSON, Kind::User, every_type(&REQUIRED_RULE));
        let input = RequestTypeInput {
            name: &name,
            description: &empty,
            icon: "devices",
            issue_type: REQUEST,
            items: &items,
        };
        assert_eq!(
            codes(validate(&input, &TYPES, &fields)),
            vec![("issueTypeId".to_owned(), "required_field_not_offerable")]
        );
    }

    #[test]
    fn icons_are_material_symbol_names() {
        assert!(is_icon("report"));
        assert!(is_icon("support_agent"));
        assert!(is_icon("123"));
        assert!(!is_icon(""));
        assert!(!is_icon("Report"));
        assert!(!is_icon("a-b"));
        assert!(!is_icon(&"a".repeat(61)));
    }

    #[test]
    fn the_effective_form_follows_the_configuration_as_it_is_now() {
        let empty = Labels::new();
        // Built when TEXT was optional and REQUIRED_TEXT absent; HIDDEN_TEXT
        // was visible then, and a removed field (99) was on it.
        let items = vec![
            summary(),
            item(FieldRef::Custom(HIDDEN_TEXT), true),
            item(FieldRef::Custom(99), false),
            item(FieldRef::Custom(TEXT), false),
            Item {
                field: FieldRef::Builtin(Builtin::DueDate),
                label: labels(&[("en", "Wanted by")]),
                help: empty.clone(),
                required: true,
            },
        ];
        let form = effective(&items, Some(&TYPES[0]), &fields(), &empty).expect("available");
        let shown: Vec<(FieldRef, bool, bool)> =
            form.iter().map(|e| (e.field, e.required, e.added)).collect();
        assert_eq!(
            shown,
            vec![
                (FieldRef::Builtin(Builtin::Summary), true, false),
                (FieldRef::Custom(TEXT), false, false),
                (FieldRef::Builtin(Builtin::DueDate), true, false),
                (FieldRef::Custom(REQUIRED_TEXT), true, true),
            ]
        );
        assert_eq!(form[2].label, &labels(&[("en", "Wanted by")]));
    }

    #[test]
    fn a_field_the_configuration_now_requires_is_required_on_the_form() {
        let empty = Labels::new();
        let items = vec![summary(), item(FieldRef::Custom(REQUIRED_TEXT), false)];
        let form = effective(&items, Some(&TYPES[0]), &fields(), &empty).expect("available");
        assert_eq!(form[1].field, FieldRef::Custom(REQUIRED_TEXT));
        assert!(form[1].required);
        assert!(!form[1].added);
    }

    #[test]
    fn a_request_type_without_its_issue_type_is_unavailable() {
        let empty = Labels::new();
        let items = valid_items();
        assert_eq!(
            effective(&items, None, &fields(), &empty),
            Err(Unavailable::IssueType)
        );
        assert_eq!(
            effective(&items, Some(&TYPES[1]), &fields(), &empty),
            Err(Unavailable::IssueType)
        );
        assert_eq!(
            effective(&items, Some(&TYPES[2]), &fields(), &empty),
            Err(Unavailable::IssueType)
        );
        let mut fields = fields();
        fields[3] = field(PERSON, Kind::User, every_type(&REQUIRED_RULE));
        assert_eq!(
            effective(&items, Some(&TYPES[0]), &fields, &empty),
            Err(Unavailable::RequiredField(PERSON))
        );
    }

    #[test]
    fn field_labels_fall_back_to_the_tenant_language_then_the_field() {
        let own = labels(&[("fr", "Description"), ("en", "Description")]);
        let custom = labels(&[("fr", "Décrivez le problème"), ("en", "Describe the problem")]);
        assert_eq!(
            field_label(&custom, &own, "en", "fr"),
            Some("Describe the problem")
        );
        let french_only = labels(&[("fr", "Décrivez le problème")]);
        assert_eq!(
            field_label(&french_only, &own, "en", "fr"),
            Some("Décrivez le problème"),
            "missing in English: the tenant's default language"
        );
        let own_english = labels(&[("en", "Summary")]);
        assert_eq!(
            field_label(&Labels::new(), &own_english, "fr", "en"),
            Some("Summary")
        );
        assert_eq!(
            field_label(&labels(&[("en", "")]), &own, "en", "fr"),
            Some("Description")
        );
    }

    #[test]
    fn public_status_labels_never_show_the_internal_name() {
        let portal = labels(&[("fr", "Prise en charge"), ("en", "Taken in charge")]);
        let configuration = labels(&[("fr", "En cours de traitement"), ("en", "Being processed")]);
        let none = Labels::new();
        assert_eq!(
            public_status_label(&portal, &configuration, Category::InProgress, "en", "fr"),
            "Taken in charge"
        );
        assert_eq!(
            public_status_label(&none, &configuration, Category::InProgress, "fr", "fr"),
            "En cours de traitement"
        );
        let french = labels(&[("fr", "Reçue par l’équipe")]);
        assert_eq!(
            public_status_label(&french, &configuration, Category::Todo, "en", "fr"),
            "Reçue par l’équipe",
            "the portal's label in the tenant language wins over the configuration's"
        );
        for (category, en, fr) in [
            (Category::Todo, "Open", "Reçue"),
            (Category::InProgress, "In progress", "En cours"),
            (Category::Done, "Done", "Terminée"),
        ] {
            assert_eq!(public_status_label(&none, &none, category, "en", "fr"), en);
            assert_eq!(public_status_label(&none, &none, category, "fr", "en"), fr);
        }
    }

    #[test]
    fn status_labels_are_checked() {
        let ok = labels(&[("en", "Received")]);
        let long = labels(&[("fr", &"z".repeat(STATUS_LABEL_MAX_CHARS + 1))]);
        let set = vec![(1, ok.clone()), (2, long), (1, ok.clone()), (9, ok)];
        assert_eq!(
            codes(validate_status_labels(&set, &[1, 2])),
            vec![
                ("labels[1].labelTranslations.fr".to_owned(), "too_long"),
                ("labels[2].statusId".to_owned(), "duplicate"),
                ("labels[3].statusId".to_owned(), "not_found"),
            ]
        );
        assert_eq!(validate_status_labels(&[(1, Labels::new())], &[1]), Ok(()));
    }

    fn submitted(fields: &[FieldRef]) -> Submitted {
        Submitted {
            given: fields.iter().copied().collect(),
        }
    }

    #[test]
    fn a_submission_fills_the_required_fields_of_its_form_and_no_other() {
        let items = valid_items();
        let empty = Labels::new();
        let all = fields();
        let form = effective(&items, Some(&TYPES[0]), &all, &empty).unwrap();
        let summary = FieldRef::Builtin(Builtin::Summary);
        let description = FieldRef::Builtin(Builtin::Description);
        assert_eq!(
            check_submission(&form, &submitted(&[summary, FieldRef::Custom(REQUIRED_TEXT)])),
            vec![]
        );
        assert_eq!(
            check_submission(
                &form,
                &submitted(&[
                    summary,
                    description,
                    FieldRef::Custom(REQUIRED_TEXT),
                    FieldRef::Custom(TEXT)
                ])
            ),
            vec![]
        );
        // Nothing given: the summary and the required field are missing.
        assert_eq!(
            check_submission(&form, &submitted(&[])),
            vec![
                (summary, "required"),
                (FieldRef::Custom(REQUIRED_TEXT), "required")
            ]
        );
        // Fields off the form are refused, even ones the type has.
        assert_eq!(
            check_submission(
                &form,
                &submitted(&[
                    summary,
                    FieldRef::Custom(REQUIRED_TEXT),
                    FieldRef::Builtin(Builtin::Priority),
                    FieldRef::Custom(HIDDEN_TEXT),
                    FieldRef::Custom(99),
                ])
            ),
            vec![
                (FieldRef::Builtin(Builtin::Priority), "not_offered"),
                (FieldRef::Custom(HIDDEN_TEXT), "not_offered"),
                (FieldRef::Custom(99), "not_offered"),
            ]
        );
    }

    #[test]
    fn a_submission_follows_the_form_as_the_configuration_has_it_now() {
        // Set optional, then required by the configuration: required.
        let items = vec![summary(), item(FieldRef::Custom(TEXT), false)];
        let all = vec![
            field(TEXT, Kind::ShortText, every_type(&REQUIRED_RULE)),
            field(REQUIRED_TEXT, Kind::SingleSelect, every_type(&REQUIRED_RULE)),
        ];
        let empty = Labels::new();
        let form = effective(&items, Some(&TYPES[0]), &all, &empty).unwrap();
        assert_eq!(
            check_submission(&form, &submitted(&[FieldRef::Builtin(Builtin::Summary)])),
            vec![
                (FieldRef::Custom(TEXT), "required"),
                (FieldRef::Custom(REQUIRED_TEXT), "required"),
            ]
        );
    }
}
