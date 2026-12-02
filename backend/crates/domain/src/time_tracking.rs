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
//!
//! Remaining work (L10-US02) is the ticket's system field `remaining`, in
//! hours with two decimals, whose history the hours burndown replays. Those
//! who log time or edit there re-estimate it; logging time suggests the
//! remaining work less the time logged ([`suggest_remaining`]).
//!
//! A member reviews their time over a period (L10-US03) with its totals per
//! local day, per ISO week (Monday to Sunday) and over the period, billable
//! time apart ([`Totals::of_days`]).

use crate::dates::Date;

use crate::validation::Violations;

/// Minutes in a day: the most an entry, or a person's day, holds.
pub const DAY_MINUTES: i32 = 24 * 60;

/// Longest comment, in characters.
pub const COMMENT_MAX_CHARS: usize = 2000;

/// The most remaining work a ticket holds, in minutes: what a typed
/// duration reads up to (about 16,666 hours).
pub const REMAINING_MAX_MINUTES: i64 = 1_000_000;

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

/// Checks remaining work of `minutes`: none below zero, none past
/// [`REMAINING_MAX_MINUTES`]. `field` names the field in the errors.
pub fn check_remaining(minutes: i64, field: &str, violations: &mut Violations) {
    if !(0..=REMAINING_MAX_MINUTES).contains(&minutes) {
        violations.add(field, "out_of_range");
    }
}

/// The remaining work to suggest once `logged` minutes are logged on a
/// ticket with `previous` minutes left: the difference, never below zero;
/// none when the ticket holds no remaining work.
pub fn suggest_remaining(previous: Option<i64>, logged: i64) -> Option<i64> {
    previous.map(|left| (left - logged.max(0)).max(0))
}

/// The value the `remaining` field stores for `minutes`: hours, rounded to
/// two decimals (the field's precision).
#[allow(clippy::cast_precision_loss)]
pub fn hours_of(minutes: i64) -> f64 {
    // Minutes up to REMAINING_MAX_MINUTES: exact as an f64.
    (minutes as f64 / 60.0 * 100.0).round() / 100.0
}

/// The minutes of a `remaining` field value in hours; none when it is not a
/// sensible amount (negative, not finite, past the most a ticket holds).
pub fn minutes_of(hours: f64) -> Option<i64> {
    let minutes = (hours * 60.0).round();
    if !minutes.is_finite() || minutes < 0.0 {
        return None;
    }
    // Whole and bounded below: exact as an i64 up to the maximum checked.
    #[allow(clippy::cast_possible_truncation)]
    let minutes = minutes.min(1e15) as i64;
    (minutes <= REMAINING_MAX_MINUTES).then_some(minutes)
}

/// Time logged, billable time apart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Spent {
    pub minutes: i64,
    pub billable_minutes: i64,
}

impl Spent {
    fn add(&mut self, other: Spent) {
        self.minutes += other.minutes;
        self.billable_minutes += other.billable_minutes;
    }
}

/// The time of one local day, or of the week starting on `date` (a Monday).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dated {
    pub date: Date,
    pub spent: Spent,
}

/// A member's time over a period: per day logged, per ISO week, in all.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Totals {
    /// The days with time logged, oldest first.
    pub days: Vec<Dated>,
    /// The ISO weeks with time logged, by their Monday, oldest first. A week
    /// only partly in the period counts its days in the period.
    pub weeks: Vec<Dated>,
    pub period: Spent,
}

impl Totals {
    /// The totals of `days`, each a day's time, in any order.
    pub fn of_days(mut days: Vec<Dated>) -> Self {
        days.sort_by_key(|day| day.date);
        let mut weeks: Vec<Dated> = Vec::new();
        let mut period = Spent::default();
        for day in &days {
            period.add(day.spent);
            let monday = monday_of(day.date);
            match weeks.last_mut() {
                Some(week) if week.date == monday => week.spent.add(day.spent),
                _ => weeks.push(Dated {
                    date: monday,
                    spent: day.spent,
                }),
            }
        }
        Self { days, weeks, period }
    }
}

/// The Monday starting the ISO week of `date`.
pub fn monday_of(date: Date) -> Date {
    // At most 6: fits an i32.
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    date.add_days(-(date.weekday().index() as i32))
}

/// What the member acting may do with time entries on a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Acting {
    pub account: u128,
    /// Holds `log_time` on the ticket's project.
    pub logs_time: bool,
    /// Holds `edit` on the ticket's project.
    pub edits: bool,
    /// Administers the project (or the tenant).
    pub administers: bool,
}

/// Whether `acting` may log time there: for themselves, with `log_time`.
pub const fn can_log(acting: &Acting) -> bool {
    acting.logs_time
}

/// Whether `acting` may re-estimate the remaining work of the project's
/// tickets: those who log time there, and those who edit its tickets.
pub const fn can_estimate(acting: &Acting) -> bool {
    acting.logs_time || acting.edits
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

    fn spent(minutes: i64, billable_minutes: i64) -> Spent {
        Spent {
            minutes,
            billable_minutes,
        }
    }

    fn dated(date: Date, minutes: i64, billable_minutes: i64) -> Dated {
        Dated {
            date,
            spent: spent(minutes, billable_minutes),
        }
    }

    #[test]
    fn weeks_start_on_monday_across_months_and_years() {
        assert_eq!(monday_of(date(2026, 11, 2)), date(2026, 11, 2));
        assert_eq!(monday_of(date(2026, 11, 8)), date(2026, 11, 2));
        assert_eq!(monday_of(date(2026, 12, 2)), date(2026, 11, 30));
        // ISO week 53 of 2026 runs into 2027.
        assert_eq!(monday_of(date(2027, 1, 3)), date(2026, 12, 28));
        assert_eq!(monday_of(date(2027, 1, 4)), date(2027, 1, 4));
    }

    #[test]
    fn totals_add_up_per_day_week_and_period_billable_apart() {
        let totals = Totals::of_days(vec![
            dated(date(2027, 1, 2), 60, 0),
            dated(date(2026, 12, 28), 480, 300),
            dated(date(2026, 12, 27), 90, 90),
            dated(date(2027, 1, 4), 30, 30),
        ]);
        assert_eq!(
            totals.days.iter().map(|d| d.date).collect::<Vec<_>>(),
            [
                date(2026, 12, 27),
                date(2026, 12, 28),
                date(2027, 1, 2),
                date(2027, 1, 4)
            ]
        );
        assert_eq!(
            totals.weeks,
            [
                dated(date(2026, 12, 21), 90, 90),
                dated(date(2026, 12, 28), 540, 300),
                dated(date(2027, 1, 4), 30, 30),
            ]
        );
        assert_eq!(totals.period, spent(660, 420));
    }

    #[test]
    fn nothing_logged_totals_nothing() {
        let totals = Totals::of_days(Vec::new());
        assert!(totals.days.is_empty() && totals.weeks.is_empty());
        assert_eq!(totals.period, Spent::default());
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
    fn logging_suggests_the_remaining_work_less_the_time_logged() {
        assert_eq!(suggest_remaining(Some(600), 180), Some(420));
        assert_eq!(suggest_remaining(Some(120), 180), Some(0), "never below zero");
        assert_eq!(suggest_remaining(Some(0), 60), Some(0));
        assert_eq!(suggest_remaining(Some(300), 0), Some(300));
        assert_eq!(suggest_remaining(Some(300), -60), Some(300));
        assert_eq!(
            suggest_remaining(None, 180),
            None,
            "nothing estimated, nothing suggested"
        );
    }

    #[test]
    fn remaining_work_is_kept_in_hours_with_two_decimals() {
        assert_eq!(hours_of(420), 7.0);
        assert_eq!(hours_of(90), 1.5);
        assert_eq!(hours_of(1), 0.02);
        assert_eq!(hours_of(100), 1.67);
        assert_eq!(hours_of(0), 0.0);
        assert_eq!(minutes_of(7.0), Some(420));
        assert_eq!(minutes_of(1.67), Some(100));
        assert_eq!(minutes_of(0.02), Some(1));
        assert_eq!(minutes_of(64.0), Some(3840));
        for minutes in [0, 1, 59, 61, 100, 3840, REMAINING_MAX_MINUTES] {
            assert_eq!(minutes_of(hours_of(minutes)), Some(minutes), "{minutes}");
        }
        assert_eq!(minutes_of(-1.0), None);
        assert_eq!(minutes_of(f64::NAN), None);
        assert_eq!(minutes_of(f64::INFINITY), None);
        assert_eq!(minutes_of(1e12), None);
    }

    #[test]
    fn remaining_work_is_zero_or_more_and_bounded() {
        for (minutes, ok) in [
            (0, true),
            (420, true),
            (REMAINING_MAX_MINUTES, true),
            (-1, false),
            (REMAINING_MAX_MINUTES + 1, false),
        ] {
            let mut violations = Violations::new();
            check_remaining(minutes, "remaining", &mut violations);
            assert_eq!(violations.into_result().is_ok(), ok, "{minutes}");
        }
    }

    #[test]
    fn those_who_log_time_or_edit_re_estimate() {
        let acting = |logs_time, edits| Acting {
            account: 1,
            logs_time,
            edits,
            administers: false,
        };
        assert!(can_estimate(&acting(true, false)));
        assert!(can_estimate(&acting(false, true)));
        assert!(!can_estimate(&acting(false, false)));
    }

    #[test]
    fn authors_change_their_entries_administrators_anyones() {
        let author = Acting {
            account: 1,
            logs_time: true,
            edits: false,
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
            edits: false,
            administers: true,
        };
        assert!(can_change(Some(1), &administrator));
        assert!(can_change(None, &administrator));
        assert!(!can_log(&administrator));
    }
}
