//! Time logged on tickets (specification §10, L10-US01): durations, the
//! rules an entry follows, who changes it.
//!
//! An entry records the time a member spent on a ticket: a local work date
//! (no time zone: the day they worked), a duration in minutes, a comment and
//! a billable flag. One logs only for oneself. A duration is typed as
//! `1h30`, `1.5` (hours), `1,5` (French decimal comma), `90m` or `1:30`
//! ([`parse_duration`]); it is stored in minutes.
//!
//! An entry lasts more than nothing and at most a day; the entries of a
//! person on one date add up to at most 24 h; the work date is at most the
//! person's today. Its author changes and deletes it while they may log time
//! there; those who administer the project change and delete anyone's.

use crate::dates::Date;

use crate::validation::Violations;

/// Minutes in a day: the most an entry, or a person's day, holds.
pub const DAY_MINUTES: i32 = 24 * 60;

/// Longest comment, in characters.
pub const COMMENT_MAX_CHARS: usize = 2000;

/// Why a typed duration was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurationError {
    /// Nothing typed.
    Empty,
    /// Not a duration this module reads.
    Invalid,
}

impl DurationError {
    /// The field error code.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Empty => "required",
            Self::Invalid => "invalid",
        }
    }
}

/// A decimal number of `raw`, with a dot or a comma: `1.5`, `1,5`, `2`,
/// `.5`; none for anything else (signs, exponents, several separators).
fn decimal(raw: &str) -> Option<f64> {
    if raw.is_empty() || raw.chars().any(|c| !(c.is_ascii_digit() || c == '.' || c == ',')) {
        return None;
    }
    let normalized = raw.replace(',', ".");
    if normalized.matches('.').count() > 1 || normalized == "." {
        return None;
    }
    normalized.parse::<f64>().ok()
}

/// Whole digits of `raw`: `30`; none otherwise.
fn digits(raw: &str) -> Option<i64> {
    if raw.is_empty() || raw.len() > 6 || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse().ok()
}

/// Rounds `hours` to whole minutes; none when out of any sensible range.
fn minutes_of_hours(hours: f64) -> Option<i64> {
    let minutes = (hours * 60.0).round();
    if !(minutes.is_finite() && (0.0..=1_000_000.0).contains(&minutes)) {
        return None;
    }
    // A whole number from 0 to 1,000,000: exact as an i64.
    #[allow(clippy::cast_possible_truncation)]
    Some(minutes as i64)
}

/// The minutes `raw` stands for, whatever the language typed in:
///
/// * hours and minutes: `1h30`, `1 h 30`, `1h30m`, `1h30min`, `2h`, `1:30`
///   (two digits after the colon);
/// * decimal hours, with a dot or a comma: `1.5`, `1,5`, `1.5h`, `2`;
/// * minutes: `90m`, `90 min`, `45mn`.
///
/// Case and spaces do not matter; decimal hours are rounded to the minute.
/// Whether the duration is allowed for an entry is [`check_minutes`]'s
/// business: `0` reads as zero minutes.
pub fn parse_duration(raw: &str) -> Result<i64, DurationError> {
    // Spaces may sit around units, never inside a number: `1 2` is no `12`.
    let chars: Vec<char> = raw.trim().chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if c.is_whitespace() {
            let before = chars[..i].iter().rev().find(|c| !c.is_whitespace());
            let after = chars[i + 1..].iter().find(|c| !c.is_whitespace());
            let numeric = |c: Option<&char>| c.is_some_and(|c| c.is_ascii_digit() || *c == '.' || *c == ',');
            if numeric(before) && numeric(after) {
                return Err(DurationError::Invalid);
            }
        }
    }
    let compact: String = raw
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_lowercase();
    if compact.is_empty() {
        return Err(DurationError::Empty);
    }
    let invalid = DurationError::Invalid;
    // Minutes only.
    for suffix in ["min", "mn", "m"] {
        if let Some(number) = compact.strip_suffix(suffix)
            && !number.contains('h')
        {
            return digits(number).ok_or(invalid);
        }
    }
    // Hours and minutes: `1:30`.
    if let Some((hours, rest)) = compact.split_once(':') {
        let (hours, minutes) = (digits(hours).ok_or(invalid)?, digits(rest).ok_or(invalid)?);
        // Two digits of minutes: `1:5` is no `1:05`.
        return if minutes < 60 && rest.len() == 2 {
            Ok(hours * 60 + minutes)
        } else {
            Err(invalid)
        };
    }
    // Hours, then maybe minutes: `1h30`, `1h30m`, `1.5h`, `2h`.
    if let Some((hours, rest)) = compact.split_once('h') {
        let rest = ["min", "mn", "m"]
            .into_iter()
            .find_map(|suffix| rest.strip_suffix(suffix))
            .unwrap_or(rest);
        if rest.is_empty() {
            return decimal(hours).and_then(minutes_of_hours).ok_or(invalid);
        }
        let (hours, minutes) = (digits(hours).ok_or(invalid)?, digits(rest).ok_or(invalid)?);
        return if minutes < 60 {
            Ok(hours * 60 + minutes)
        } else {
            Err(invalid)
        };
    }
    // Decimal hours: `1.5`, `1,5`, `2`.
    decimal(&compact).and_then(minutes_of_hours).ok_or(invalid)
}

/// Checks that one entry may last `minutes`: more than nothing, at most a
/// day. `field` names the field in the errors (`duration`, `minutes`).
pub fn check_minutes(minutes: i64, field: &str, violations: &mut Violations) {
    if minutes <= 0 || minutes > i64::from(DAY_MINUTES) {
        violations.add(field, "out_of_range");
    }
}

/// What an entry is checked against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry<'a> {
    pub work_date: Date,
    pub minutes: i64,
    pub comment: Option<&'a str>,
}

/// The day an entry is checked in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Day {
    /// Today for the person logging, in their time zone.
    pub today: Date,
    /// What the person already logged on the entry's work date, the entry
    /// itself left out when it is being changed.
    pub logged_minutes: i64,
}

/// Every problem of `entry` logged on `day`: its duration (in `field`), its
/// work date in the future, its comment too long, the person's day past
/// 24 h (`day_limit` on `field`).
pub fn check(entry: &Entry<'_>, day: &Day, field: &str) -> Result<(), Vec<crate::validation::FieldError>> {
    let mut violations = Violations::new();
    let in_range = entry.minutes > 0 && entry.minutes <= i64::from(DAY_MINUTES);
    check_minutes(entry.minutes, field, &mut violations);
    if in_range && day.logged_minutes + entry.minutes > i64::from(DAY_MINUTES) {
        violations.add(field, "day_limit");
    }
    if entry.work_date > day.today {
        violations.add("workDate", "in_future");
    }
    if entry
        .comment
        .is_some_and(|c| c.chars().count() > COMMENT_MAX_CHARS)
    {
        violations.add("comment", "too_long");
    }
    violations.into_result()
}

/// A comment as stored: trimmed, none when blank.
pub fn comment(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim).filter(|c| !c.is_empty()).map(str::to_owned)
}

/// What the member acting may do with time entries on a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Acting {
    pub account: u128,
    /// Holds `log_time` on the ticket's project.
    pub logs_time: bool,
    /// Administers the project (or the tenant).
    pub administers: bool,
}

/// Whether `acting` may log time there: for themselves, with `log_time`.
pub const fn can_log(acting: &Acting) -> bool {
    acting.logs_time
}

/// Whether `acting` may change or delete the entry logged by `author` (none:
/// an erased account): its author while they may still log time there, or
/// those who administer the project.
pub fn can_change(author: Option<u128>, acting: &Acting) -> bool {
    acting.administers || (acting.logs_time && author == Some(acting.account))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validation::FieldError;

    fn date(year: i32, month: u32, day: u32) -> Date {
        Date::from_ymd(year, month, day).unwrap()
    }

    #[test]
    fn hours_and_minutes_read_whatever_the_spelling() {
        for (raw, minutes) in [
            ("1h30", 90),
            ("1H30", 90),
            ("1 h 30", 90),
            ("1h30m", 90),
            ("1h30min", 90),
            ("1h05", 65),
            ("2h", 120),
            ("0h45", 45),
            ("1:30", 90),
            ("0:05", 5),
            ("24h", 1440),
        ] {
            assert_eq!(parse_duration(raw), Ok(minutes), "{raw}");
        }
    }

    #[test]
    fn decimal_hours_read_with_a_dot_or_a_french_comma() {
        for (raw, minutes) in [
            ("1.5", 90),
            ("1,5", 90),
            ("1.5h", 90),
            ("1,5 h", 90),
            ("2", 120),
            (".5", 30),
            ("0,25", 15),
            ("7.75", 465),
            (" 3 ", 180),
        ] {
            assert_eq!(parse_duration(raw), Ok(minutes), "{raw}");
        }
    }

    #[test]
    fn decimal_hours_round_to_the_minute() {
        assert_eq!(parse_duration("0.01"), Ok(1));
        assert_eq!(parse_duration("0.33"), Ok(20));
        assert_eq!(parse_duration("0.005"), Ok(0));
    }

    #[test]
    fn minutes_read_with_their_suffix() {
        for (raw, minutes) in [("90m", 90), ("90 min", 90), ("45mn", 45), ("45M", 45)] {
            assert_eq!(parse_duration(raw), Ok(minutes), "{raw}");
        }
    }

    #[test]
    fn nothing_typed_is_required() {
        assert_eq!(parse_duration(""), Err(DurationError::Empty));
        assert_eq!(parse_duration("   "), Err(DurationError::Empty));
        assert_eq!(DurationError::Empty.code(), "required");
    }

    #[test]
    fn anything_else_is_invalid() {
        for raw in [
            "abc", "-1", "-1h", "1h-30", "1.5.2", "1,5,2", "1h60", "1h90", "1:60", "1:5:0", "h30", "1e2",
            "1.5m", "1h1.5", "1 2", "1d", ".", ",", "m", "1:", ":30", "1:030", "1:5", "+2",
        ] {
            assert_eq!(parse_duration(raw), Err(DurationError::Invalid), "{raw}");
        }
        assert_eq!(DurationError::Invalid.code(), "invalid");
    }

    #[test]
    fn huge_numbers_are_invalid_not_a_panic() {
        assert_eq!(
            parse_duration("99999999999999999999"),
            Err(DurationError::Invalid)
        );
        assert_eq!(parse_duration("9999999h"), Err(DurationError::Invalid));
        assert_eq!(parse_duration("1e308"), Err(DurationError::Invalid));
    }

    fn day(logged_minutes: i64) -> Day {
        Day {
            today: date(2026, 11, 6),
            logged_minutes,
        }
    }

    fn entry(minutes: i64) -> Entry<'static> {
        Entry {
            work_date: date(2026, 11, 6),
            minutes,
            comment: None,
        }
    }

    #[test]
    fn an_entry_lasts_more_than_nothing_and_at_most_a_day() {
        assert_eq!(check(&entry(1), &day(0), "duration"), Ok(()));
        assert_eq!(check(&entry(1440), &day(0), "duration"), Ok(()));
        for minutes in [0, -30, 1441] {
            assert_eq!(
                check(&entry(minutes), &day(0), "duration"),
                Err(vec![FieldError::new("duration", "out_of_range")]),
                "{minutes}"
            );
        }
    }

    #[test]
    fn a_persons_day_holds_at_most_24_hours() {
        assert_eq!(check(&entry(180), &day(1260), "minutes"), Ok(()));
        assert_eq!(
            check(&entry(181), &day(1260), "minutes"),
            Err(vec![FieldError::new("minutes", "day_limit")])
        );
        // An entry out of range is not also reported against the day.
        assert_eq!(
            check(&entry(1500), &day(600), "minutes"),
            Err(vec![FieldError::new("minutes", "out_of_range")])
        );
    }

    #[test]
    fn time_is_logged_up_to_today_not_ahead() {
        let yesterday = Entry {
            work_date: date(2026, 11, 5),
            ..entry(60)
        };
        assert_eq!(check(&yesterday, &day(0), "duration"), Ok(()));
        let tomorrow = Entry {
            work_date: date(2026, 11, 7),
            ..entry(60)
        };
        assert_eq!(
            check(&tomorrow, &day(0), "duration"),
            Err(vec![FieldError::new("workDate", "in_future")])
        );
    }

    #[test]
    fn every_problem_is_reported_at_once() {
        let long = "é".repeat(COMMENT_MAX_CHARS + 1);
        let fits = "é".repeat(COMMENT_MAX_CHARS);
        let bad = Entry {
            work_date: date(2026, 12, 1),
            minutes: 0,
            comment: Some(&long),
        };
        assert_eq!(
            check(&bad, &day(0), "duration"),
            Err(vec![
                FieldError::new("duration", "out_of_range"),
                FieldError::new("workDate", "in_future"),
                FieldError::new("comment", "too_long"),
            ])
        );
        let good = Entry {
            comment: Some(&fits),
            ..entry(30)
        };
        assert_eq!(check(&good, &day(0), "duration"), Ok(()));
    }

    #[test]
    fn comments_are_trimmed_and_blank_ones_dropped() {
        assert_eq!(comment(Some("  OIDC client  ")), Some("OIDC client".to_owned()));
        assert_eq!(comment(Some("   ")), None);
        assert_eq!(comment(None), None);
    }

    #[test]
    fn authors_change_their_entries_administrators_anyones() {
        let author = Acting {
            account: 1,
            logs_time: true,
            administers: false,
        };
        assert!(can_log(&author));
        assert!(can_change(Some(1), &author));
        assert!(!can_change(Some(2), &author));
        assert!(!can_change(None, &author));
        // An author who lost `log_time` no longer changes their entries.
        let former = Acting {
            logs_time: false,
            ..author
        };
        assert!(!can_log(&former));
        assert!(!can_change(Some(1), &former));
        let administrator = Acting {
            account: 9,
            logs_time: false,
            administers: true,
        };
        assert!(can_change(Some(1), &administrator));
        assert!(can_change(None, &administrator));
        assert!(!can_log(&administrator));
    }
}
