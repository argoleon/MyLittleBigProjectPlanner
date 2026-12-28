//! The burndown of a sprint (specification §6, L09-US04): what remains to
//! do at the end of each day, against the ideal line.
//!
//! - What remains is the sum, over the tickets in the sprint and not done,
//!   of their estimate: story points on a points board, remaining work on
//!   an hours board. A done ticket (status of the `done` category) counts
//!   for nothing.
//! - The sprint's history is replayed from its start: tickets joining or
//!   leaving it, estimates changing, tickets done or reopened. What joins,
//!   grows or reopens is *added* on that day, what leaves or shrinks is
//!   *removed*, what gets done is *completed*: scope changes show on their
//!   day.
//! - The ideal line goes from what remained at the start to zero at the
//!   end, falling only on working days (the tenant calendar), flat on the
//!   others.
//! - Days after the last one known (today, or the close) have no value yet.

use std::collections::{BTreeMap, HashSet};

use crate::dates::Date;

/// What happened to a ticket of the sprint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum What {
    /// It joined the sprint after its start.
    Joined,
    /// It left the sprint before its close.
    Left,
    /// Its estimate changed to this.
    Estimate(Option<f64>),
    /// It got done (`true`) or reopened (`false`).
    Done(bool),
}

/// One event of the sprint's history, after its start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Event<Id> {
    /// Its day, local to the team.
    pub date: Date,
    /// Its moment, to order the events of a day (microseconds, say).
    pub at: i64,
    pub issue: Id,
    pub what: What,
}

/// A ticket as the sprint started: in it or not, its estimate, done or not.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Start<Id> {
    pub issue: Id,
    /// In the sprint when it started (its committed scope).
    pub committed: bool,
    pub estimate: Option<f64>,
    pub done: bool,
}

/// What the burndown is drawn from.
#[derive(Debug, Clone, PartialEq)]
pub struct Input<Id> {
    /// First and last days of the sprint.
    pub start: Date,
    pub end: Date,
    /// The last day known: today, or the day it closed.
    pub last: Date,
    /// The working days of the tenant calendar, from `start` to `end`.
    pub working: Vec<Date>,
    /// Every ticket that was in the sprint at some point, as it started.
    pub tickets: Vec<Start<Id>>,
    pub events: Vec<Event<Id>>,
}

/// One day of the burndown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Day {
    pub date: Date,
    pub working: bool,
    /// What the ideal line says is left at the end of the day.
    pub ideal: f64,
    /// What was left at the end of the day; `None` for days to come.
    pub remaining: Option<f64>,
    /// Scope added that day: tickets joining, estimates growing, tickets reopened.
    pub added: f64,
    /// Scope removed that day: tickets leaving, estimates shrinking.
    pub removed: f64,
    /// Estimates of the tickets done that day.
    pub completed: f64,
}

/// The burndown of a sprint.
#[derive(Debug, Clone, PartialEq)]
pub struct Burndown {
    /// What remained when it started: where both lines begin.
    pub start: f64,
    pub days: Vec<Day>,
}

#[derive(Debug, Clone, Copy)]
struct State {
    in_sprint: bool,
    estimate: f64,
    done: bool,
}

impl State {
    /// What it leaves to do.
    fn left(self) -> f64 {
        if self.in_sprint && !self.done {
            self.estimate
        } else {
            0.0
        }
    }
}

/// The burndown of the sprint `input` describes.
pub fn burndown<Id: Copy + Ord>(input: &Input<Id>) -> Burndown {
    let mut states: BTreeMap<Id, State> = input
        .tickets
        .iter()
        .map(|t| {
            (
                t.issue,
                State {
                    in_sprint: t.committed,
                    estimate: t.estimate.unwrap_or(0.0),
                    done: t.done,
                },
            )
        })
        .collect();
    let left = |states: &BTreeMap<Id, State>| states.values().map(|s| s.left()).fold(0.0, |a, b| a + b);
    let start = left(&states);

    let mut events = input.events.clone();
    events.sort_by_key(|e| (e.date, e.at));
    let mut events = events.into_iter().peekable();

    let working_days: HashSet<Date> = input.working.iter().copied().collect();
    let total_working = working_days.len();
    let mut worked = 0usize;
    let mut days = Vec::new();
    let mut date = input.start;
    while date <= input.end {
        let (mut added, mut removed, mut completed) = (0.0, 0.0, 0.0);
        while let Some(event) = events.next_if(|e| e.date <= date) {
            let Some(state) = states.get_mut(&event.issue) else {
                continue;
            };
            let before = state.left();
            match event.what {
                What::Joined => state.in_sprint = true,
                What::Left => state.in_sprint = false,
                What::Estimate(estimate) => state.estimate = estimate.unwrap_or(0.0),
                What::Done(done) => state.done = done,
            }
            let after = state.left();
            match event.what {
                What::Done(true) => completed += before - after,
                _ if after > before => added += after - before,
                _ => removed += before - after,
            }
        }
        let working = working_days.contains(&date);
        if working {
            worked += 1;
        }
        let ideal = if total_working == 0 {
            if date == input.end { 0.0 } else { start }
        } else {
            start * (1.0 - to_f64(worked) / to_f64(total_working))
        };
        days.push(Day {
            date,
            working,
            ideal: ideal.max(0.0) + 0.0,
            remaining: (date <= input.last).then(|| left(&states)),
            added,
            removed,
            completed,
        });
        date = date.add_days(1);
    }
    Burndown { start, days }
}

fn to_f64(n: usize) -> f64 {
    f64::from(u32::try_from(n).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(day: u32) -> Date {
        Date::from_ymd(2026, 11, day).unwrap()
    }

    /// Monday 16 to Friday 27 November 2026, weekends off.
    fn two_weeks() -> Vec<Date> {
        (16..=27)
            .map(date)
            .filter(|d| !matches!(d.ymd().2, 21 | 22))
            .collect()
    }

    fn start(issue: u32, committed: bool, estimate: Option<f64>) -> Start<u32> {
        Start {
            issue,
            committed,
            estimate,
            done: false,
        }
    }

    fn event(day: u32, at: i64, issue: u32, what: What) -> Event<u32> {
        Event {
            date: date(day),
            at,
            issue,
            what,
        }
    }

    fn input(tickets: Vec<Start<u32>>, events: Vec<Event<u32>>, last: u32) -> Input<u32> {
        Input {
            start: date(16),
            end: date(27),
            last: date(last),
            working: two_weeks(),
            tickets,
            events,
        }
    }

    fn remaining(burndown: &Burndown) -> Vec<Option<f64>> {
        burndown.days.iter().map(|d| d.remaining).collect()
    }

    #[test]
    fn points_burn_down_as_tickets_get_done_and_days_to_come_have_no_value() {
        let burndown = burndown(&input(
            vec![
                start(1, true, Some(8.0)),
                start(2, true, Some(5.0)),
                start(3, true, None),
            ],
            vec![
                event(17, 1, 1, What::Done(true)),
                event(19, 1, 3, What::Done(true)),
                event(20, 1, 2, What::Done(true)),
            ],
            19,
        ));
        assert_eq!(burndown.start, 13.0);
        assert_eq!(burndown.days.len(), 12);
        assert_eq!(
            remaining(&burndown)[..5],
            [Some(13.0), Some(5.0), Some(5.0), Some(5.0), None]
        );
        assert_eq!(burndown.days[1].completed, 8.0);
        // An unestimated ticket done changes nothing.
        assert_eq!(burndown.days[3].completed, 0.0);
    }

    #[test]
    fn hours_follow_the_remaining_work_entered() {
        let burndown = burndown(&input(
            vec![start(1, true, Some(16.0)), start(2, true, Some(8.0))],
            vec![
                event(16, 1, 1, What::Estimate(Some(12.0))),
                event(17, 1, 1, What::Estimate(Some(4.5))),
                event(18, 1, 2, What::Estimate(None)),
                event(18, 2, 1, What::Done(true)),
            ],
            27,
        ));
        assert_eq!(burndown.start, 24.0);
        assert_eq!(remaining(&burndown)[..3], [Some(20.0), Some(12.5), Some(0.0)]);
        assert_eq!(burndown.days[0].removed, 4.0);
        assert_eq!((burndown.days[2].removed, burndown.days[2].completed), (8.0, 4.5));
    }

    #[test]
    fn scope_changes_show_on_their_day() {
        let burndown = burndown(&input(
            vec![
                start(1, true, Some(8.0)),
                start(2, false, Some(3.0)),
                start(3, true, Some(2.0)),
            ],
            vec![
                event(18, 1, 2, What::Joined),
                event(19, 1, 3, What::Left),
                event(19, 2, 1, What::Estimate(Some(10.0))),
            ],
            27,
        ));
        assert_eq!(burndown.start, 10.0, "only the committed tickets");
        let day = |n: usize| {
            (
                burndown.days[n].remaining,
                burndown.days[n].added,
                burndown.days[n].removed,
            )
        };
        assert_eq!(day(2), (Some(13.0), 3.0, 0.0));
        assert_eq!(day(3), (Some(13.0), 2.0, 2.0));
    }

    #[test]
    fn a_reopened_ticket_comes_back_to_the_scope() {
        let burndown = burndown(&input(
            vec![start(1, true, Some(5.0)), start(2, true, Some(3.0))],
            vec![
                event(17, 1, 1, What::Done(true)),
                event(18, 1, 1, What::Done(false)),
            ],
            27,
        ));
        assert_eq!(remaining(&burndown)[..3], [Some(8.0), Some(3.0), Some(8.0)]);
        assert_eq!((burndown.days[2].added, burndown.days[2].completed), (5.0, 0.0));
        // Done before the start: never in what remains.
        let done = burndown_of_done();
        assert_eq!(done.start, 3.0);
    }

    fn burndown_of_done() -> Burndown {
        burndown(&input(
            vec![
                Start {
                    done: true,
                    ..start(1, true, Some(5.0))
                },
                start(2, true, Some(3.0)),
            ],
            vec![],
            27,
        ))
    }

    #[test]
    fn the_ideal_line_falls_on_working_days_only() {
        let burndown = burndown(&input(vec![start(1, true, Some(10.0))], vec![], 27));
        let ideal: Vec<f64> = burndown.days.iter().map(|d| d.ideal).collect();
        // Ten working days: one tenth a day, flat over the weekend.
        assert_eq!(ideal[0], 9.0);
        assert_eq!(ideal[4], 5.0);
        assert_eq!((ideal[5], ideal[6]), (5.0, 5.0));
        assert!(!burndown.days[5].working && burndown.days[7].working);
        assert_eq!(ideal[11], 0.0);
        assert!(ideal.iter().all(|i| i.is_sign_positive()));
    }

    #[test]
    fn a_sprint_without_working_days_reaches_zero_on_its_last_day() {
        let burndown = burndown(&Input {
            working: vec![],
            ..input(vec![start(1, true, Some(4.0))], vec![], 27)
        });
        assert_eq!(burndown.days[0].ideal, 4.0);
        assert_eq!(burndown.days[11].ideal, 0.0);
    }

    #[test]
    fn events_of_a_day_apply_in_order_and_unknown_tickets_are_ignored() {
        let burndown = burndown(&input(
            vec![start(1, true, Some(5.0))],
            vec![
                // Given out of order: estimate raised, then done.
                event(17, 2, 1, What::Done(true)),
                event(17, 1, 1, What::Estimate(Some(7.0))),
                event(17, 3, 9, What::Done(true)),
            ],
            27,
        ));
        let day = &burndown.days[1];
        assert_eq!((day.remaining, day.added, day.completed), (Some(0.0), 2.0, 7.0));
    }
}
