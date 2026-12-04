//! Future load of recurring series (specification §9, L11-US03).
//!
//! Occurrences become tickets ahead of time over the tenant's window
//! (L11-US02); the load of those not created yet is computed from the
//! series, so that the heatmap and the overload check see long-running
//! duties beyond the window.
//!
//! - The series' [`horizon`]: a bounded series up to its end, an endless
//!   one 12 months on; [`MAX_HORIZON_DAYS`] at most either way. The load
//!   is kept and the capacity checked over it.
//! - Each occurrence not yet a ticket ([`pending`]) loads each resource of
//!   the series as its assignment will: the whole duration on its day
//!   ([`occurrence_load`]), nothing on a day the resource does not work.
//!   An occurrence already a ticket is never counted twice: its
//!   assignments carry its load.
//! - Saving a series checks those loads against the capacity left
//!   ([`conflicts`]), as an assignment's write is (`crate::overload`).

use std::collections::HashMap;

use crate::assignments::{Mode, Segment, assignment_load};
use crate::calendars::{Day, ResourceCalendar};
use crate::dates::Date;
use crate::overload::{self, Overload, Policy};
use crate::recurrence::{End, MAX_MOVE_DAYS, Occurrence, Rule};

/// How long an endless series is counted ahead, in months.
pub const HORIZON_MONTHS: u32 = 12;
/// The farthest a series is counted ahead, in days (about 10 years): a
/// series ending after so many occurrences, or on a far date, stops there.
pub const MAX_HORIZON_DAYS: i32 = 3660;

/// The same day `months` later; the last day of the month when it has no
/// such day (29 February a year on: 28 February).
pub fn months_after(date: Date, months: u32) -> Date {
    let (year, month, day) = date.ymd();
    let index = i64::from(year) * 12 + i64::from(month - 1) + i64::from(months);
    let (year, month) = (
        i32::try_from(index.div_euclid(12)).unwrap_or(year),
        u32::try_from(index.rem_euclid(12)).unwrap_or(0) + 1,
    );
    (1..=day)
        .rev()
        .find_map(|day| Date::from_ymd(year, month, day))
        .unwrap_or(date)
}

/// The last day the load of a series following `rule` is counted from
/// `from` on (the later of its start and today): an endless series the day
/// before the same day 12 months later; a bounded one the last day an
/// occurrence may take, moved off a non-working day included; never more
/// than [`MAX_HORIZON_DAYS`] after `from`.
pub fn horizon(rule: &Rule, from: Date) -> Date {
    let from = from.max(rule.start);
    let cap = from.add_days(MAX_HORIZON_DAYS);
    match rule.end {
        End::Never => months_after(from, HORIZON_MONTHS).add_days(-1),
        End::Until(until) => until.add_days(MAX_MOVE_DAYS).min(cap),
        End::Count(_) => cap,
    }
}

/// The occurrences counted from `from` to `through` included that are not
/// tickets yet: `materialized` holds the rule's dates
/// (`Occurrence::planned`) of those that are.
pub fn pending(
    occurrences: &[Occurrence],
    from: Date,
    through: Date,
    materialized: &[Date],
) -> Vec<Occurrence> {
    occurrences
        .iter()
        .filter(|o| o.date >= from && o.date <= through)
        .filter(|o| !materialized.contains(&o.planned))
        .copied()
        .collect()
}

/// The load `occurrences` put on a resource of `calendar`, by day: the
/// whole `minutes` on the day of each, as its assignment (hours per day on
/// that day) will; nothing on a day the resource does not work.
pub fn occurrence_load(
    occurrences: &[Occurrence],
    minutes: u32,
    calendar: &ResourceCalendar<'_>,
) -> Vec<(Date, u32)> {
    occurrence_load_by(occurrences, |_| minutes, calendar)
}

/// [`occurrence_load`] with the minutes of each occurrence: those of its
/// fixed time slot (L11-US06, `crate::time_slot`).
pub fn occurrence_load_by(
    occurrences: &[Occurrence],
    minutes_of: impl Fn(&Occurrence) -> u32,
    calendar: &ResourceCalendar<'_>,
) -> Vec<(Date, u32)> {
    let segments: Vec<Segment> = occurrences
        .iter()
        .map(|o| (o, minutes_of(o)))
        .filter(|(_, minutes)| *minutes > 0)
        .map(|(o, minutes)| Segment {
            start: o.date,
            end: o.date,
            mode: Mode::HoursPerDay,
            value: minutes,
        })
        .collect();
    if segments.is_empty() {
        return Vec::new();
    }
    assignment_load(&segments, calendar)
}

/// The days `load` (a series' load on a resource) takes over the limit of
/// `policy`, given the resource's `days` with their capacity and the load
/// of its `existing` work, by date: what saving the series overloads.
pub fn conflicts(
    days: &[Day],
    existing: &HashMap<Date, u32>,
    load: &[(Date, u32)],
    policy: &Policy,
) -> Vec<Overload> {
    let after: HashMap<Date, u32> = load.iter().copied().collect();
    let days: Vec<Day> = days
        .iter()
        .filter(|d| after.contains_key(&d.date))
        .cloned()
        .collect();
    overload::overloads(
        &overload::day_loads(&days, existing, &HashMap::new(), &after),
        policy,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::absences::{Absence, AbsenceKind};
    use crate::calendars::{Level, Source};
    use crate::capacity::{Period, WeekMinutes};
    use crate::holidays::HolidaySet;
    use crate::recurrence::{Frequency, NonWorkingDay, schedule};
    use crate::tenant::OverloadMode;

    fn date(text: &str) -> Date {
        Date::parse(text).unwrap_or_else(|| panic!("{text}"))
    }

    const FULL: WeekMinutes = WeekMinutes([420, 420, 420, 420, 420, 0, 0]);
    const FRANCE: [(Source, Level<'static>); 1] = [(
        Source::Tenant,
        Level {
            exceptions: &[],
            holidays: Some(HolidaySet::France),
        },
    )];

    fn calendar<'a>(periods: &'a [Period], absences: &'a [Absence]) -> ResourceCalendar<'a> {
        ResourceCalendar {
            levels: &FRANCE,
            periods,
            default: FULL,
            absences,
        }
    }

    fn weekly(start: &str, weekdays: &[usize], end: End) -> Rule {
        Rule {
            frequency: Frequency::Weekly,
            interval: 1,
            weekdays: weekdays
                .iter()
                .filter_map(|i| crate::dates::Weekday::ALL.get(*i).copied())
                .collect(),
            month_day: None,
            start: date(start),
            end,
        }
    }

    fn occurrences(rule: &Rule, calendar: &ResourceCalendar<'_>, through: Date) -> Vec<Occurrence> {
        schedule(
            rule,
            &[],
            NonWorkingDay::Next,
            |d| calendar.day(d).scheduled > 0,
            through,
            usize::MAX,
        )
    }

    fn policy() -> Policy {
        Policy {
            tolerance_percent: 0,
            mode: OverloadMode::Blocking,
            count_provisional: true,
        }
    }

    #[test]
    fn months_after_keeps_the_day_or_takes_the_last_of_the_month() {
        assert_eq!(months_after(date("2026-12-03"), 12), date("2027-12-03"));
        assert_eq!(months_after(date("2026-11-30"), 3), date("2027-02-28"));
        assert_eq!(months_after(date("2028-02-29"), 12), date("2029-02-28"));
        assert_eq!(months_after(date("2026-01-31"), 1), date("2026-02-28"));
        assert_eq!(months_after(date("2026-10-15"), 0), date("2026-10-15"));
    }

    #[test]
    fn an_endless_series_is_counted_12_months_from_its_start_or_today() {
        let rule = weekly("2026-12-07", &[0], End::Never);
        // Not started yet: from its start.
        assert_eq!(horizon(&rule, date("2026-12-03")), date("2027-12-06"));
        // Started: from today, the horizon rolls on.
        assert_eq!(horizon(&rule, date("2027-03-10")), date("2028-03-09"));
    }

    #[test]
    fn a_bounded_series_is_counted_to_its_end_and_never_past_ten_years() {
        let until = weekly("2026-12-07", &[0], End::Until(date("2028-06-30")));
        // Beyond 12 months: its end, an occurrence moved off it included.
        assert_eq!(horizon(&until, date("2026-12-03")), date("2028-07-31"));
        let far = weekly("2026-12-07", &[0], End::Until(date("2060-01-01")));
        assert_eq!(
            horizon(&far, date("2026-12-03")),
            date("2026-12-07").add_days(MAX_HORIZON_DAYS)
        );
        // After N occurrences: its dates stop by themselves.
        let count = weekly("2026-12-07", &[0], End::Count(10));
        assert_eq!(
            horizon(&count, date("2026-12-03")),
            date("2026-12-07").add_days(MAX_HORIZON_DAYS)
        );
        let cal = calendar(&[], &[]);
        let all = occurrences(&count, &cal, horizon(&count, date("2026-12-03")));
        assert_eq!(all.len(), 10);
    }

    #[test]
    fn the_window_boundary_never_counts_an_occurrence_twice() {
        // Weekly on Monday from 7 December 2026; the tickets exist up to
        // the window's end, 1 March 2027 included.
        let rule = weekly("2026-12-07", &[0], End::Never);
        let cal = calendar(&[], &[]);
        let today = date("2026-12-03");
        let through = horizon(&rule, today);
        let all = occurrences(&rule, &cal, through);
        let materialized: Vec<Date> = all
            .iter()
            .filter(|o| o.date <= date("2027-03-01"))
            .map(|o| o.planned)
            .collect();
        let left = pending(&all, today, through, &materialized);
        assert_eq!(left.first().map(|o| o.date), Some(date("2027-03-08")));
        assert!(left.iter().all(|o| !materialized.contains(&o.planned)));
        assert_eq!(left.len() + materialized.len(), all.len());
        // A ticket missing inside the window (not created yet): counted.
        let partial: Vec<Date> = materialized.iter().copied().skip(1).collect();
        let left = pending(&all, today, through, &partial);
        assert_eq!(left.first().map(|o| o.date), Some(date("2026-12-07")));
        // The past is never counted, nor anything past the horizon.
        let later = pending(&all, date("2027-06-01"), date("2027-06-30"), &[]);
        assert_eq!(
            later.iter().map(|o| o.date).collect::<Vec<_>>(),
            vec![
                date("2027-06-07"),
                date("2027-06-14"),
                date("2027-06-21"),
                date("2027-06-28")
            ]
        );
    }

    #[test]
    fn a_weekly_three_hour_series_loads_each_occurrence_day_five_months_ahead() {
        let rule = weekly("2026-12-07", &[0, 3], End::Never);
        let cal = calendar(&[], &[]);
        let through = horizon(&rule, date("2026-12-03"));
        let all = occurrences(&rule, &cal, through);
        let load = occurrence_load(
            &pending(&all, date("2027-05-01"), date("2027-05-31"), &[]),
            180,
            &cal,
        );
        // Mondays and Thursdays of May 2027; Thursday 6 May (Ascension)
        // moves to Friday 7 May, Monday 17 May (Whit Monday) to Tuesday 18.
        assert_eq!(
            load,
            vec![
                (date("2027-05-03"), 180),
                (date("2027-05-07"), 180),
                (date("2027-05-10"), 180),
                (date("2027-05-13"), 180),
                (date("2027-05-18"), 180),
                (date("2027-05-20"), 180),
                (date("2027-05-24"), 180),
                (date("2027-05-27"), 180),
                (date("2027-05-31"), 180),
            ]
        );
        assert_eq!(occurrence_load(&all, 0, &cal), Vec::new());
    }

    #[test]
    fn a_fixed_time_series_loads_the_length_of_each_day_slot() {
        // Monday 9:00–12:00 (3 h), Thursday 14:00–18:00 (4 h), L11-US06.
        use crate::time_slot::{DaySlot, Slot, slot_of};
        let slots = [
            DaySlot {
                weekday: Some(crate::dates::Weekday::Monday),
                slot: Slot { start: 540, end: 720 },
            },
            DaySlot {
                weekday: Some(crate::dates::Weekday::Thursday),
                slot: Slot {
                    start: 840,
                    end: 1080,
                },
            },
        ];
        let rule = weekly("2026-11-09", &[0, 3], End::Never);
        let cal = calendar(&[], &[]);
        let all = occurrences(&rule, &cal, date("2026-11-30"));
        let load = occurrence_load_by(
            &pending(&all, date("2026-11-09"), date("2026-11-20"), &[]),
            |o| slot_of(&slots, o.planned).map_or(0, Slot::minutes),
            &cal,
        );
        assert_eq!(
            load,
            vec![
                (date("2026-11-09"), 180),
                (date("2026-11-12"), 240),
                (date("2026-11-16"), 180),
                (date("2026-11-19"), 240),
            ]
        );
        // An occurrence without a slot loads nothing.
        assert_eq!(occurrence_load_by(&all, |_| 0, &cal), Vec::new());
    }

    #[test]
    fn part_time_days_and_holidays_of_another_resource_follow_its_calendar() {
        // The schedule follows the first resource; a second one off on
        // Wednesdays and on leave one Monday gets no load those days.
        let rule = weekly("2027-03-01", &[0, 2], End::Count(6));
        let first = calendar(&[], &[]);
        let all = occurrences(&rule, &first, horizon(&rule, date("2027-03-01")));
        let part_time = [Period {
            effective_from: date("2027-01-01"),
            week: WeekMinutes([420, 420, 0, 420, 420, 0, 0]),
        }];
        let leave = [Absence {
            kind: AbsenceKind::Leave,
            start: date("2027-03-08"),
            starts_at_noon: false,
            end: date("2027-03-08"),
            ends_at_noon: false,
        }];
        let second = calendar(&part_time, &leave);
        let load = occurrence_load(&all, 120, &second);
        // An absence leaves the day scheduled: the load stays, the check
        // finds the day full (as for any hours-per-day assignment).
        assert_eq!(
            load,
            vec![
                (date("2027-03-01"), 120),
                (date("2027-03-08"), 120),
                (date("2027-03-15"), 120)
            ]
        );
        let conflicts = conflicts(
            &second.days(date("2027-03-01"), date("2027-03-17")),
            &HashMap::new(),
            &load,
            &policy(),
        );
        assert_eq!(
            conflicts.iter().map(|c| c.date).collect::<Vec<_>>(),
            vec![date("2027-03-08")]
        );
    }

    #[test]
    fn local_dates_keep_occurrences_on_their_day_across_daylight_saving_changes() {
        // Daily on working days around the spring (28 March 2027) and autumn
        // (31 October 2027) changes in Europe/Paris: the same days, the same
        // minutes, never shifted.
        let rule = Rule {
            frequency: Frequency::Daily,
            interval: 1,
            weekdays: Vec::new(),
            month_day: None,
            start: date("2027-03-26"),
            end: End::Never,
        };
        let cal = calendar(&[], &[]);
        let all = occurrences(&rule, &cal, date("2027-11-02"));
        let around = |from: &str, to: &str| {
            occurrence_load(&pending(&all, date(from), date(to), &[]), 90, &cal)
                .into_iter()
                .map(|(d, m)| (d.to_string(), m))
                .collect::<Vec<_>>()
        };
        // Saturday 27, Sunday 28 (the change) and Easter Monday 29 March
        // all move to Tuesday 30 March: one occurrence.
        assert_eq!(
            around("2027-03-26", "2027-03-31"),
            vec![
                ("2027-03-26".to_owned(), 90),
                ("2027-03-30".to_owned(), 90),
                ("2027-03-31".to_owned(), 90)
            ]
        );
        // Monday 1 November is All Saints' Day: the Saturday, Sunday and
        // holiday all move to Tuesday 2 November, one occurrence.
        assert_eq!(
            around("2027-10-29", "2027-11-02"),
            vec![("2027-10-29".to_owned(), 90), ("2027-11-02".to_owned(), 90)]
        );
    }

    #[test]
    fn a_series_conflicts_on_the_days_it_takes_over_the_limit() {
        let rule = weekly("2027-06-07", &[0], End::Count(3));
        let cal = calendar(&[], &[]);
        let all = occurrences(&rule, &cal, horizon(&rule, date("2027-06-07")));
        let load = occurrence_load(&all, 180, &cal);
        // Monday 14 June already has 5 h planned (an assignment in month 6).
        let existing: HashMap<Date, u32> = [(date("2027-06-14"), 300)].into_iter().collect();
        let days = cal.days(date("2027-06-07"), date("2027-06-21"));
        let found = conflicts(&days, &existing, &load, &policy());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].date, date("2027-06-14"));
        assert_eq!(
            (found[0].planned, found[0].available, found[0].limit),
            (480, 420, 420)
        );
        // A 20 % tolerance lets it through.
        let tolerant = Policy {
            tolerance_percent: 20,
            ..policy()
        };
        assert!(conflicts(&days, &existing, &load, &tolerant).is_empty());
    }
}
