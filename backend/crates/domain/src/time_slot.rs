//! Fixed time slots of recurring series (specification §9, L11-US06).
//!
//! A series may take place at a fixed time: weekly, one slot per day of
//! the week it repeats on (Monday 9:00–12:00, Thursday 14:00–18:00);
//! daily, monthly or yearly, one slot for every occurrence. Without one,
//! an occurrence is a duration within its day, counted by the daily load
//! only.
//!
//! - A slot is local to the series' time zone, within one day: from its
//!   start to its end, excluded ([`Slot`]). Its length is the occurrence's
//!   load that day.
//! - An occurrence takes the slot of the rule's date it comes from
//!   ([`slot_of`]): moved off a non-working day, it keeps its time.
//! - Booked, a slot is an interval of instants ([`Period`]) for each
//!   resource; two that overlap for one resource are a conflict
//!   ([`Period::overlaps`]). The database refuses them too (exclusion
//!   constraint on `time_slot`).
//! - A local time becomes an instant with the time zone's UTC offsets
//!   ([`instant`]), as RFC 5545 reads a local time: one skipped by a
//!   daylight saving change (2:30 when clocks jump from 2:00 to 3:00) is
//!   moved forward by the gap (3:30); one that happens twice (2:30 when
//!   clocks go back from 3:00 to 2:00) is the first of the two. The domain
//!   has no time zone database: the offsets come from the caller (the
//!   infrastructure asks PostgreSQL, [`Offsets`]).

use crate::dates::{Date, Weekday};
use crate::recurrence::{Frequency, Rule};
use crate::validation::{FieldError, Violations};

/// Minutes in a day.
pub const DAY_MINUTES: u32 = 1440;
/// How far from a local time its offsets are probed, in seconds: a day,
/// more than any daylight saving change and never across two of them.
pub const PROBE_SECONDS: i64 = 86_400;

/// A time of day as `HH:MM` (00:00 to 23:59), in minutes from midnight.
pub fn parse_time(text: &str) -> Option<u32> {
    let (hours, minutes) = text.split_once(':')?;
    if hours.is_empty() || hours.len() > 2 || minutes.len() != 2 {
        return None;
    }
    if !hours.bytes().chain(minutes.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (hours, minutes): (u32, u32) = (hours.parse().ok()?, minutes.parse().ok()?);
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

/// `minutes` from midnight as `HH:MM`.
pub fn format_time(minutes: u32) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// A time slot within a day, local: from `start` to `end` excluded, in
/// minutes from midnight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Slot {
    pub start: u32,
    pub end: u32,
}

impl Slot {
    /// Its length in minutes: the occurrence's load that day.
    pub const fn minutes(self) -> u32 {
        self.end.saturating_sub(self.start)
    }
}

/// The slot of a series on a day of the week (weekly series), or on every
/// occurrence (`weekday` absent).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DaySlot {
    pub weekday: Option<Weekday>,
    pub slot: Slot,
}

/// The days of the week a weekly `rule` repeats on: the start's day when
/// none is given.
pub fn weekdays_of(rule: &Rule) -> Vec<Weekday> {
    if rule.weekdays.is_empty() {
        vec![rule.start.weekday()]
    } else {
        rule.weekdays.clone()
    }
}

/// The problems of `slots` as the fixed time of a series following `rule`,
/// on the form's field `fixedTime` (`fixedTime[i].end` for a slot): weekly,
/// one slot per day the series repeats on, each with its day; otherwise
/// one slot without a day. A slot ends after it starts.
pub fn check(rule: &Rule, slots: &[DaySlot]) -> Result<(), Vec<FieldError>> {
    let mut violations = Violations::new();
    if slots.is_empty() {
        violations.add("fixedTime", "required");
        return violations.into_result();
    }
    for (index, day) in slots.iter().enumerate() {
        if day.slot.end <= day.slot.start || day.slot.end >= DAY_MINUTES {
            violations.add(format!("fixedTime[{index}].end"), "before_start");
        }
    }
    if rule.frequency == Frequency::Weekly {
        let days = weekdays_of(rule);
        let mut given: Vec<Weekday> = Vec::new();
        for day in slots {
            match day.weekday {
                Some(weekday) if days.contains(&weekday) && !given.contains(&weekday) => given.push(weekday),
                _ => {
                    violations.add("fixedTime", "not_allowed");
                    return violations.into_result();
                }
            }
        }
        if given.len() != days.len() {
            violations.add("fixedTime", "required");
        }
    } else if slots.len() != 1 || slots.iter().any(|d| d.weekday.is_some()) {
        violations.add("fixedTime", "not_allowed");
    }
    violations.into_result()
}

/// The slot of the occurrence coming from the rule's date `planned`: that
/// of its day of the week, or the one for every occurrence.
pub fn slot_of(slots: &[DaySlot], planned: Date) -> Option<Slot> {
    let weekday = planned.weekday();
    slots
        .iter()
        .find(|d| d.weekday == Some(weekday))
        .or_else(|| slots.iter().find(|d| d.weekday.is_none()))
        .map(|d| d.slot)
}

/// Seconds from 1970-01-01 00:00 to `date` at `minutes` from midnight, as
/// if the local time were UTC: what [`instant`] converts.
pub fn local_seconds(date: Date, minutes: u32) -> i64 {
    let epoch = Date::from_ymd(1970, 1, 1).unwrap_or(date);
    i64::from(date.days_since(epoch)) * 86_400 + i64::from(minutes) * 60
}

/// The UTC offsets (seconds east of UTC) of a time zone around a local
/// time `local` ([`local_seconds`]):
/// - `before` at the instant `local - PROBE_SECONDS`, `after` at
///   `local + PROBE_SECONDS` (both read as UTC instants): the offsets on
///   either side of a change, if any;
/// - `at_before` at the instant `local - before`, `at_after` at
///   `local - after`: whether reading `local` with each gives back that
///   offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offsets {
    pub before: i32,
    pub after: i32,
    pub at_before: i32,
    pub at_after: i32,
}

/// The instants (seconds since the epoch) a time zone's [`Offsets`] are
/// read at for `local`: those of `before` and `after`.
pub const fn probes(local: i64) -> [i64; 2] {
    [local - PROBE_SECONDS, local + PROBE_SECONDS]
}

/// The instant (seconds since the epoch) of the local time `local`
/// ([`local_seconds`]) with the time zone's `offsets` around it: the only
/// one when the local time happens once; the first when it happens twice
/// (clocks went back); moved forward by the gap when it never happens
/// (clocks jumped forward), as RFC 5545 reads it.
pub fn instant(local: i64, offsets: Offsets) -> i64 {
    let earlier_offset = local - i64::from(offsets.before);
    let later_offset = local - i64::from(offsets.after);
    let with_before = offsets.at_before == offsets.before;
    let with_after = offsets.at_after == offsets.after;
    match (with_before, with_after) {
        (true, true) => earlier_offset.min(later_offset),
        (false, true) => later_offset,
        // Read with the offset before the gap: as far past the change as
        // the time was meant after it.
        (_, false) => earlier_offset,
    }
}

/// [`instant`] with a time zone given as its offset at each instant.
pub fn instant_in(local: i64, offset_at: impl Fn(i64) -> i32) -> i64 {
    let [before_at, after_at] = probes(local);
    let (before, after) = (offset_at(before_at), offset_at(after_at));
    instant(
        local,
        Offsets {
            before,
            after,
            at_before: offset_at(local - i64::from(before)),
            at_after: offset_at(local - i64::from(after)),
        },
    )
}

/// An interval of instants, seconds since the epoch: from `start` to `end`
/// excluded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Period {
    pub start: i64,
    pub end: i64,
}

impl Period {
    /// Whether the two share an instant (one ending as the other starts
    /// does not).
    pub const fn overlaps(self, other: Self) -> bool {
        self.start < other.end && other.start < self.end
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recurrence::End;

    fn day(y: i32, m: u32, d: u32) -> Date {
        Date::from_ymd(y, m, d).unwrap_or_else(|| panic!("{y}-{m}-{d}"))
    }

    fn slot(start: &str, end: &str) -> Slot {
        Slot {
            start: parse_time(start).unwrap_or_else(|| panic!("{start}")),
            end: parse_time(end).unwrap_or_else(|| panic!("{end}")),
        }
    }

    fn weekly(days: &[Weekday]) -> Rule {
        Rule {
            frequency: Frequency::Weekly,
            interval: 1,
            weekdays: days.to_vec(),
            month_day: None,
            // A Monday.
            start: day(2026, 11, 9),
            end: End::Never,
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

    /// The last Sunday of `month` in `year`.
    fn last_sunday(year: i32, month: u32) -> Date {
        let mut date = day(year, month, 1).add_days(40);
        date = day(date.ymd().0, date.ymd().1, 1).add_days(-1);
        while date.weekday() != Weekday::Sunday {
            date = date.add_days(-1);
        }
        date
    }

    /// The `n`th Sunday of `month` in `year`.
    fn nth_sunday(year: i32, month: u32, n: i32) -> Date {
        let mut date = day(year, month, 1);
        while date.weekday() != Weekday::Sunday {
            date = date.add_days(1);
        }
        date.add_days((n - 1) * 7)
    }

    /// Europe/Paris: UTC+1, UTC+2 from the last Sunday of March 1:00 UTC to
    /// the last Sunday of October 1:00 UTC.
    fn paris(utc: i64) -> i32 {
        let year = 1970 + i32::try_from(utc.div_euclid(86_400 * 365)).unwrap_or(0);
        let year = (year - 1..=year + 1)
            .rev()
            .find(|y| local_seconds(day(*y, 1, 1), 0) <= utc)
            .unwrap_or(year);
        let summer = local_seconds(last_sunday(year, 3), 60);
        let winter = local_seconds(last_sunday(year, 10), 60);
        if (summer..winter).contains(&utc) {
            7200
        } else {
            3600
        }
    }

    /// America/New_York: UTC-5, UTC-4 from the second Sunday of March 2:00
    /// local (7:00 UTC) to the first Sunday of November 2:00 local (6:00
    /// UTC).
    fn new_york(utc: i64) -> i32 {
        let year = 1970 + i32::try_from(utc.div_euclid(86_400 * 365)).unwrap_or(0);
        let year = (year - 1..=year + 1)
            .rev()
            .find(|y| local_seconds(day(*y, 1, 1), 0) <= utc)
            .unwrap_or(year);
        let summer = local_seconds(nth_sunday(year, 3, 2), 7 * 60);
        let winter = local_seconds(nth_sunday(year, 11, 1), 6 * 60);
        if (summer..winter).contains(&utc) {
            -4 * 3600
        } else {
            -5 * 3600
        }
    }

    /// The UTC time of day of an instant, as `HH:MM`, and its date.
    fn utc(instant: i64) -> (Date, String) {
        let days = i32::try_from(instant.div_euclid(86_400)).unwrap_or(0);
        let minutes = u32::try_from(instant.rem_euclid(86_400) / 60).unwrap_or(0);
        (day(1970, 1, 1).add_days(days), format_time(minutes))
    }

    #[test]
    fn times_of_day_read_and_write_as_hours_and_minutes() {
        assert_eq!(parse_time("09:00"), Some(540));
        assert_eq!(parse_time("9:30"), Some(570));
        assert_eq!(parse_time("23:59"), Some(1439));
        assert_eq!(parse_time("00:00"), Some(0));
        for wrong in [
            "24:00", "12:60", "12", "12:5", "ab:cd", "-1:00", "", "123:00", "12:00:00",
        ] {
            assert_eq!(parse_time(wrong), None, "{wrong}");
        }
        assert_eq!(format_time(540), "09:00");
        assert_eq!(format_time(1439), "23:59");
        assert_eq!(slot("09:00", "12:00").minutes(), 180);
        assert_eq!(slot("14:00", "18:00").minutes(), 240);
    }

    #[test]
    fn a_weekly_series_takes_one_slot_per_day_it_repeats_on() {
        let rule = weekly(&[Weekday::Monday, Weekday::Thursday]);
        let monday = DaySlot {
            weekday: Some(Weekday::Monday),
            slot: slot("09:00", "12:00"),
        };
        let thursday = DaySlot {
            weekday: Some(Weekday::Thursday),
            slot: slot("14:00", "18:00"),
        };
        assert!(check(&rule, &[monday, thursday]).is_ok());
        // A day missing, given twice, not one of the series', or no day.
        assert_eq!(
            codes(check(&rule, &[monday])),
            [("fixedTime".to_owned(), "required")]
        );
        assert_eq!(
            codes(check(&rule, &[monday, monday])),
            [("fixedTime".to_owned(), "not_allowed")]
        );
        let friday = DaySlot {
            weekday: Some(Weekday::Friday),
            ..thursday
        };
        assert_eq!(
            codes(check(&rule, &[monday, friday])),
            [("fixedTime".to_owned(), "not_allowed")]
        );
        let any = DaySlot {
            weekday: None,
            ..thursday
        };
        assert_eq!(
            codes(check(&rule, &[monday, any])),
            [("fixedTime".to_owned(), "not_allowed")]
        );
        assert_eq!(codes(check(&rule, &[])), [("fixedTime".to_owned(), "required")]);
        // Without days, the start's: a Monday.
        assert!(check(&weekly(&[]), &[monday]).is_ok());
    }

    #[test]
    fn other_series_take_one_slot_for_every_occurrence() {
        let rule = Rule {
            frequency: Frequency::Daily,
            weekdays: Vec::new(),
            ..weekly(&[])
        };
        let any = DaySlot {
            weekday: None,
            slot: slot("08:00", "08:30"),
        };
        assert!(check(&rule, &[any]).is_ok());
        assert_eq!(
            codes(check(&rule, &[any, any])),
            [("fixedTime".to_owned(), "not_allowed")]
        );
        let monday = DaySlot {
            weekday: Some(Weekday::Monday),
            ..any
        };
        assert_eq!(
            codes(check(&rule, &[monday])),
            [("fixedTime".to_owned(), "not_allowed")]
        );
    }

    #[test]
    fn a_slot_ends_after_it_starts() {
        let rule = weekly(&[Weekday::Monday]);
        let backwards = DaySlot {
            weekday: Some(Weekday::Monday),
            slot: slot("12:00", "09:00"),
        };
        assert_eq!(
            codes(check(&rule, &[backwards])),
            [("fixedTime[0].end".to_owned(), "before_start")]
        );
        let empty = DaySlot {
            slot: slot("09:00", "09:00"),
            ..backwards
        };
        assert_eq!(
            codes(check(&rule, &[empty])),
            [("fixedTime[0].end".to_owned(), "before_start")]
        );
    }

    #[test]
    fn an_occurrence_takes_the_slot_of_its_rule_date() {
        let slots = [
            DaySlot {
                weekday: Some(Weekday::Monday),
                slot: slot("09:00", "12:00"),
            },
            DaySlot {
                weekday: Some(Weekday::Thursday),
                slot: slot("14:00", "18:00"),
            },
        ];
        assert_eq!(slot_of(&slots, day(2026, 11, 9)), Some(slot("09:00", "12:00")));
        assert_eq!(slot_of(&slots, day(2026, 11, 19)), Some(slot("14:00", "18:00")));
        assert_eq!(slot_of(&slots, day(2026, 11, 10)), None);
        let every = [DaySlot {
            weekday: None,
            slot: slot("08:00", "08:30"),
        }];
        assert_eq!(slot_of(&every, day(2026, 11, 10)), Some(slot("08:00", "08:30")));
        assert_eq!(slot_of(&[], day(2026, 11, 10)), None);
    }

    #[test]
    fn a_local_time_becomes_an_instant_with_the_zone_offset() {
        // Winter and summer in Paris: 9:00 is 8:00 UTC, then 7:00 UTC.
        let winter = instant_in(local_seconds(day(2026, 11, 9), 540), paris);
        assert_eq!(utc(winter), (day(2026, 11, 9), "08:00".to_owned()));
        let summer = instant_in(local_seconds(day(2027, 6, 7), 540), paris);
        assert_eq!(utc(summer), (day(2027, 6, 7), "07:00".to_owned()));
        // West of UTC, the instant is later.
        let east_coast = instant_in(local_seconds(day(2026, 11, 9), 540), new_york);
        assert_eq!(utc(east_coast), (day(2026, 11, 9), "14:00".to_owned()));
    }

    #[test]
    fn slots_keep_their_local_time_across_daylight_saving_changes() {
        // The Monday 9:00–12:00 slot before and after the change of
        // 28 March 2027 in Paris: 3 h each time, one hour earlier in UTC.
        let before = (
            instant_in(local_seconds(day(2027, 3, 22), 540), paris),
            instant_in(local_seconds(day(2027, 3, 22), 720), paris),
        );
        let after = (
            instant_in(local_seconds(day(2027, 3, 29), 540), paris),
            instant_in(local_seconds(day(2027, 3, 29), 720), paris),
        );
        assert_eq!(before.1 - before.0, 3 * 3600);
        assert_eq!(after.1 - after.0, 3 * 3600);
        assert_eq!(utc(before.0).1, "08:00");
        assert_eq!(utc(after.0).1, "07:00");
    }

    #[test]
    fn a_time_skipped_by_a_change_moves_forward_by_the_gap() {
        // 28 March 2027, Paris: clocks jump from 2:00 to 3:00; 2:30 does
        // not exist and is read as 3:30 (1:30 UTC).
        let date = last_sunday(2027, 3);
        assert_eq!(date, day(2027, 3, 28));
        let skipped = instant_in(local_seconds(date, 150), paris);
        assert_eq!(utc(skipped), (date, "01:30".to_owned()));
        assert_eq!(skipped, instant_in(local_seconds(date, 210), paris));
        // A 2:00–4:00 slot that night lasts one hour.
        let (start, end) = (
            instant_in(local_seconds(date, 120), paris),
            instant_in(local_seconds(date, 240), paris),
        );
        assert_eq!(end - start, 3600);
        // New York, 14 March 2027: 2:30 is read as 3:30 EDT (7:30 UTC).
        let date = nth_sunday(2027, 3, 2);
        assert_eq!(date, day(2027, 3, 14));
        let skipped = instant_in(local_seconds(date, 150), new_york);
        assert_eq!(utc(skipped), (date, "07:30".to_owned()));
    }

    #[test]
    fn a_time_happening_twice_is_the_first_one() {
        // 31 October 2027, Paris: clocks go back from 3:00 to 2:00; 2:30
        // happens twice, first in summer time (0:30 UTC).
        let date = last_sunday(2027, 10);
        assert_eq!(date, day(2027, 10, 31));
        let twice = instant_in(local_seconds(date, 150), paris);
        assert_eq!(utc(twice), (date, "00:30".to_owned()));
        // A 1:00–4:00 slot that night lasts four hours.
        let (start, end) = (
            instant_in(local_seconds(date, 60), paris),
            instant_in(local_seconds(date, 240), paris),
        );
        assert_eq!(end - start, 4 * 3600);
        // New York, 7 November 2027: 1:30 is first EDT (5:30 UTC).
        let date = nth_sunday(2027, 11, 1);
        assert_eq!(date, day(2027, 11, 7));
        let twice = instant_in(local_seconds(date, 90), new_york);
        assert_eq!(utc(twice), (date, "05:30".to_owned()));
    }

    #[test]
    fn the_offsets_decide_alone() {
        // No change: the one offset.
        let plain = Offsets {
            before: 3600,
            after: 3600,
            at_before: 3600,
            at_after: 3600,
        };
        assert_eq!(instant(10_000, plain), 10_000 - 3600);
        // Both readings hold (clocks went back): the earlier instant.
        let twice = Offsets {
            before: 7200,
            after: 3600,
            at_before: 7200,
            at_after: 3600,
        };
        assert_eq!(instant(10_000, twice), 10_000 - 7200);
        // Only the later offset holds: after the change.
        let later = Offsets {
            before: 3600,
            after: 7200,
            at_before: 7200,
            at_after: 7200,
        };
        assert_eq!(instant(10_000, later), 10_000 - 7200);
        // Neither (a gap): read with the offset before it.
        let gap = Offsets {
            before: 3600,
            after: 7200,
            at_before: 7200,
            at_after: 3600,
        };
        assert_eq!(instant(10_000, gap), 10_000 - 3600);
        assert_eq!(probes(10_000), [10_000 - 86_400, 10_000 + 86_400]);
    }

    #[test]
    fn periods_overlap_when_they_share_an_instant() {
        let morning = Period { start: 0, end: 100 };
        assert!(morning.overlaps(Period { start: 50, end: 150 }));
        assert!(morning.overlaps(Period { start: 10, end: 20 }));
        assert!(Period { start: 10, end: 20 }.overlaps(morning));
        // Back to back: no overlap.
        assert!(!morning.overlaps(Period { start: 100, end: 200 }));
        assert!(!Period { start: 100, end: 200 }.overlaps(morning));
    }
}
