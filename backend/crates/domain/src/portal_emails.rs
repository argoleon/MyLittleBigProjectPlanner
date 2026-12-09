//! Emails to requesters (specification §11, L13-US06): the acknowledgment of
//! a request, a change of its public status and a new public comment.
//!
//! Each portal may replace the default template of each email with its own,
//! in French and English, written as plain text or as rich text (the
//! editor's document); either holds variables, `{{key}}`, filled in when
//! the email is sent. The server always adds the button opening the request
//! and a closing line: a template can neither drop the link nor carry
//! markup of its own, since plain text is escaped and rich text is rendered
//! from its allow-list (`crate::rich_text`).

use std::collections::BTreeMap;

use crate::i18n::{SUPPORTED_LOCALES, is_supported};
use crate::rich_text::{Block, Doc, Inline, escape};
use crate::validation::{FieldError, Violations};

/// Most characters of a subject.
pub const SUBJECT_MAX_CHARS: usize = 200;
/// Most characters of a body (its text, for rich text).
pub const BODY_MAX_CHARS: usize = 10_000;

/// The emails a requester receives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Notice {
    /// The request was received: its ticket was created.
    Received,
    /// Its public status changed.
    StatusChanged,
    /// The team wrote a public comment on it.
    Commented,
}

impl Notice {
    pub const ALL: [Self; 3] = [Self::Received, Self::StatusChanged, Self::Commented];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Received => "received",
            Self::StatusChanged => "status_changed",
            Self::Commented => "commented",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|n| n.as_str() == raw)
    }

    /// The variables its template may use.
    pub const fn variables(self) -> &'static [Variable] {
        match self {
            Self::Received | Self::StatusChanged => &[
                Variable::Portal,
                Variable::Key,
                Variable::Summary,
                Variable::Status,
            ],
            Self::Commented => &[
                Variable::Portal,
                Variable::Key,
                Variable::Summary,
                Variable::Status,
                Variable::Comment,
            ],
        }
    }
}

/// A value a template refers to as `{{name}}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variable {
    /// The portal's name.
    Portal,
    /// The ticket's key, `SUP-42`.
    Key,
    /// The ticket's summary.
    Summary,
    /// Its public status label, in the requester's language.
    Status,
    /// The text of the public comment.
    Comment,
}

impl Variable {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Portal => "portal",
            Self::Key => "key",
            Self::Summary => "summary",
            Self::Status => "status",
            Self::Comment => "comment",
        }
    }
}

/// What happened to a request sent through a portal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Happened {
    /// Its ticket was created.
    Created,
    /// Its status changed; `label_changed` when the label requesters see
    /// changed too (two internal statuses may share one public label).
    StatusChanged { label_changed: bool },
    /// A comment was written; `by_requester` when the requester wrote it.
    Commented { public: bool, by_requester: bool },
}

/// The email `happened` sends its requester, if any: never for an internal
/// comment, nor for their own comment, nor for a status change they cannot
/// see.
pub const fn notice_for(happened: Happened) -> Option<Notice> {
    match happened {
        Happened::Created => Some(Notice::Received),
        Happened::StatusChanged { label_changed: true } => Some(Notice::StatusChanged),
        Happened::Commented {
            public: true,
            by_requester: false,
        } => Some(Notice::Commented),
        Happened::StatusChanged { .. } | Happened::Commented { .. } => None,
    }
}

/// The bodies of a template, by language, in one format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bodies {
    /// Plain text: blank lines part paragraphs.
    Text(BTreeMap<String, String>),
    /// Rich text, as the editor writes it.
    Rich(BTreeMap<String, Doc>),
}

impl Bodies {
    /// `text` or `rich`.
    pub const fn format(&self) -> &'static str {
        match self {
            Self::Text(_) => "text",
            Self::Rich(_) => "rich",
        }
    }
}

/// A template: subject and body, by language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    pub subject: BTreeMap<String, String>,
    pub body: Bodies,
}

fn labels(fr: &str, en: &str) -> BTreeMap<String, String> {
    BTreeMap::from([("fr".to_owned(), fr.to_owned()), ("en".to_owned(), en.to_owned())])
}

/// The template a portal uses for `notice` until it writes its own.
pub fn default_template(notice: Notice) -> Template {
    let (subject, body) = match notice {
        Notice::Received => (
            labels(
                "Demande {{key}} reçue · {{portal}}",
                "Request {{key}} received · {{portal}}",
            ),
            labels(
                "Bonjour,\n\nNous avons bien reçu votre demande {{key}} « {{summary}} » sur le portail \
                 {{portal}}. Nous vous tiendrons informé par e-mail de son avancement.\n\nStatut : {{status}}",
                "Hello,\n\nWe received your request {{key}} “{{summary}}” on the {{portal}} portal. We will \
                 keep you informed of its progress by email.\n\nStatus: {{status}}",
            ),
        ),
        Notice::StatusChanged => (
            labels("Demande {{key}} : {{status}}", "Request {{key}}: {{status}}"),
            labels(
                "Bonjour,\n\nVotre demande {{key}} « {{summary}} » est maintenant : {{status}}.",
                "Hello,\n\nYour request {{key}} “{{summary}}” is now: {{status}}.",
            ),
        ),
        Notice::Commented => (
            labels(
                "Nouvelle réponse sur {{key}} · {{portal}}",
                "New reply on {{key}} · {{portal}}",
            ),
            labels(
                "Bonjour,\n\nL’équipe a répondu à votre demande {{key}} « {{summary}} » :\n\n{{comment}}",
                "Hello,\n\nThe team replied to your request {{key}} “{{summary}}”:\n\n{{comment}}",
            ),
        ),
    };
    Template {
        subject,
        body: Bodies::Text(body),
    }
}

// --- Variables --------------------------------------------------------------

/// A `{{name}}` in a text: its byte range and its name.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Placeholder<'a> {
    start: usize,
    end: usize,
    name: &'a str,
}

/// The `{{name}}` of `text` (spaces allowed inside the braces, names of
/// lower-case letters and `_`), in order.
fn placeholders(text: &str) -> Vec<Placeholder<'_>> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(open) = text[from..].find("{{").map(|i| from + i) {
        let Some(close) = text[open + 2..].find("}}").map(|i| open + 2 + i) else {
            break;
        };
        let name = text[open + 2..close].trim();
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
            found.push(Placeholder {
                start: open,
                end: close + 2,
                name,
            });
            from = close + 2;
        } else {
            from = open + 2;
        }
    }
    found
}

/// Whether `text` refers to a variable `notice` does not offer.
fn has_unknown_variable(notice: Notice, text: &str) -> bool {
    placeholders(text)
        .iter()
        .any(|p| !notice.variables().iter().any(|v| v.name() == p.name))
}

/// The values of the variables, for one email.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Values {
    pub portal: String,
    pub key: String,
    pub summary: String,
    pub status: String,
    /// The comment's text, for [`Notice::Commented`].
    pub comment: String,
}

impl Values {
    fn get(&self, name: &str) -> Option<&str> {
        Some(match name {
            "portal" => &self.portal,
            "key" => &self.key,
            "summary" => &self.summary,
            "status" => &self.status,
            "comment" => &self.comment,
            _ => return None,
        })
    }

    /// Made-up values, to preview a template.
    pub fn sample(locale: &str, portal: &str) -> Self {
        let en = locale == "en";
        Self {
            portal: portal.to_owned(),
            key: "SUP-42".to_owned(),
            summary: if en {
                "The printer does not print"
            } else {
                "L’imprimante n’imprime plus"
            }
            .to_owned(),
            status: if en { "In progress" } else { "En cours" }.to_owned(),
            comment: if en {
                "We are replacing the cartridge this afternoon."
            } else {
                "Nous remplaçons la cartouche cet après-midi."
            }
            .to_owned(),
        }
    }
}

/// `text` with its variables replaced by `values`; unknown ones stay.
fn fill(text: &str, values: &Values) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for p in placeholders(text) {
        if let Some(value) = values.get(p.name) {
            out.push_str(&text[from..p.start]);
            out.push_str(value);
            from = p.end;
        }
    }
    out.push_str(&text[from..]);
    out
}

// --- Validation -------------------------------------------------------------

/// Whether a rich text holds what a template may not: mentions of people
/// and picked tickets mean nothing outside the application.
fn has_references(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| match block {
        Block::Paragraph(content) | Block::Heading { content, .. } => content
            .iter()
            .any(|i| matches!(i, Inline::Mention { .. } | Inline::IssueRef { .. })),
        Block::BulletList(items) | Block::OrderedList { items, .. } => {
            items.iter().any(|item| has_references(item))
        }
        Block::Blockquote(blocks) => has_references(blocks),
        Block::CodeBlock(_) | Block::HorizontalRule => false,
    })
}

/// Every text of a rich text, where variables may be.
fn texts(blocks: &[Block], out: &mut Vec<String>) {
    for block in blocks {
        match block {
            Block::Paragraph(content) | Block::Heading { content, .. } => {
                for inline in content {
                    if let Inline::Text { text, .. } = inline {
                        out.push(text.clone());
                    }
                }
            }
            Block::BulletList(items) | Block::OrderedList { items, .. } => {
                for item in items {
                    texts(item, out);
                }
            }
            Block::Blockquote(blocks) => texts(blocks, out),
            Block::CodeBlock(code) => out.push(code.clone()),
            Block::HorizontalRule => {}
        }
    }
}

/// Every error of `template` for `notice`: a subject and a body in each
/// language, within their lengths, with the variables `notice` offers.
pub fn validate(notice: Notice, template: &Template) -> Result<(), Vec<FieldError>> {
    let mut v = Violations::new();
    check_locales(&mut v, "subjectTranslations", template.subject.keys());
    for locale in SUPPORTED_LOCALES {
        let field = format!("subjectTranslations.{locale}");
        match template.subject.get(locale).map(|s| s.trim()) {
            None | Some("") => v.add(field, "required"),
            Some(subject) if subject.chars().count() > SUBJECT_MAX_CHARS => v.add(field, "too_long"),
            Some(subject) if subject.contains(['\n', '\r']) => v.add(field, "invalid"),
            Some(subject) if has_unknown_variable(notice, subject) => v.add(field, "unknown_variable"),
            Some(_) => {}
        }
    }
    match &template.body {
        Bodies::Text(bodies) => {
            check_locales(&mut v, "bodyTranslations", bodies.keys());
            for locale in SUPPORTED_LOCALES {
                let field = format!("bodyTranslations.{locale}");
                match bodies.get(locale).map(|s| s.trim()) {
                    None | Some("") => v.add(field, "required"),
                    Some(body) if body.chars().count() > BODY_MAX_CHARS => v.add(field, "too_long"),
                    Some(body) if has_unknown_variable(notice, body) => v.add(field, "unknown_variable"),
                    Some(_) => {}
                }
            }
        }
        Bodies::Rich(bodies) => {
            check_locales(&mut v, "bodyTranslations", bodies.keys());
            for locale in SUPPORTED_LOCALES {
                let field = format!("bodyTranslations.{locale}");
                let Some(doc) = bodies.get(locale).filter(|d| !d.is_empty()) else {
                    v.add(field, "required");
                    continue;
                };
                let mut found = Vec::new();
                texts(&doc.0, &mut found);
                if doc.validate().is_err() || doc.plain_text().chars().count() > BODY_MAX_CHARS {
                    v.add(field, "too_long");
                } else if has_references(&doc.0) {
                    v.add(field, "invalid");
                } else if found.iter().any(|t| has_unknown_variable(notice, t)) {
                    v.add(field, "unknown_variable");
                }
            }
        }
    }
    v.into_result()
}

fn check_locales<'a>(v: &mut Violations, field: &str, locales: impl Iterator<Item = &'a String>) {
    for locale in locales {
        if !is_supported(locale) {
            v.add(format!("{field}.{locale}"), "unsupported_locale");
        }
    }
}

// --- Rendering --------------------------------------------------------------

/// An email ready to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    pub subject: String,
    pub text: String,
    /// The whole HTML document.
    pub html: String,
    /// Its body only, for a preview.
    pub fragment: String,
}

/// Who receives the email: the closing line differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    /// A member signed in on the portal; the link opens the request there.
    Member,
    /// A requester without an account; the link is a tracking link.
    Anonymous,
}

/// The text of the body in `locale`, else in `fallback`, else in French.
fn pick<'a, T>(by_locale: &'a BTreeMap<String, T>, locale: &str, fallback: &str) -> Option<&'a T> {
    by_locale
        .get(locale)
        .or_else(|| by_locale.get(fallback))
        .or_else(|| by_locale.get("fr"))
        .or_else(|| by_locale.values().next())
}

/// A text body as HTML paragraphs: blank lines part them, a line break
/// stays one; everything escaped.
fn text_html(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let mut out = String::new();
    for paragraph in text.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
        out.push_str("<p>");
        let lines: Vec<String> = paragraph.lines().map(escape).collect();
        out.push_str(&lines.join("<br>"));
        out.push_str("</p>");
    }
    out
}

/// `inlines` with their variables filled in; a value's line breaks become
/// line breaks.
fn fill_inlines(inlines: &[Inline], values: &Values) -> Vec<Inline> {
    let mut out = Vec::new();
    for inline in inlines {
        match inline {
            Inline::Text { text, marks } => {
                let filled = fill(text, values);
                for (i, line) in filled.split('\n').enumerate() {
                    if i > 0 {
                        out.push(Inline::HardBreak);
                    }
                    if !line.is_empty() {
                        out.push(Inline::Text {
                            text: line.to_owned(),
                            marks: marks.clone(),
                        });
                    }
                }
            }
            other => out.push(other.clone()),
        }
    }
    out
}

fn fill_blocks(blocks: &[Block], values: &Values) -> Vec<Block> {
    blocks
        .iter()
        .map(|block| match block {
            Block::Paragraph(content) => Block::Paragraph(fill_inlines(content, values)),
            Block::Heading { level, content } => Block::Heading {
                level: *level,
                content: fill_inlines(content, values),
            },
            Block::BulletList(items) => {
                Block::BulletList(items.iter().map(|item| fill_blocks(item, values)).collect())
            }
            Block::OrderedList { start, items } => Block::OrderedList {
                start: *start,
                items: items.iter().map(|item| fill_blocks(item, values)).collect(),
            },
            Block::Blockquote(blocks) => Block::Blockquote(fill_blocks(blocks, values)),
            Block::CodeBlock(code) => Block::CodeBlock(fill(code, values)),
            Block::HorizontalRule => Block::HorizontalRule,
        })
        .collect()
}

/// The label of the button opening the request.
fn button(locale: &str) -> &'static str {
    if locale == "en" {
        "View my request"
    } else {
        "Voir ma demande"
    }
}

/// The closing line, which the template does not change.
fn closing(locale: &str, reader: Reader, portal: &str) -> String {
    match (reader, locale == "en") {
        (Reader::Anonymous, true) => {
            "This link is yours alone and works without an account: keep this email. \
             Create an account on the portal with this email to find all your requests there."
                .to_owned()
        }
        (Reader::Anonymous, false) => {
            "Ce lien n’est qu’à vous et fonctionne sans compte : gardez cet e-mail. \
             Créez un compte sur le portail avec cette adresse pour y retrouver toutes vos demandes."
                .to_owned()
        }
        (Reader::Member, true) => {
            format!("You receive this email because you sent this request on the {portal} portal.")
        }
        (Reader::Member, false) => {
            format!("Vous recevez cet e-mail car vous avez envoyé cette demande sur le portail {portal}.")
        }
    }
}

/// `template` rendered in `locale` (else the tenant's `fallback`) with
/// `values`, the button to `link` and the closing line for `reader`.
pub fn render(
    template: &Template,
    locale: &str,
    fallback: &str,
    values: &Values,
    link: &str,
    reader: Reader,
) -> Rendered {
    let locale = if is_supported(locale) { locale } else { fallback };
    let subject = pick(&template.subject, locale, fallback)
        .map(|s| fill(s, values))
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let (body_html, body_text) = match &template.body {
        Bodies::Text(bodies) => {
            let text = fill(pick(bodies, locale, fallback).map_or("", String::as_str), values);
            (text_html(&text), text.trim().to_owned())
        }
        Bodies::Rich(bodies) => {
            let doc = Doc(fill_blocks(
                &pick(bodies, locale, fallback).cloned().unwrap_or_default().0,
                values,
            ));
            (doc.to_email_html(), doc.plain_text())
        }
    };
    let button = button(locale);
    let closing = closing(locale, reader, &values.portal);
    let fragment = format!(
        "{body_html}<p><a href=\"{link}\">{button}</a></p><p>{closing}</p>",
        link = escape(link),
        button = escape(button),
        closing = escape(&closing),
    );
    let html = format!(
        "<!doctype html><html lang=\"{locale}\"><head><meta charset=\"utf-8\"></head><body>{fragment}</body></html>"
    );
    let colon = if locale == "en" { ":" } else { " :" };
    let text = format!("{body_text}\n\n{button}{colon} {link}\n\n{closing}\n");
    Rendered {
        subject,
        text,
        html,
        fragment,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rich_text::Mark;

    fn values() -> Values {
        Values {
            portal: "Support IT".to_owned(),
            key: "SUP-42".to_owned(),
            summary: "Printer <broken>".to_owned(),
            status: "En cours".to_owned(),
            comment: "First line\nSecond line".to_owned(),
        }
    }

    fn text(text: &str) -> Inline {
        Inline::Text {
            text: text.to_owned(),
            marks: Vec::new(),
        }
    }

    fn rich(fr: Vec<Block>, en: Vec<Block>) -> Template {
        Template {
            subject: labels("Demande {{key}}", "Request {{key}}"),
            body: Bodies::Rich(BTreeMap::from([
                ("fr".to_owned(), Doc(fr)),
                ("en".to_owned(), Doc(en)),
            ])),
        }
    }

    #[test]
    fn requesters_hear_of_the_public_changes_only() {
        assert_eq!(notice_for(Happened::Created), Some(Notice::Received));
        assert_eq!(
            notice_for(Happened::StatusChanged { label_changed: true }),
            Some(Notice::StatusChanged)
        );
        assert_eq!(notice_for(Happened::StatusChanged { label_changed: false }), None);
        assert_eq!(
            notice_for(Happened::Commented {
                public: true,
                by_requester: false
            }),
            Some(Notice::Commented)
        );
        // An internal comment, or their own one, sends nothing.
        assert_eq!(
            notice_for(Happened::Commented {
                public: false,
                by_requester: false
            }),
            None
        );
        assert_eq!(
            notice_for(Happened::Commented {
                public: true,
                by_requester: true
            }),
            None
        );
    }

    #[test]
    fn notices_read_back_from_their_names() {
        for notice in Notice::ALL {
            assert_eq!(Notice::parse(notice.as_str()), Some(notice));
        }
        assert_eq!(Notice::parse("deleted"), None);
    }

    #[test]
    fn the_default_templates_are_valid_in_both_languages() {
        for notice in Notice::ALL {
            let template = default_template(notice);
            assert_eq!(validate(notice, &template), Ok(()), "{notice:?}");
            assert_eq!(template.body.format(), "text");
        }
    }

    #[test]
    fn placeholders_are_found_with_spaces_and_lone_braces_are_text() {
        let found: Vec<&str> = placeholders("{{key}} {{ summary }} {{Key}} {{}} {{ status")
            .iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(found, vec!["key", "summary"]);
        assert_eq!(fill("{{ key }}: {{nope}}", &values()), "SUP-42: {{nope}}");
    }

    #[test]
    fn a_template_needs_both_languages_known_variables_and_short_texts() {
        let mut template = default_template(Notice::Received);
        template.subject.insert("en".to_owned(), "  ".to_owned());
        template
            .subject
            .insert("fr".to_owned(), "Reçue : {{comment}}".to_owned());
        template.subject.insert("de".to_owned(), "Erhalten".to_owned());
        let Bodies::Text(bodies) = &mut template.body else {
            unreachable!()
        };
        bodies.insert("fr".to_owned(), "x".repeat(BODY_MAX_CHARS + 1));
        bodies.remove("en");
        let errors = validate(Notice::Received, &template).unwrap_err();
        let found: Vec<(&str, &str)> = errors.iter().map(|e| (e.field.as_str(), e.code)).collect();
        assert_eq!(
            found,
            vec![
                ("subjectTranslations.de", "unsupported_locale"),
                // `{{comment}}` belongs to the comment email only.
                ("subjectTranslations.fr", "unknown_variable"),
                ("subjectTranslations.en", "required"),
                ("bodyTranslations.fr", "too_long"),
                ("bodyTranslations.en", "required"),
            ]
        );
        assert!(validate(Notice::Commented, &default_template(Notice::Commented)).is_ok());
    }

    #[test]
    fn a_subject_is_one_line() {
        let mut template = default_template(Notice::Received);
        template
            .subject
            .insert("fr".to_owned(), "Demande\n{{key}}".to_owned());
        let errors = validate(Notice::Received, &template).unwrap_err();
        assert_eq!(errors[0].field, "subjectTranslations.fr");
        assert_eq!(errors[0].code, "invalid");
    }

    #[test]
    fn a_rich_template_refuses_mentions_and_unknown_variables() {
        let mention = rich(
            vec![Block::Paragraph(vec![Inline::Mention {
                id: 1,
                label: "Lucas".to_owned(),
            }])],
            vec![Block::Paragraph(vec![text("{{nope}}")])],
        );
        let errors = validate(Notice::Received, &mention).unwrap_err();
        let found: Vec<(&str, &str)> = errors.iter().map(|e| (e.field.as_str(), e.code)).collect();
        assert_eq!(
            found,
            vec![
                ("bodyTranslations.fr", "invalid"),
                ("bodyTranslations.en", "unknown_variable")
            ]
        );
        let empty = rich(
            vec![Block::Paragraph(vec![])],
            vec![Block::Paragraph(vec![text("{{key}}")])],
        );
        let errors = validate(Notice::Received, &empty).unwrap_err();
        assert_eq!(
            (errors[0].field.as_str(), errors[0].code),
            ("bodyTranslations.fr", "required")
        );
    }

    #[test]
    fn a_text_template_is_escaped_into_paragraphs_with_its_link_and_closing() {
        let template = Template {
            subject: labels("Demande {{key}} : {{summary}}", "Request {{key}}"),
            body: Bodies::Text(labels(
                "Bonjour,\n\n{{key}} « {{summary}} »\n<b>{{comment}}</b>",
                "Hello",
            )),
        };
        let email = render(
            &template,
            "fr",
            "en",
            &values(),
            "https://acme.example/portal/it/track?token=a&b",
            Reader::Anonymous,
        );
        assert_eq!(email.subject, "Demande SUP-42 : Printer <broken>");
        assert!(email.fragment.starts_with(
            "<p>Bonjour,</p><p>SUP-42 « Printer &lt;broken&gt; »<br>&lt;b&gt;First line<br>Second line&lt;/b&gt;</p>"
        ));
        assert!(
            email.fragment.contains(
                "<a href=\"https://acme.example/portal/it/track?token=a&amp;b\">Voir ma demande</a>"
            )
        );
        assert!(email.fragment.contains("fonctionne sans compte"));
        assert!(email.html.starts_with("<!doctype html><html lang=\"fr\">"));
        assert!(email.text.starts_with("Bonjour,\n\nSUP-42 « Printer <broken> »"));
        assert!(
            email
                .text
                .contains("Voir ma demande : https://acme.example/portal/it/track?token=a&b")
        );
    }

    #[test]
    fn a_rich_template_keeps_its_marks_and_leaves_keys_unlinked() {
        let body = vec![
            Block::Paragraph(vec![
                Inline::Text {
                    text: "Request {{key}}".to_owned(),
                    marks: vec![Mark::Bold],
                },
                text(" PLAT-1"),
            ]),
            Block::Blockquote(vec![Block::Paragraph(vec![text("{{comment}}")])]),
        ];
        let template = rich(body.clone(), body);
        let email = render(
            &template,
            "en",
            "fr",
            &values(),
            "https://x.example/r",
            Reader::Member,
        );
        assert_eq!(email.subject, "Request SUP-42");
        assert!(email.fragment.starts_with(
            "<p><strong>Request SUP-42</strong> PLAT-1</p><blockquote><p>First line<br>Second line</p></blockquote>"
        ));
        assert!(email.fragment.contains(">View my request</a>"));
        assert!(email.fragment.contains("on the Support IT portal"));
        assert!(
            email
                .text
                .starts_with("Request SUP-42 PLAT-1\nFirst line\nSecond line")
        );
    }

    #[test]
    fn an_unknown_language_falls_back_to_the_tenants() {
        let email = render(
            &default_template(Notice::StatusChanged),
            "de",
            "en",
            &values(),
            "https://x.example/r",
            Reader::Member,
        );
        assert_eq!(email.subject, "Request SUP-42: En cours");
        assert!(email.html.contains("lang=\"en\""));
    }

    #[test]
    fn sample_values_follow_the_language() {
        assert_eq!(Values::sample("en", "IT").status, "In progress");
        assert_eq!(Values::sample("fr", "IT").status, "En cours");
        assert_eq!(Values::sample("fr", "IT").portal, "IT");
    }
}
