//! Rescheduling a ticket from the Gantt (specification §7, L12-US03): its
//! bar moved or resized, and when moved, its assignments shifted by the
//! same offset if asked.
//!
//! A move keeps the ticket's length: both dates it has move by the same
//! number of days, which is the offset. Its assignments' segments then move
//! by that offset in calendar days (a bar moved a week, its segments a week:
//! the same weekdays), or by as many of each resource's working days as the
//! ticket's first day moved over (public holidays, closures and days of no
//! capacity skipped: a part-time Wednesday off is not worked). Planning
//! dates are local dates: a daylight saving change moves nothing.

use crate::assignments::Segment;
use crate::dates::Date;

/// The farthest a date is looked for working days, in calendar days: a
/// resource without any working day so far keeps the calendar offset.
pub const WORKING_DAY_SEARCH: i32 = 3_660;

/// How assignments follow a ticket moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shift {
    /// They stay where they are.
    None,
    /// By the ticket's offset, in calendar days.
    CalendarDays,
    /// By as many working days of each resource as the ticket's first day
    /// moved over.
    WorkingDays,
}

/// Why assignments cannot follow a change of dates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveError {
    /// The ticket had no dates, or has none after: nothing moved.
    NoDates,
    /// Its dates did not move by the same number of days (a resize).
    NotAMove,
}

impl MoveError {
    /// The field error code, on `shift`.
    pub const fn code(self) -> &'static str {
        match self {
            Self::NoDates => "no_dates",
            Self::NotAMove => "not_a_move",
        }
    }
}

/// The offset, in calendar days, of a ticket moved from `before` to `after`
/// (start, due): both dates it has move by it, and it keeps the same ones.
pub fn offset(
    before: (Option<Date>, Option<Date>),
    after: (Option<Date>, Option<Date>),
) -> Result<i32, MoveError> {
    let moved = |old: Option<Date>, new: Option<Date>| match (old, new) {
        (Some(old), Some(new)) => Ok(Some(new.days_since(old))),
        (None, None) => Ok(None),
        _ => Err(MoveError::NotAMove),
    };
    match (moved(before.0, after.0)?, moved(before.1, after.1)?) {
        (None, None) => Err(MoveError::NoDates),
        (Some(start), Some(due)) if start != due => Err(MoveError::NotAMove),
        (Some(days), _) | (None, Some(days)) => Ok(days),
    }
}

/// The working days from `from` to `to`, signed: those after `from` up to
/// `to` included when later, those from `to` up to `from` excluded, counted
/// negative, when earlier. Moving a Monday to the next Monday over a
/// holiday is 4 working days.
pub fn working_days_between(from: Date, to: Date, working: impl Fn(Date) -> bool) -> i32 {
    let days = to.days_since(from);
    let (first, last, sign) = if days >= 0 { (1, days, 1) } else { (days, -1, -1) };
    let count = (first..=last).filter(|d| working(from.add_days(*d))).count();
    sign * i32::try_from(count).unwrap_or(i32::MAX)
}

/// `date` moved by `count` working days (earlier when negative): the day
/// reached after stepping over that many of them. `None` when there are
/// not that many within [`WORKING_DAY_SEARCH`] days.
pub fn add_working_days(date: Date, count: i32, working: impl Fn(Date) -> bool) -> Option<Date> {
    let step = count.signum();
    let mut left = count.abs();
    let mut day = date;
    let mut walked = 0;
    while left > 0 {
        day = day.add_days(step);
        walked += 1;
        if walked > WORKING_DAY_SEARCH {
            return None;
        }
        if working(day) {
            left -= 1;
        }
    }
    Some(day)
}

/// `segments` moved by `days` calendar days: same lengths, same values.
pub fn shift_by_days(segments: &[Segment], days: i32) -> Vec<Segment> {
    segments
        .iter()
        .map(|s| Segment {
            start: s.start.add_days(days),
            end: s.end.add_days(days),
            ..*s
        })
        .collect()
}

/// `segments` of a resource moved by `count` of its working days (`working`
/// tells them): each bound steps over that many of them, so a segment on
/// working days keeps its number of working days, its effort spread over as
/// many. A bound with no working day within reach moves by `fallback`
/// calendar days.
pub fn shift_by_working_days(
    segments: &[Segment],
    count: i32,
    fallback: i32,
    working: impl Fn(Date) -> bool,
) -> Vec<Segment> {
    let moved =
        |date: Date| add_working_days(date, count, &working).unwrap_or_else(|| date.add_days(fallback));
    segments
        .iter()
        .map(|s| Segment {
            start: moved(s.start),
            end: moved(s.end),
            ..*s
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assignments::{Mode, assignment_load};
    use crate::calendars::{Level, ResourceCalendar, Source};
    use crate::capacity::{Period, WeekMinutes};
    use crate::holidays::HolidaySet;

    fn date(text: &str) -> Date {
        Date::parse(text).unwrap_or_else(|| panic!("{text}"))
    }

    fn segment(start: &str, end: &str, mode: Mode, value: u32) -> Segment {
        Segment {
            start: date(start),
            end: date(end),
            mode,
            value,
        }
    }

    const FULL: WeekMinutes = WeekMinutes([420, 420, 420, 420, 420, 0, 0]);
    /// 80 %: no Wednesday.
    const NO_WEDNESDAY: WeekMinutes = WeekMinutes([420, 420, 0, 420, 420, 0, 0]);
    const FRANCE: [(Source, Level<'static>); 1] = [(
        Source::Tenant,
        Level {
            exceptions: &[],
            holidays: Some(HolidaySet::France),
        },
    )];

    fn calendar(default: WeekMinutes) -> ResourceCalendar<'static> {
        ResourceCalendar {
            levels: &FRANCE,
            periods: &[],
            default,
            absences: &[],
        }
    }

    fn working(calendar: ResourceCalendar<'_>) -> impl Fn(Date) -> bool {
        move |d| calendar.day(d).scheduled > 0
    }

    #[test]
    fn a_move_keeps_the_length_of_the_ticket() {
        let (mon, fri) = (date("2027-03-01"), date("2027-03-05"));
        let week = |d: Date| Some(d.add_days(7));
        assert_eq!(offset((Some(mon), Some(fri)), (week(mon), week(fri))), Ok(7));
        assert_eq!(offset((None, Some(fri)), (None, Some(fri.add_days(-3)))), Ok(-3));
        assert_eq!(offset((Some(mon), None), (Some(mon.add_days(2)), None)), Ok(2));
        // A resize, a date set or cleared: no move.
        assert_eq!(
            offset((Some(mon), Some(fri)), (Some(mon), Some(fri.add_days(2)))),
            Err(MoveError::NotAMove)
        );
        assert_eq!(
            offset((None, Some(fri)), (Some(mon), Some(fri))),
            Err(MoveError::NotAMove)
        );
        assert_eq!(offset((None, None), (None, None)), Err(MoveError::NoDates));
        assert_eq!(MoveError::NotAMove.code(), "not_a_move");
    }

    #[test]
    fn calendar_days_keep_the_weekdays() {
        let segments = [
            segment("2027-03-01", "2027-03-05", Mode::HoursPerDay, 240),
            segment("2027-03-08", "2027-03-12", Mode::Percentage, 50),
        ];
        assert_eq!(
            shift_by_days(&segments, 7),
            [
                segment("2027-03-08", "2027-03-12", Mode::HoursPerDay, 240),
                segment("2027-03-15", "2027-03-19", Mode::Percentage, 50),
            ]
        );
        assert_eq!(
            shift_by_days(&segments, -3)[0],
            segment("2027-02-26", "2027-03-02", Mode::HoursPerDay, 240)
        );
    }

    #[test]
    fn working_days_skip_weekends_and_public_holidays() {
        let full = working(calendar(FULL));
        // Monday 3 May 2027 to Monday 10 May: Tuesday, Wednesday, Friday
        // and Monday; Thursday 6 is Ascension.
        assert_eq!(
            working_days_between(date("2027-05-03"), date("2027-05-10"), &full),
            4
        );
        assert_eq!(
            working_days_between(date("2027-05-10"), date("2027-05-03"), &full),
            -4
        );
        assert_eq!(
            working_days_between(date("2027-05-03"), date("2027-05-03"), &full),
            0
        );
        // Friday + 1 working day: Monday; Monday − 1: Friday.
        assert_eq!(
            add_working_days(date("2027-03-05"), 1, &full),
            Some(date("2027-03-08"))
        );
        assert_eq!(
            add_working_days(date("2027-03-08"), -1, &full),
            Some(date("2027-03-05"))
        );
        // Over Ascension (Thursday 6 May 2027): Wednesday + 1 is Friday.
        assert_eq!(
            add_working_days(date("2027-05-05"), 1, &full),
            Some(date("2027-05-07"))
        );
        // Never a working day: none.
        assert_eq!(add_working_days(date("2027-03-01"), 1, |_| false), None);
    }

    #[test]
    fn a_segment_moved_over_a_holiday_keeps_its_working_days_and_its_effort() {
        let cal = calendar(FULL);
        // 20 h over Monday 26 April – Friday 30 April 2027 (5 working days),
        // moved by 5 working days: over Ascension (Thursday 6 May), it ends
        // on Monday 10 May and still spreads over 5 working days, 4 h each.
        let effort = [segment("2027-04-26", "2027-04-30", Mode::TotalEffort, 1200)];
        let moved = shift_by_working_days(&effort, 5, 7, working(cal));
        assert_eq!(
            moved,
            [segment("2027-05-03", "2027-05-10", Mode::TotalEffort, 1200)]
        );
        let load = assignment_load(&moved, &cal);
        assert_eq!(load.len(), 5);
        assert!(load.iter().all(|(_, minutes)| *minutes == 240));
        // In calendar days, the same move lands on Ascension: 4 working days left.
        let by_days = shift_by_days(&effort, 7);
        assert_eq!(assignment_load(&by_days, &cal).len(), 4);
    }

    #[test]
    fn a_part_time_resource_steps_over_its_days_off() {
        let cal = calendar(NO_WEDNESDAY);
        let wednesday_off = working(cal);
        // The ticket moved from Monday 1 March 2027 to Monday 8 March: 4 of
        // her working days (no Wednesday).
        let count = working_days_between(date("2027-03-01"), date("2027-03-08"), &wednesday_off);
        assert_eq!(count, 4);
        // Her Tuesday–Thursday segment (2 working days) moves to Tuesday 9 –
        // Thursday 11, still 2 working days.
        let segments = [segment("2027-03-02", "2027-03-04", Mode::HoursPerDay, 420)];
        let moved = shift_by_working_days(&segments, count, 7, &wednesday_off);
        assert_eq!(
            moved,
            [segment("2027-03-09", "2027-03-11", Mode::HoursPerDay, 420)]
        );
        assert_eq!(assignment_load(&moved, &cal).len(), 2);
        // A capacity period from 8 March on: back to full time, Wednesdays
        // worked again.
        let periods = [Period {
            effective_from: date("2027-03-08"),
            week: FULL,
        }];
        let changed = ResourceCalendar {
            periods: &periods,
            ..cal
        };
        let moved = shift_by_working_days(&segments, count, 7, working(changed));
        assert_eq!(
            moved,
            [segment("2027-03-09", "2027-03-10", Mode::HoursPerDay, 420)]
        );
    }

    #[test]
    fn the_week_of_a_daylight_saving_change_moves_like_any_other() {
        // Sunday 28 March 2027: clocks go forward in Europe (and it is
        // Easter); planning dates are local dates, nothing shifts by an hour
        // or a day. Five working days on, over Easter Monday (29 March):
        // Tuesday 30 March to Monday 5 April.
        let full = working(calendar(FULL));
        let segments = [segment("2027-03-22", "2027-03-26", Mode::HoursPerDay, 420)];
        assert_eq!(
            shift_by_working_days(&segments, 5, 7, &full),
            [segment("2027-03-30", "2027-04-05", Mode::HoursPerDay, 420)]
        );
        assert_eq!(
            shift_by_days(&segments, 7),
            [segment("2027-03-29", "2027-04-02", Mode::HoursPerDay, 420)]
        );
        // Without any working day in reach: the calendar offset.
        assert_eq!(
            shift_by_working_days(&segments, 5, 7, |_| false),
            [segment("2027-03-29", "2027-04-02", Mode::HoursPerDay, 420)]
        );
    }
}
