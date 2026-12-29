//! Recurring tasks (specification §9, L11-US01): the rule of a series, its
//! RRULE (RFC 5545) and the schedule of its occurrences.
//!
//! A member fills a simple form (daily, weekly on some days, monthly on a
//! day or on the nth weekday, yearly; an interval; an end on a date, after
//! N occurrences or never), kept as a [`Rule`] and stored as the RRULE it
//! generates ([`Rule::to_rrule`], read back by [`Rule::parse`]): only the
//! subset the form produces is read.
//!
//! The rule gives local dates from the series' start ([`Rule::dates`]), so
//! a daylight saving change never moves them: a time of day, when there is
//! one, is local to the series' time zone too. The [`schedule`] then drops
//! the dates removed one by one (exceptions, the rule's own dates), and
//! applies the non-working day policy with a calendar: move to the next or
//! the previous working day, or drop. Two occurrences moved onto the same
//! day make one. As in RFC 5545, `COUNT` counts the rule's dates, before
//! exceptions and dropped non-working days.

use std::fmt::Write as _;

use crate::dates::{Date, Weekday};
use crate::validation::{FieldError, Violations};

/// The largest interval the form takes ("every 99 weeks").
pub const MAX_INTERVAL: u32 = 99;
/// The most occurrences an end "after N" takes.
pub const MAX_COUNT: u32 = 1000;
/// The most dates a series removes one by one.
pub const MAX_EXCEPTIONS: usize = 500;
/// How far an occurrence moves looking for a working day before it is
/// dropped.
pub const MAX_MOVE_DAYS: i32 = 31;
/// The most rule dates computed at once: ten years of a daily series.
pub const MAX_DATES: usize = 3660;
/// How far ahead occurrences become tickets (L11-US02): a week to a year,
/// 90 days by default.
pub const WINDOW_DAYS: std::ops::RangeInclusive<i64> = 7..=365;
pub const DEFAULT_WINDOW_DAYS: i64 = 90;

/// Checks a materialization window of `days` (field `field`).
pub fn check_window(days: i64, field: &str) -> Result<(), Vec<FieldError>> {
    let mut violations = Violations::new();
    if !WINDOW_DAYS.contains(&days) {
        violations.add(field, "out_of_range");
    }
    violations.into_result()
}

/// How often a series repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frequency {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl Frequency {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
            Self::Yearly => "yearly",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::Daily, Self::Weekly, Self::Monthly, Self::Yearly]
            .into_iter()
            .find(|f| f.as_str() == value)
    }

    const fn rrule(self) -> &'static str {
        match self {
            Self::Daily => "DAILY",
            Self::Weekly => "WEEKLY",
            Self::Monthly => "MONTHLY",
            Self::Yearly => "YEARLY",
        }
    }
}

/// Which day of the month a monthly series falls on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonthDay {
    /// The day of the month, 1 to 31; months without it are skipped.
    Day(u32),
    /// The nth weekday of the month (1 to 5), or the last one (-1); months
    /// without a 5th are skipped.
    Nth(i32, Weekday),
}

/// When a series stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Never,
    /// On this date, included.
    Until(Date),
    /// After this many occurrences of the rule.
    Count(u32),
}

/// What happens to an occurrence on a non-working day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NonWorkingDay {
    /// It moves to the next working day.
    Next,
    /// It moves to the previous working day.
    Previous,
    /// It is dropped.
    Skip,
}

impl NonWorkingDay {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Next => "next",
            Self::Previous => "previous",
            Self::Skip => "skip",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::Next, Self::Previous, Self::Skip]
            .into_iter()
            .find(|p| p.as_str() == value)
    }
}

/// The recurrence of a series.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub frequency: Frequency,
    /// Every `interval` days, weeks, months or years.
    pub interval: u32,
    /// Weekly: the days, Monday first; the start's day when empty.
    pub weekdays: Vec<Weekday>,
    /// Monthly: the day; the start's day of the month when `None`.
    pub month_day: Option<MonthDay>,
    /// The first day of the series (RFC 5545's `DTSTART`, a local date).
    pub start: Date,
    pub end: End,
}

/// The two-letter RFC 5545 code of `weekday`.
pub const fn weekday_code(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Monday => "MO",
        Weekday::Tuesday => "TU",
        Weekday::Wednesday => "WE",
        Weekday::Thursday => "TH",
        Weekday::Friday => "FR",
        Weekday::Saturday => "SA",
        Weekday::Sunday => "SU",
    }
}

/// The weekday of a two-letter code, either case (`MO`, `th`).
pub fn parse_weekday(code: &str) -> Option<Weekday> {
    Weekday::ALL
        .into_iter()
        .find(|w| weekday_code(*w).eq_ignore_ascii_case(code))
}

impl Rule {
    /// The problems of the rule, on the form's fields: `interval`,
    /// `weekdays`, `monthDay`, `monthWeek`, `startsOn`, `endsOn`, `count`.
    pub fn check(&self) -> Result<(), Vec<FieldError>> {
        let mut violations = Violations::new();
        if !(1..=MAX_INTERVAL).contains(&self.interval) {
            violations.add("interval", "out_of_range");
        }
        if !self.weekdays.is_empty() && self.frequency != Frequency::Weekly {
            violations.add("weekdays", "not_allowed");
        }
        match self.month_day {
            Some(_) if self.frequency != Frequency::Monthly => violations.add("monthDay", "not_allowed"),
            Some(MonthDay::Day(day)) if !(1..=31).contains(&day) => {
                violations.add("monthDay", "out_of_range");
            }
            Some(MonthDay::Nth(n, _)) if !(n == -1 || (1..=5).contains(&n)) => {
                violations.add("monthWeek", "out_of_range");
            }
            _ => {}
        }
        if !self.start.is_plannable() {
            violations.add("startsOn", "out_of_range");
        }
        match self.end {
            End::Until(until) if until < self.start => violations.add("endsOn", "before_start"),
            End::Until(until) if !until.is_plannable() => violations.add("endsOn", "out_of_range"),
            End::Count(count) if !(1..=MAX_COUNT).contains(&count) => {
                violations.add("count", "out_of_range");
            }
            _ => {}
        }
        violations.into_result()
    }

    /// The RRULE of the rule, without its start: `FREQ=WEEKLY;BYDAY=MO,TH`,
    /// `FREQ=MONTHLY;INTERVAL=2;BYDAY=2TU;COUNT=10`…
    pub fn to_rrule(&self) -> String {
        let mut rule = format!("FREQ={}", self.frequency.rrule());
        if self.interval != 1 {
            let _ = write!(rule, ";INTERVAL={}", self.interval);
        }
        if self.frequency == Frequency::Weekly && !self.weekdays.is_empty() {
            let days: Vec<&str> = self.sorted_weekdays().into_iter().map(weekday_code).collect();
            let _ = write!(rule, ";BYDAY={}", days.join(","));
        }
        match self.month_day {
            Some(MonthDay::Day(day)) => {
                let _ = write!(rule, ";BYMONTHDAY={day}");
            }
            Some(MonthDay::Nth(n, weekday)) => {
                let _ = write!(rule, ";BYDAY={n}{}", weekday_code(weekday));
            }
            None => {}
        }
        match self.end {
            End::Never => {}
            End::Until(until) => {
                let (year, month, day) = until.ymd();
                let _ = write!(rule, ";UNTIL={year:04}{month:02}{day:02}");
            }
            End::Count(count) => {
                let _ = write!(rule, ";COUNT={count}");
            }
        }
        rule
    }

    /// The rule of `rrule` (as [`Self::to_rrule`] writes it) from `start`;
    /// `None` for anything else.
    pub fn parse(rrule: &str, start: Date) -> Option<Self> {
        let mut rule = Self {
            frequency: Frequency::Daily,
            interval: 1,
            weekdays: Vec::new(),
            month_day: None,
            start,
            end: End::Never,
        };
        let mut frequency = None;
        for part in rrule.split(';') {
            let (key, value) = part.split_once('=')?;
            match key {
                "FREQ" if frequency.is_none() => {
                    frequency = Some(match value {
                        "DAILY" => Frequency::Daily,
                        "WEEKLY" => Frequency::Weekly,
                        "MONTHLY" => Frequency::Monthly,
                        "YEARLY" => Frequency::Yearly,
                        _ => return None,
                    });
                }
                "INTERVAL" => rule.interval = value.parse().ok()?,
                "BYMONTHDAY" => rule.month_day = Some(MonthDay::Day(value.parse().ok()?)),
                "BYDAY" => match frequency {
                    Some(Frequency::Weekly) => {
                        rule.weekdays = value.split(',').map(parse_weekday).collect::<Option<_>>()?;
                    }
                    Some(Frequency::Monthly) => {
                        let split = value.len().checked_sub(2)?;
                        let n = value.get(..split)?.parse().ok()?;
                        rule.month_day = Some(MonthDay::Nth(n, parse_weekday(value.get(split..)?)?));
                    }
                    _ => return None,
                },
                "COUNT" if rule.end == End::Never => rule.end = End::Count(value.parse().ok()?),
                "UNTIL" if rule.end == End::Never => {
                    let digits = |range: std::ops::Range<usize>| -> Option<u32> {
                        let part = value.get(range)?;
                        part.bytes()
                            .all(|b| b.is_ascii_digit())
                            .then(|| part.parse().ok())?
                    };
                    if value.len() != 8 {
                        return None;
                    }
                    let year = i32::try_from(digits(0..4)?).ok()?;
                    rule.end = End::Until(Date::from_ymd(year, digits(4..6)?, digits(6..8)?)?);
                }
                _ => return None,
            }
        }
        rule.frequency = frequency?;
        rule.check().ok()?;
        Some(rule)
    }

    fn sorted_weekdays(&self) -> Vec<Weekday> {
        let mut days = if self.weekdays.is_empty() {
            vec![self.start.weekday()]
        } else {
            self.weekdays.clone()
        };
        days.sort();
        days.dedup();
        days
    }

    /// The rule's dates, in order, from its start to its end and to
    /// `through` included, [`MAX_DATES`] at most.
    pub fn dates(&self, through: Date) -> Vec<Date> {
        let last = match self.end {
            End::Until(until) => until.min(through),
            End::Never | End::Count(_) => through,
        };
        let count = match self.end {
            End::Count(count) => usize::try_from(count).unwrap_or(MAX_DATES).min(MAX_DATES),
            End::Never | End::Until(_) => MAX_DATES,
        };
        let interval = i32::try_from(self.interval.max(1)).unwrap_or(1);
        let mut dates = Vec::new();
        let push = |date: Date, dates: &mut Vec<Date>| {
            if date >= self.start && date <= last && dates.len() < count {
                dates.push(date);
            }
        };
        let (start_year, start_month, start_day) = self.start.ymd();
        let mut period: i32 = 0;
        loop {
            // The first day of the period: past `last`, or enough dates, stops.
            let first = match self.frequency {
                Frequency::Daily => self.start.add_days(period * interval),
                Frequency::Weekly => monday_of(self.start).add_days(period * interval * 7),
                Frequency::Monthly => match month_after(start_year, start_month, period * interval) {
                    Some((year, month)) => Date::from_ymd(year, month, 1),
                    None => None,
                }
                .unwrap_or(last.add_days(1)),
                Frequency::Yearly => {
                    Date::from_ymd(start_year + period * interval, 1, 1).unwrap_or(last.add_days(1))
                }
            };
            if first > last || dates.len() >= count {
                break;
            }
            match self.frequency {
                Frequency::Daily => push(first, &mut dates),
                Frequency::Weekly => {
                    for weekday in self.sorted_weekdays() {
                        let offset = i32::try_from(weekday.index()).unwrap_or(0);
                        push(first.add_days(offset), &mut dates);
                    }
                }
                Frequency::Monthly => {
                    let (year, month, _) = first.ymd();
                    let day = match self.month_day.unwrap_or(MonthDay::Day(start_day)) {
                        MonthDay::Day(day) => Date::from_ymd(year, month, day),
                        MonthDay::Nth(n, weekday) => nth_weekday(year, month, n, weekday),
                    };
                    if let Some(day) = day {
                        push(day, &mut dates);
                    }
                }
                Frequency::Yearly => {
                    // 29 February: leap years only.
                    if let Some(day) = Date::from_ymd(first.ymd().0, start_month, start_day) {
                        push(day, &mut dates);
                    }
                }
            }
            period += 1;
        }
        dates
    }
}

/// The Monday of the ISO week of `date`.
fn monday_of(date: Date) -> Date {
    date.add_days(-i32::try_from(date.weekday().index()).unwrap_or(0))
}

/// The month `months` after `month` of `year`.
fn month_after(year: i32, month: u32, months: i32) -> Option<(i32, u32)> {
    let index = year
        .checked_mul(12)?
        .checked_add(i32::try_from(month).ok()? - 1)?
        .checked_add(months)?;
    Some((
        index.div_euclid(12),
        u32::try_from(index.rem_euclid(12)).ok()? + 1,
    ))
}

/// The `n`th `weekday` of the month (1 to 5), or its last (-1); `None` when
/// the month has no such day.
fn nth_weekday(year: i32, month: u32, n: i32, weekday: Weekday) -> Option<Date> {
    let index = |date: Date| i32::try_from(date.weekday().index()).unwrap_or(0);
    let target = i32::try_from(weekday.index()).ok()?;
    if n == -1 {
        let last = (28..=31).rev().find_map(|day| Date::from_ymd(year, month, day))?;
        return Some(last.add_days(-(index(last) - target).rem_euclid(7)));
    }
    let first = Date::from_ymd(year, month, 1)?;
    let date = first.add_days((target - index(first)).rem_euclid(7) + (n - 1) * 7);
    (date.ymd().1 == month).then_some(date)
}

/// An occurrence of a series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Occurrence {
    /// The day it takes place.
    pub date: Date,
    /// The rule's date it comes from: another day when it was moved off a
    /// non-working day.
    pub planned: Date,
}

/// The occurrences of `rule` up to `through`, in order, `limit` at most:
/// its dates less `exceptions`, each on a working day of `is_working`
/// according to `policy`. Two occurrences on one day make one, the first.
pub fn schedule(
    rule: &Rule,
    exceptions: &[Date],
    policy: NonWorkingDay,
    is_working: impl Fn(Date) -> bool,
    through: Date,
    limit: usize,
) -> Vec<Occurrence> {
    let mut occurrences: Vec<Occurrence> = rule
        .dates(through)
        .into_iter()
        .filter(|date| !exceptions.contains(date))
        .filter_map(|planned| {
            if is_working(planned) {
                return Some(Occurrence {
                    date: planned,
                    planned,
                });
            }
            let step = match policy {
                NonWorkingDay::Next => 1,
                NonWorkingDay::Previous => -1,
                NonWorkingDay::Skip => return None,
            };
            (1..=MAX_MOVE_DAYS)
                .map(|days| planned.add_days(days * step))
                .find(|date| is_working(*date))
                .map(|date| Occurrence { date, planned })
        })
        .collect();
    occurrences.sort_by_key(|o| (o.date, o.planned));
    occurrences.dedup_by_key(|o| o.date);
    occurrences.truncate(limit);
    occurrences
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i32, month: u32, day: u32) -> Date {
        Date::from_ymd(year, month, day).unwrap()
    }

    fn rule(frequency: Frequency, start: Date) -> Rule {
        Rule {
            frequency,
            interval: 1,
            weekdays: Vec::new(),
            month_day: None,
            start,
            end: End::Never,
        }
    }

    fn weekdays_only(date: Date) -> bool {
        date.weekday().index() < 5
    }

    fn far() -> Date {
        date(2036, 12, 31)
    }

    #[test]
    fn weekly_on_monday_and_thursday() {
        let weekly = Rule {
            weekdays: vec![Weekday::Thursday, Weekday::Monday],
            ..rule(Frequency::Weekly, date(2026, 11, 9))
        };
        assert_eq!(weekly.to_rrule(), "FREQ=WEEKLY;BYDAY=MO,TH");
        assert_eq!(
            weekly.dates(date(2026, 11, 26)),
            [
                date(2026, 11, 9),
                date(2026, 11, 12),
                date(2026, 11, 16),
                date(2026, 11, 19),
                date(2026, 11, 23),
                date(2026, 11, 26)
            ]
        );
    }

    #[test]
    fn weekly_starts_on_the_first_chosen_day_from_the_start_and_skips_weeks() {
        // Started on a Wednesday: that week's Monday is before the start.
        let every_other = Rule {
            interval: 2,
            weekdays: vec![Weekday::Monday, Weekday::Friday],
            ..rule(Frequency::Weekly, date(2026, 11, 11))
        };
        assert_eq!(every_other.to_rrule(), "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,FR");
        assert_eq!(
            every_other.dates(date(2026, 12, 7)),
            [
                date(2026, 11, 13),
                date(2026, 11, 23),
                date(2026, 11, 27),
                date(2026, 12, 7)
            ]
        );
        // No day chosen: the start's.
        assert_eq!(
            rule(Frequency::Weekly, date(2026, 11, 11)).dates(date(2026, 11, 25)),
            [date(2026, 11, 11), date(2026, 11, 18), date(2026, 11, 25)]
        );
    }

    #[test]
    fn daily_with_an_interval_and_a_count() {
        let daily = Rule {
            interval: 3,
            end: End::Count(4),
            ..rule(Frequency::Daily, date(2026, 12, 30))
        };
        assert_eq!(daily.to_rrule(), "FREQ=DAILY;INTERVAL=3;COUNT=4");
        assert_eq!(
            daily.dates(far()),
            [
                date(2026, 12, 30),
                date(2027, 1, 2),
                date(2027, 1, 5),
                date(2027, 1, 8)
            ]
        );
    }

    #[test]
    fn monthly_on_the_second_tuesday_and_on_the_last_friday() {
        let second_tuesday = Rule {
            month_day: Some(MonthDay::Nth(2, Weekday::Tuesday)),
            ..rule(Frequency::Monthly, date(2026, 11, 1))
        };
        assert_eq!(second_tuesday.to_rrule(), "FREQ=MONTHLY;BYDAY=2TU");
        assert_eq!(
            second_tuesday.dates(date(2027, 2, 28)),
            [
                date(2026, 11, 10),
                date(2026, 12, 8),
                date(2027, 1, 12),
                date(2027, 2, 9)
            ]
        );
        let last_friday = Rule {
            month_day: Some(MonthDay::Nth(-1, Weekday::Friday)),
            ..rule(Frequency::Monthly, date(2026, 11, 1))
        };
        assert_eq!(last_friday.to_rrule(), "FREQ=MONTHLY;BYDAY=-1FR");
        assert_eq!(
            last_friday.dates(date(2027, 1, 31)),
            [date(2026, 11, 27), date(2026, 12, 25), date(2027, 1, 29)]
        );
        // A 5th Monday only some months.
        let fifth = Rule {
            month_day: Some(MonthDay::Nth(5, Weekday::Monday)),
            ..rule(Frequency::Monthly, date(2026, 11, 1))
        };
        assert_eq!(
            fifth.dates(date(2027, 3, 31)),
            [date(2026, 11, 30), date(2027, 3, 29)]
        );
    }

    #[test]
    fn monthly_on_a_day_skips_the_months_without_it() {
        let on_the_31st = Rule {
            interval: 1,
            month_day: Some(MonthDay::Day(31)),
            ..rule(Frequency::Monthly, date(2026, 12, 31))
        };
        assert_eq!(on_the_31st.to_rrule(), "FREQ=MONTHLY;BYMONTHDAY=31");
        assert_eq!(
            on_the_31st.dates(date(2027, 5, 31)),
            [
                date(2026, 12, 31),
                date(2027, 1, 31),
                date(2027, 3, 31),
                date(2027, 5, 31)
            ]
        );
        // No day given: the start's, here every two months.
        let every_other = Rule {
            interval: 2,
            ..rule(Frequency::Monthly, date(2026, 11, 15))
        };
        assert_eq!(
            every_other.dates(date(2027, 4, 1)),
            [date(2026, 11, 15), date(2027, 1, 15), date(2027, 3, 15)]
        );
    }

    #[test]
    fn yearly_until_a_date_and_29_february_on_leap_years() {
        let yearly = Rule {
            end: End::Until(date(2029, 3, 1)),
            ..rule(Frequency::Yearly, date(2026, 3, 1))
        };
        assert_eq!(yearly.to_rrule(), "FREQ=YEARLY;UNTIL=20290301");
        assert_eq!(
            yearly.dates(far()),
            [
                date(2026, 3, 1),
                date(2027, 3, 1),
                date(2028, 3, 1),
                date(2029, 3, 1)
            ]
        );
        let leap = rule(Frequency::Yearly, date(2028, 2, 29));
        assert_eq!(
            leap.dates(date(2036, 12, 31)),
            [date(2028, 2, 29), date(2032, 2, 29), date(2036, 2, 29)]
        );
    }

    #[test]
    fn the_rrule_reads_back_and_refuses_anything_else() {
        let start = date(2026, 11, 9);
        for rrule in [
            "FREQ=WEEKLY;BYDAY=MO,TH",
            "FREQ=DAILY;INTERVAL=3;COUNT=4",
            "FREQ=MONTHLY;BYDAY=2TU",
            "FREQ=MONTHLY;BYDAY=-1FR;UNTIL=20271231",
            "FREQ=MONTHLY;INTERVAL=2;BYMONTHDAY=15",
            "FREQ=YEARLY",
        ] {
            let rule = Rule::parse(rrule, start).unwrap_or_else(|| panic!("{rrule}"));
            assert_eq!(rule.to_rrule(), rrule);
        }
        for rrule in [
            "",
            "FREQ=HOURLY",
            "FREQ=WEEKLY;BYDAY=XX",
            "FREQ=DAILY;BYDAY=MO",
            "FREQ=DAILY;COUNT=2;UNTIL=20271231",
            "FREQ=DAILY;UNTIL=2027-12-31",
            "FREQ=DAILY;INTERVAL=0",
            "FREQ=DAILY;UNTIL=20261101",
            "FREQ=MONTHLY;BYDAY=6MO",
            "FREQ=WEEKLY;WKST=SU",
        ] {
            assert_eq!(Rule::parse(rrule, start), None, "{rrule}");
        }
    }

    #[test]
    fn the_form_is_checked_field_by_field() {
        let start = date(2026, 11, 9);
        let codes = |rule: Rule| {
            rule.check()
                .err()
                .unwrap_or_default()
                .into_iter()
                .map(|e| (e.field, e.code))
                .collect::<Vec<_>>()
        };
        let bad = Rule {
            interval: 0,
            weekdays: vec![Weekday::Monday],
            month_day: Some(MonthDay::Day(3)),
            end: End::Until(date(2026, 11, 8)),
            ..rule(Frequency::Daily, start)
        };
        assert_eq!(
            codes(bad),
            [
                ("interval".into(), "out_of_range"),
                ("weekdays".into(), "not_allowed"),
                ("monthDay".into(), "not_allowed"),
                ("endsOn".into(), "before_start"),
            ]
        );
        assert_eq!(
            codes(rule(Frequency::Daily, date(9000, 1, 1))),
            [("startsOn".into(), "out_of_range")]
        );
        let monthly = |month_day| Rule {
            month_day: Some(month_day),
            ..rule(Frequency::Monthly, start)
        };
        assert_eq!(
            codes(monthly(MonthDay::Day(32))),
            [("monthDay".into(), "out_of_range")]
        );
        assert_eq!(
            codes(monthly(MonthDay::Nth(0, Weekday::Monday))),
            [("monthWeek".into(), "out_of_range")]
        );
        assert_eq!(
            codes(Rule {
                end: End::Count(MAX_COUNT + 1),
                interval: MAX_INTERVAL + 1,
                ..rule(Frequency::Daily, start)
            }),
            [
                ("interval".into(), "out_of_range"),
                ("count".into(), "out_of_range")
            ]
        );
        assert!(
            Rule {
                end: End::Until(start),
                ..rule(Frequency::Daily, start)
            }
            .check()
            .is_ok()
        );
    }

    #[test]
    fn the_window_is_a_week_to_a_year() {
        for days in [7, DEFAULT_WINDOW_DAYS, 365] {
            assert!(check_window(days, "w").is_ok(), "{days}");
        }
        for days in [6, 0, -1, 366] {
            assert_eq!(
                check_window(days, "w").unwrap_err()[0].code,
                "out_of_range",
                "{days}"
            );
        }
    }

    #[test]
    fn exceptions_remove_their_dates_and_count_still_counts_them() {
        let weekly = Rule {
            end: End::Count(10),
            ..rule(Frequency::Weekly, date(2026, 11, 9))
        };
        let all = schedule(&weekly, &[], NonWorkingDay::Next, |_| true, far(), 100);
        assert_eq!(all.len(), 10, "after 10 occurrences: exactly 10");
        let some = schedule(
            &weekly,
            &[date(2026, 11, 16)],
            NonWorkingDay::Next,
            |_| true,
            far(),
            100,
        );
        assert_eq!(some.len(), 9);
        assert!(some.iter().all(|o| o.date != date(2026, 11, 16)));
    }

    #[test]
    fn a_holiday_moves_to_the_next_or_previous_working_day_or_drops() {
        // Fridays; 25 December 2026 is a Friday, closed.
        let fridays = rule(Frequency::Weekly, date(2026, 12, 18));
        let open = |d: Date| weekdays_only(d) && d != date(2026, 12, 25);
        let through = date(2027, 1, 1);
        assert_eq!(
            schedule(&fridays, &[], NonWorkingDay::Next, open, through, 10),
            [
                Occurrence {
                    date: date(2026, 12, 18),
                    planned: date(2026, 12, 18)
                },
                Occurrence {
                    date: date(2026, 12, 28),
                    planned: date(2026, 12, 25)
                },
                Occurrence {
                    date: date(2027, 1, 1),
                    planned: date(2027, 1, 1)
                },
            ]
        );
        assert_eq!(
            schedule(&fridays, &[], NonWorkingDay::Previous, open, through, 10)[1],
            Occurrence {
                date: date(2026, 12, 24),
                planned: date(2026, 12, 25)
            }
        );
        assert_eq!(
            schedule(&fridays, &[], NonWorkingDay::Skip, open, through, 10)
                .iter()
                .map(|o| o.date)
                .collect::<Vec<_>>(),
            [date(2026, 12, 18), date(2027, 1, 1)]
        );
    }

    #[test]
    fn part_time_days_off_move_and_two_moved_onto_one_day_make_one() {
        // A part-timer off on Wednesdays; daily series.
        let daily = rule(Frequency::Daily, date(2026, 11, 9));
        let part_time = |d: Date| weekdays_only(d) && d.weekday() != Weekday::Wednesday;
        let dates: Vec<Date> = schedule(
            &daily,
            &[],
            NonWorkingDay::Next,
            part_time,
            date(2026, 11, 15),
            20,
        )
        .iter()
        .map(|o| o.date)
        .collect();
        // Wednesday onto Thursday, the weekend onto Monday, each once.
        assert_eq!(
            dates,
            [
                date(2026, 11, 9),
                date(2026, 11, 10),
                date(2026, 11, 12),
                date(2026, 11, 13),
                date(2026, 11, 16)
            ]
        );
    }

    #[test]
    fn an_occurrence_with_no_working_day_near_is_dropped_and_the_limit_holds() {
        let daily = rule(Frequency::Daily, date(2026, 11, 9));
        assert!(
            schedule(
                &daily,
                &[],
                NonWorkingDay::Next,
                |_| false,
                date(2026, 12, 31),
                10
            )
            .is_empty()
        );
        assert_eq!(
            schedule(&daily, &[], NonWorkingDay::Next, |_| true, far(), 7).len(),
            7
        );
    }

    #[test]
    fn daylight_saving_changes_keep_the_local_dates() {
        // Europe/Paris changes on 29 March and 25 October 2026, New York on
        // 8 March and 1 November: a series of local dates never shifts.
        let mondays = rule(Frequency::Weekly, date(2026, 3, 23));
        let dates = mondays.dates(date(2026, 11, 2));
        assert!(dates.iter().all(|d| d.weekday() == Weekday::Monday));
        assert!(
            dates.contains(&date(2026, 3, 30))
                && dates.contains(&date(2026, 10, 26))
                && dates.contains(&date(2026, 11, 2))
        );
        assert_eq!(dates.len(), 33);
    }

    /// A small deterministic generator (xorshift).
    struct Random(u64);

    impl Random {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, n: u64) -> u32 {
            u32::try_from(self.next() % n).unwrap()
        }
    }

    #[test]
    fn property_occurrences_are_ordered_unique_and_within_the_series() {
        let mut random = Random(0x2545_F491_4F6C_DD1D);
        for round in 0..400 {
            let start = date(2026, 1, 1).add_days(i32::try_from(random.below(700)).unwrap());
            let frequency = [
                Frequency::Daily,
                Frequency::Weekly,
                Frequency::Monthly,
                Frequency::Yearly,
            ][random.below(4) as usize];
            let mut rule = Rule {
                interval: 1 + random.below(4),
                ..rule(frequency, start)
            };
            if frequency == Frequency::Weekly {
                rule.weekdays = Weekday::ALL
                    .into_iter()
                    .filter(|_| random.below(2) == 0)
                    .collect();
            }
            if frequency == Frequency::Monthly {
                rule.month_day = Some(if random.below(2) == 0 {
                    MonthDay::Day(1 + random.below(31))
                } else {
                    let n = [-1, 1, 2, 3, 4, 5][random.below(6) as usize];
                    MonthDay::Nth(n, Weekday::ALL[random.below(7) as usize])
                });
            }
            rule.end = match random.below(3) {
                0 => End::Never,
                1 => End::Count(1 + random.below(40)),
                _ => End::Until(start.add_days(i32::try_from(random.below(900)).unwrap())),
            };
            let policy =
                [NonWorkingDay::Next, NonWorkingDay::Previous, NonWorkingDay::Skip][random.below(3) as usize];
            let closed = date(2026, 1, 1).add_days(i32::try_from(random.below(900)).unwrap());
            let open = |d: Date| weekdays_only(d) && d != closed;
            let case = format!("round {round}: {} from {start}, {policy:?}", rule.to_rrule());
            assert_eq!(
                Rule::parse(&rule.to_rrule(), start).as_ref(),
                Some(&rule),
                "{case}"
            );

            let through = start.add_days(1200);
            let dates = rule.dates(through);
            assert!(
                dates.windows(2).all(|w| w[0] < w[1]),
                "{case}: rule dates ordered"
            );
            assert!(dates.iter().all(|d| *d >= start && *d <= through), "{case}");
            if let End::Until(until) = rule.end {
                assert!(dates.iter().all(|d| *d <= until), "{case}");
            }
            if let End::Count(count) = rule.end {
                assert!(dates.len() <= count as usize, "{case}");
            }
            if frequency == Frequency::Weekly {
                let days = rule.sorted_weekdays();
                assert!(dates.iter().all(|d| days.contains(&d.weekday())), "{case}");
            }

            let occurrences = schedule(&rule, &[], policy, open, through, 1000);
            assert!(
                occurrences.windows(2).all(|w| w[0].date < w[1].date),
                "{case}: ordered, unique"
            );
            assert!(
                occurrences.iter().all(|o| open(o.date)),
                "{case}: on working days"
            );
            assert!(
                occurrences.iter().all(|o| dates.contains(&o.planned)),
                "{case}: from the rule"
            );
            assert!(occurrences.len() <= dates.len(), "{case}");
        }
    }
}
