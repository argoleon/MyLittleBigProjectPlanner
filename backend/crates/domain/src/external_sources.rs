//! Sources that feed list fields from another system (specification §5,
//! P02-US05): a CSV file an admin sends, or an address that answers JSON.
//!
//! What is read becomes a list of values, each with the key that identifies
//! it at the source. A list that cannot be read, or that is empty, changes
//! nothing: the last values stay.

use std::collections::BTreeSet;

use crate::validation::{FieldError, Violations};

/// Most sources of an organization.
pub const MAX_SOURCES: usize = 50;
/// Most values a source offers.
pub const MAX_VALUES: usize = 5_000;
/// Most values kept for a source, the obsolete ones included.
pub const MAX_KEPT: i64 = 20_000;
/// Longest key and label of a value, in characters.
pub const VALUE_MAX_CHARS: usize = 255;
/// Largest answer read, in bytes.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
/// Largest file read, in bytes: it comes inside a request of the API.
pub const MAX_CSV_BYTES: usize = 1024 * 1024;
/// Most values shown when a source is tried.
pub const PREVIEWED: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Csv,
    Json,
}

impl Kind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Json => "json",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        [Self::Csv, Self::Json].into_iter().find(|k| k.as_str() == raw)
    }
}

/// How often an address is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frequency {
    Hourly,
    Daily,
    Weekly,
}

impl Frequency {
    pub const ALL: [Self; 3] = [Self::Hourly, Self::Daily, Self::Weekly];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hourly => "hourly",
            Self::Daily => "daily",
            Self::Weekly => "weekly",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.as_str() == raw)
    }

    pub const fn hours(self) -> i32 {
        match self {
            Self::Hourly => 1,
            Self::Daily => 24,
            Self::Weekly => 24 * 7,
        }
    }
}

/// A source as an admin writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceInput<'a> {
    pub name: &'a str,
    pub kind: Kind,
    pub url: Option<&'a str>,
    pub items_path: &'a str,
    pub key_field: &'a str,
    pub label_field: &'a str,
    pub frequency: Option<Frequency>,
    /// The `Authorization` header, when it is given.
    pub authorization: Option<&'a str>,
}

impl SourceInput<'_> {
    /// Checks all of it, every error at once. `allow_http`: plain-HTTP
    /// addresses, for development and tests only.
    pub fn validate(&self, allow_http: bool) -> Result<(), Vec<FieldError>> {
        let mut v = Violations::new();
        text(&mut v, "name", self.name, 100);
        self.reading(&mut v, allow_http);
        match self.kind {
            Kind::Json if self.frequency.is_none() => v.add("frequency", "required"),
            Kind::Csv if self.frequency.is_some() => v.add("frequency", "not_applicable"),
            _ => {}
        }
        v.into_result()
    }

    /// Checks what reading it needs, to try it before it has a name.
    pub fn validate_reading(&self, allow_http: bool) -> Result<(), Vec<FieldError>> {
        let mut v = Violations::new();
        self.reading(&mut v, allow_http);
        v.into_result()
    }

    fn reading(&self, v: &mut Violations, allow_http: bool) {
        text(v, "keyField", self.key_field, 200);
        text(v, "labelField", self.label_field, 200);
        match self.kind {
            Kind::Json => {
                match self.url {
                    None | Some("") => v.add("url", "required"),
                    Some(url) if !is_address(url, allow_http) => v.add("url", "format"),
                    Some(_) => {}
                }
                if self.items_path.chars().count() > 200 {
                    v.add("itemsPath", "too_long");
                }
                if self
                    .authorization
                    .is_some_and(|a| a.len() > 4000 || !a.bytes().all(|b| (b' '..=b'~').contains(&b)))
                {
                    v.add("authorization", "format");
                }
            }
            Kind::Csv => {
                for (field, is_set) in [
                    ("url", self.url.is_some()),
                    ("itemsPath", !self.items_path.is_empty()),
                    ("authorization", self.authorization.is_some()),
                ] {
                    if is_set {
                        v.add(field, "not_applicable");
                    }
                }
            }
        }
    }
}

fn text(v: &mut Violations, field: &str, text: &str, max: usize) {
    if text.trim().is_empty() {
        v.add(field, "required");
    } else if text.chars().count() > max {
        v.add(field, "too_long");
    }
}

/// An absolute `https://` URL (`http://` when allowed), with a host and
/// without credentials nor fragment; unlike an issuer, it may have a query.
fn is_address(url: &str, allow_http: bool) -> bool {
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://").filter(|_| allow_http))
    else {
        return false;
    };
    let host = rest.split(['/', '?']).next().unwrap_or_default();
    url.len() <= 2000
        && !host.is_empty()
        && !host.contains('@')
        && !url.contains('#')
        && url.bytes().all(|b| b.is_ascii_graphic())
}

/// The scheme, host and port of `url`: a secret kept for one is never sent
/// to another.
pub fn origin(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or_default();
    let host = rest.split(['/', '?']).next().unwrap_or_default();
    format!("{scheme}://{host}").to_ascii_lowercase()
}

/// Why what a source gives is no list of values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    /// Not CSV with a header line, or no list where it should be.
    NotAList,
    /// No line or item has the property of the key.
    NoKey,
    /// Nor that of the label.
    NoLabel,
    /// Nothing at all: more likely a fault of the source than the end of
    /// every value.
    Empty,
    TooMany,
}

impl ReadError {
    /// A stable code, for the API and the translations.
    pub const fn code(self) -> &'static str {
        match self {
            Self::NotAList => "not_a_list",
            Self::NoKey => "no_key",
            Self::NoLabel => "no_label",
            Self::Empty => "empty",
            Self::TooMany => "too_many",
        }
    }
}

/// A value read from a source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalValue {
    pub key: String,
    pub label: String,
}

/// What was read: the values in the order of the source, and how many lines
/// were left out (no key or label, too long, or a key already seen).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Read {
    pub values: Vec<ExternalValue>,
    pub skipped: usize,
}

/// The values of `items`, each with its key and its label when it has them.
pub fn collect(items: impl IntoIterator<Item = (Option<String>, Option<String>)>) -> Result<Read, ReadError> {
    let mut read = Read::default();
    let mut seen = BTreeSet::new();
    let (mut keys, mut labels, mut count) = (false, false, 0);
    for (key, label) in items {
        count += 1;
        keys |= key.is_some();
        labels |= label.is_some();
        let clean = |text: Option<String>| {
            text.map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|t| !t.is_empty() && t.chars().count() <= VALUE_MAX_CHARS && !t.contains('\0'))
        };
        match (clean(key), clean(label)) {
            (Some(key), Some(label)) if seen.insert(key.clone()) => {
                read.values.push(ExternalValue { key, label });
            }
            _ => read.skipped += 1,
        }
        if read.values.len() > MAX_VALUES {
            return Err(ReadError::TooMany);
        }
    }
    match (count, keys, labels) {
        (0, ..) => Err(ReadError::Empty),
        (_, false, _) => Err(ReadError::NoKey),
        (_, _, false) => Err(ReadError::NoLabel),
        _ if read.values.is_empty() => Err(ReadError::Empty),
        _ => Ok(read),
    }
}

/// The values of a CSV file: its first line names the columns; the
/// separator is the comma, the semicolon or the tab, whichever that line has
/// most.
pub fn read_csv(content: &str, key_field: &str, label_field: &str) -> Result<Read, ReadError> {
    let content = content.trim_start_matches('\u{feff}');
    let header = content.lines().next().unwrap_or_default();
    let separator = [',', ';', '\t']
        .into_iter()
        .rev()
        .max_by_key(|s| header.matches(*s).count())
        .unwrap_or(',');
    let mut rows = records(content, separator)?.into_iter();
    let columns = rows.next().ok_or(ReadError::Empty)?;
    let column = |name: &str| {
        let name = name.trim().to_lowercase();
        columns.iter().position(|c| c.trim().to_lowercase() == name)
    };
    let key = column(key_field).ok_or(ReadError::NoKey)?;
    let label = column(label_field).ok_or(ReadError::NoLabel)?;
    collect(
        rows.filter(|row| row.iter().any(|cell| !cell.trim().is_empty()))
            .map(|row| (row.get(key).cloned(), row.get(label).cloned())),
    )
}

/// The records of a CSV file (RFC 4180): quoted cells may hold the
/// separator, line breaks and doubled quotes.
fn records(content: &str, separator: char) -> Result<Vec<Vec<String>>, ReadError> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = content.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            c if quoted => cell.push(c),
            '"' if cell.trim().is_empty() => {
                cell.clear();
                quoted = true;
            }
            c if c == separator => row.push(std::mem::take(&mut cell)),
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            c => cell.push(c),
        }
    }
    if quoted {
        return Err(ReadError::NotAList);
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(key: &str, label: &str) -> ExternalValue {
        ExternalValue {
            key: key.to_owned(),
            label: label.to_owned(),
        }
    }

    fn json() -> SourceInput<'static> {
        SourceInput {
            name: "Customers",
            kind: Kind::Json,
            url: Some("https://erp.example.org/customers?active=1"),
            items_path: "data.items",
            key_field: "id",
            label_field: "name",
            frequency: Some(Frequency::Daily),
            authorization: Some("Bearer abc"),
        }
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
    fn a_source_is_checked_all_at_once() {
        assert_eq!(json().validate(false), Ok(()));
        let wrong = SourceInput {
            name: " ",
            url: Some("http://erp.example.org"),
            key_field: "",
            frequency: None,
            authorization: Some("Bearer a\r\nX: b"),
            ..json()
        };
        assert_eq!(
            codes(wrong.validate(false)),
            [
                ("name".to_owned(), "required"),
                ("keyField".to_owned(), "required"),
                ("url".to_owned(), "format"),
                ("authorization".to_owned(), "format"),
                ("frequency".to_owned(), "required"),
            ]
        );
        assert_eq!(
            codes(wrong.validate_reading(true)),
            [
                ("keyField".to_owned(), "required"),
                ("authorization".to_owned(), "format")
            ]
        );
        for url in [
            "",
            "https://",
            "https://ana@erp.example.org/",
            "ftp://a.b",
            "https://a.b/#x",
            "https://a.b/ x",
        ] {
            let wrong = SourceInput {
                url: Some(url),
                ..json()
            };
            assert!(wrong.validate(true).is_err(), "{url}");
        }
    }

    #[test]
    fn a_file_has_no_address() {
        let file = SourceInput {
            kind: Kind::Csv,
            ..json()
        };
        assert_eq!(
            codes(file.validate(false)),
            [
                ("url".to_owned(), "not_applicable"),
                ("itemsPath".to_owned(), "not_applicable"),
                ("authorization".to_owned(), "not_applicable"),
                ("frequency".to_owned(), "not_applicable"),
            ]
        );
    }

    #[test]
    fn a_secret_stays_with_its_site() {
        assert_eq!(
            origin("https://ERP.example.org:8443/a?b"),
            "https://erp.example.org:8443"
        );
        assert_eq!(origin("https://a.b?x=/c"), "https://a.b");
        assert_ne!(origin("https://a.b/"), origin("http://a.b/"));
    }

    #[test]
    fn a_file_is_read_with_its_separator_and_quotes() {
        let csv = "\u{feff}Code;Name\r\nC1;Acme\r\n\r\nC2;\"Smith; \"\"Sons\"\"\"\nC3;\" two\nlines \"";
        let read = read_csv(csv, "code", " NAME ").unwrap();
        assert_eq!(
            read.values,
            [
                value("C1", "Acme"),
                value("C2", "Smith; \"Sons\""),
                value("C3", "two lines")
            ]
        );
        assert_eq!(read.skipped, 0);
        assert_eq!(
            read_csv("k\tl\n1\ta,b", "k", "l").unwrap().values,
            [value("1", "a,b")]
        );
        assert_eq!(read_csv("k\n1\n2", "k", "k").unwrap().values.len(), 2);
    }

    #[test]
    fn a_line_without_key_or_label_or_seen_before_is_left_out() {
        let read = read_csv("k,l\n1,a\n,b\n3,\n1,c\n5", "k", "l").unwrap();
        assert_eq!(read.values, [value("1", "a")]);
        assert_eq!(read.skipped, 4);
        let long = format!("k,l\n1,{}\n2,b", "x".repeat(VALUE_MAX_CHARS + 1));
        assert_eq!(read_csv(&long, "k", "l").unwrap().values, [value("2", "b")]);
    }

    #[test]
    fn what_is_no_list_of_values_says_why() {
        for (csv, error) in [
            ("", ReadError::Empty),
            ("k,l", ReadError::Empty),
            ("k,l\n,", ReadError::Empty),
            ("k,l\n,a", ReadError::Empty),
            ("a,l\n1,2", ReadError::NoKey),
            ("k,b\n1,2", ReadError::NoLabel),
            ("k,l\n1,\"a", ReadError::NotAList),
        ] {
            assert_eq!(read_csv(csv, "k", "l"), Err(error), "{csv:?}");
        }
        let items = |n: usize| (0..n).map(|i| (Some(i.to_string()), Some("x".to_owned())));
        assert_eq!(collect(items(MAX_VALUES)).unwrap().values.len(), MAX_VALUES);
        assert_eq!(collect(items(MAX_VALUES + 1)), Err(ReadError::TooMany));
        assert_eq!(collect([(None, Some("a".to_owned()))]), Err(ReadError::NoKey));
        assert_eq!(collect([(Some("a".to_owned()), None)]), Err(ReadError::NoLabel));
    }

    #[test]
    fn kinds_and_frequencies_round_trip() {
        for kind in [Kind::Csv, Kind::Json] {
            assert_eq!(Kind::parse(kind.as_str()), Some(kind));
        }
        for frequency in Frequency::ALL {
            assert_eq!(Frequency::parse(frequency.as_str()), Some(frequency));
        }
        assert!(Frequency::Hourly.hours() < Frequency::Daily.hours());
        assert_eq!(Kind::parse("xml"), None);
    }
}
