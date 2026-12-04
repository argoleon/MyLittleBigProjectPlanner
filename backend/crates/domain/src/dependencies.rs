//! Finish-to-start dependencies of the Gantt (specification §7, L12-US04):
//! the "blocks" and "depends on" links between tickets, across projects,
//! with a lag in working days of the organization's calendar.
//!
//! The successor may start on the first working day after its
//! predecessor's last day, moved by the lag: +2 waits two more working
//! days, −1 lets it start on the predecessor's last working day. A
//! successor starting earlier violates the dependency; nothing is moved
//! for it (manual scheduling): the violation is shown. A dependency
//! closing a cycle is refused.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use crate::dates::Date;
use crate::reschedule::add_working_days;

/// The largest lag, before or after, in working days: about a year and a half.
pub const MAX_LAG_DAYS: i32 = 365;

/// Whether `lag` is a lag a dependency may have.
pub fn lag_in_range(lag: i32) -> bool {
    (-MAX_LAG_DAYS..=MAX_LAG_DAYS).contains(&lag)
}

/// The first day the successor of a predecessor ending on `end` may start
/// with `lag` working days (`working` tells them); `None` when there are
/// not enough working days within reach.
pub fn earliest_start(end: Date, lag: i32, working: impl Fn(Date) -> bool) -> Option<Date> {
    // The first working day after its end…
    let first = add_working_days(end, 1, &working)?;
    // …moved by the lag, over working days only.
    add_working_days(first, lag, &working)
}

/// A ticket's dates: start and due date, either missing.
pub type Dates = (Option<Date>, Option<Date>);

/// Whether the successor (its `successor` dates) starts before the
/// predecessor (`predecessor` dates) and `lag` let it. A ticket with one
/// date lasts that day; without any, nothing is violated.
pub fn violated(predecessor: Dates, successor: Dates, lag: i32, working: impl Fn(Date) -> bool) -> bool {
    let (Some(end), Some(start)) = (predecessor.1.or(predecessor.0), successor.0.or(successor.1)) else {
        return false;
    };
    earliest_start(end, lag, working).is_some_and(|earliest| start < earliest)
}

/// Whether the dependency `from` → `to` closes a cycle with `edges`
/// (predecessor, successor): `to` already leads to `from`, or they are the
/// same ticket.
pub fn closes_cycle<T: Copy + Eq + Hash>(edges: &[(T, T)], from: T, to: T) -> bool {
    if from == to {
        return true;
    }
    let mut next: HashMap<T, Vec<T>> = HashMap::new();
    for &(predecessor, successor) in edges {
        next.entry(predecessor).or_default().push(successor);
    }
    let mut seen = HashSet::from([to]);
    let mut stack = vec![to];
    while let Some(ticket) = stack.pop() {
        for &successor in next.get(&ticket).map(Vec::as_slice).unwrap_or_default() {
            if successor == from {
                return true;
            }
            if seen.insert(successor) {
                stack.push(successor);
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendars::{Level, ResourceCalendar, Source};
    use crate::capacity::WeekMinutes;
    use crate::holidays::HolidaySet;
    use proptest::prelude::*;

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

    /// The organization's calendar: weekdays, French public holidays.
    fn organization() -> ResourceCalendar<'static> {
        ResourceCalendar {
            levels: &FRANCE,
            periods: &[],
            default: FULL,
            absences: &[],
        }
    }

    fn working(day: Date) -> bool {
        organization().day(day).scheduled > 0
    }

    fn dates(start: &str, end: &str) -> Dates {
        (Some(date(start)), Some(date(end)))
    }

    #[test]
    fn with_no_lag_the_successor_starts_the_next_working_day() {
        // Ends on Friday 5 March 2027: Monday 8.
        assert_eq!(
            earliest_start(date("2027-03-05"), 0, working),
            Some(date("2027-03-08"))
        );
        let predecessor = dates("2027-03-01", "2027-03-05");
        assert!(!violated(
            predecessor,
            dates("2027-03-08", "2027-03-12"),
            0,
            working
        ));
        assert!(violated(
            predecessor,
            dates("2027-03-05", "2027-03-12"),
            0,
            working
        ));
    }

    #[test]
    fn a_positive_lag_waits_working_days_over_a_holiday() {
        // Ends on Tuesday 4 May 2027; +2 working days over Ascension
        // (Thursday 6 May): Wednesday 5 is the first, then Friday 7, Monday 10.
        assert_eq!(
            earliest_start(date("2027-05-04"), 2, working),
            Some(date("2027-05-10"))
        );
        let predecessor = dates("2027-04-26", "2027-05-04");
        assert!(violated(
            predecessor,
            dates("2027-05-07", "2027-05-14"),
            2,
            working
        ));
        assert!(!violated(
            predecessor,
            dates("2027-05-10", "2027-05-14"),
            2,
            working
        ));
    }

    #[test]
    fn a_negative_lag_allows_an_overlap() {
        // Ends on Friday 5 March; −2: from Thursday 4.
        assert_eq!(
            earliest_start(date("2027-03-05"), -2, working),
            Some(date("2027-03-04"))
        );
        let predecessor = dates("2027-03-01", "2027-03-05");
        assert!(!violated(
            predecessor,
            dates("2027-03-04", "2027-03-10"),
            -2,
            working
        ));
        assert!(violated(
            predecessor,
            dates("2027-03-03", "2027-03-10"),
            -2,
            working
        ));
    }

    #[test]
    fn one_date_lasts_that_day_and_none_violates_nothing() {
        // A milestone on Friday 5 March, a successor with a due date only.
        let milestone = (None, Some(date("2027-03-05")));
        assert!(violated(milestone, (None, Some(date("2027-03-05"))), 0, working));
        assert!(!violated(milestone, (Some(date("2027-03-08")), None), 0, working));
        assert!(!violated(
            (None, None),
            dates("2027-01-01", "2027-01-02"),
            0,
            working
        ));
        assert!(!violated(milestone, (None, None), 0, working));
    }

    #[test]
    fn tickets_of_different_projects_follow_the_same_rule() {
        // Ids only: a dependency knows no project.
        let edges = [(1_u128, 2_u128), (2, 3)];
        assert!(closes_cycle(&edges, 3, 1));
        assert!(!closes_cycle(&edges, 1, 3));
    }

    #[test]
    fn a_cycle_is_found_through_any_path_and_to_itself() {
        let edges = [(1, 2), (2, 3), (3, 4), (5, 4)];
        assert!(closes_cycle(&edges, 4, 1));
        assert!(closes_cycle(&edges, 3, 2));
        assert!(closes_cycle(&edges, 7, 7));
        assert!(closes_cycle(&edges, 4, 5));
        assert!(!closes_cycle(&edges, 1, 5));
        assert!(!closes_cycle(&edges, 5, 1));
        // An existing cycle elsewhere does not loop forever.
        assert!(!closes_cycle(&[(1, 2), (2, 1)], 3, 1));
        assert!(closes_cycle(&[(1, 2), (2, 1)], 2, 1));
    }

    #[test]
    fn lags_are_bounded() {
        assert!(lag_in_range(0) && lag_in_range(-365) && lag_in_range(365));
        assert!(!lag_in_range(366) && !lag_in_range(-366));
    }

    /// Whether `from` leads to `to` in `edges`, by repeated squaring of the
    /// adjacency matrix: an independent reference.
    fn reaches(edges: &[(usize, usize)], nodes: usize, from: usize, to: usize) -> bool {
        let mut reach = vec![vec![false; nodes]; nodes];
        for &(a, b) in edges {
            reach[a][b] = true;
        }
        for k in 0..nodes {
            for i in 0..nodes {
                for j in 0..nodes {
                    if reach[i][k] && reach[k][j] {
                        reach[i][j] = true;
                    }
                }
            }
        }
        reach[from][to]
    }

    proptest! {
        #[test]
        fn a_cycle_is_found_exactly_when_the_successor_leads_back(
            edges in proptest::collection::vec((0..12_usize, 0..12_usize), 0..30),
            from in 0..12_usize,
            to in 0..12_usize,
        ) {
            let expected = from == to || reaches(&edges, 12, to, from);
            prop_assert_eq!(closes_cycle(&edges, from, to), expected);
        }

        #[test]
        fn adding_only_dependencies_that_close_no_cycle_keeps_the_graph_acyclic(
            candidates in proptest::collection::vec((0..10_usize, 0..10_usize), 0..40),
        ) {
            let mut kept: Vec<(usize, usize)> = Vec::new();
            for (from, to) in candidates {
                if !closes_cycle(&kept, from, to) {
                    kept.push((from, to));
                }
            }
            for node in 0..10 {
                prop_assert!(!reaches(&kept, 10, node, node), "{:?}", kept);
            }
        }

        #[test]
        fn a_larger_lag_never_allows_an_earlier_start(
            end_offset in 0..2_000_i32,
            lag in -30..30_i32,
        ) {
            let end = date("2026-01-01").add_days(end_offset);
            let earlier = earliest_start(end, lag, working);
            let later = earliest_start(end, lag + 1, working);
            prop_assert!(earlier < later, "{:?} {:?}", earlier, later);
            prop_assert!(later.is_some_and(working));
        }
    }
}
