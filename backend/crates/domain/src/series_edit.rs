//! Editing and deleting a recurring series (specification §9, L11-US04):
//! "this occurrence", "this and following", or "all".
//!
//! - **This occurrence**: its ticket takes the new values and is detached
//!   from the series; deleting it removes its date from the series.
//! - **This and following** from a date: the series is split — it ends the
//!   day before ([`split_end`]) and a new series takes the new values from
//!   that date; deleting ends it the day before.
//! - **All**: the series takes the new values; deleting removes it.
//!
//! Then each occurrence ticket concerned ([`plan`]): past, completed and
//! detached ones never change; an open one whose rule date the new
//! schedule still holds is updated (moved to its new day), one it no
//! longer holds is removed when nobody worked on it, else detached and
//! kept. The missing occurrences are created by the materialization.

use crate::dates::Date;
use crate::recurrence::{End, Occurrence, Rule};

/// Which occurrences a change applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    This,
    Following,
    All,
}

impl Scope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::This => "this",
            Self::Following => "following",
            Self::All => "all",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "this" => Some(Self::This),
            "following" => Some(Self::Following),
            "all" => Some(Self::All),
            _ => None,
        }
    }
}

/// An occurrence ticket as an edit sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket {
    /// The rule's date it comes from (`issue.occurrence_date`).
    pub planned: Date,
    /// Its day (its due date, else its start, else `planned`).
    pub date: Date,
    /// Its status is a done one.
    pub done: bool,
    /// Edited on its own: detached from the series.
    pub detached: bool,
    /// Someone worked on it: a comment, time logged, an attachment, a
    /// link, a sub-task, a sprint, or a status other than the first.
    pub worked: bool,
}

impl Ticket {
    /// Whether a series change may touch it from `today`: open, attached,
    /// not past.
    pub const fn changeable(&self, today: Date) -> bool {
        !self.done && !self.detached && self.date.days_since(today) >= 0
    }
}

/// What happens to a ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Takes the new values, on `date`.
    Update { planned: Date, date: Date },
    /// Removed: nobody worked on it.
    Remove { planned: Date },
    /// Kept as an ordinary ticket, detached from the series.
    Detach { planned: Date },
}

/// What a change does to the occurrence `tickets` of a series, from the
/// rule's date `from` on (today for "all", the split date for "this and
/// following"), the series following `schedule` afterwards (its
/// occurrences, `None` when it is deleted): tickets left alone are not
/// listed. By rule date.
pub fn plan(tickets: &[Ticket], from: Date, today: Date, schedule: Option<&[Occurrence]>) -> Vec<Action> {
    let mut actions: Vec<Action> = tickets
        .iter()
        .filter(|t| t.planned >= from && t.changeable(today))
        .map(|t| {
            let kept = schedule.and_then(|s| s.iter().find(|o| o.planned == t.planned));
            match kept {
                // A day moved into the past is not one to take.
                Some(o) if o.date >= today => Action::Update {
                    planned: t.planned,
                    date: o.date,
                },
                _ if t.worked => Action::Detach { planned: t.planned },
                _ => Action::Remove { planned: t.planned },
            }
        })
        .collect();
    actions.sort_by_key(|a| match a {
        Action::Update { planned, .. } | Action::Remove { planned } | Action::Detach { planned } => *planned,
    });
    actions
}

/// The end of a series split at `at` (its occurrences from `at` on going
/// to another series, or deleted): the day before; `None` when nothing is
/// left before `at` (the split is the whole series).
pub fn split_end(rule: &Rule, at: Date) -> Option<End> {
    if at <= rule.start {
        return None;
    }
    let last = at.add_days(-1);
    Some(match rule.end {
        End::Until(until) if until < last => End::Until(until),
        // A count ends on its last date: before `at`, it stands.
        End::Count(_) if rule.dates(last).len() < rule_count(rule) => End::Until(last),
        End::Count(count) => End::Count(count),
        End::Never | End::Until(_) => End::Until(last),
    })
}

fn rule_count(rule: &Rule) -> usize {
    match rule.end {
        End::Count(count) => usize::try_from(count).unwrap_or(usize::MAX),
        End::Never | End::Until(_) => usize::MAX,
    }
}

/// How far a split looks for the new series' first date.
const SPLIT_LOOKAHEAD_DAYS: i32 = 3660;

/// The rule of the series a split at `at` creates from the edited `form`:
/// it starts on the form's first date from `at` on, so that its pattern
/// (the weekday, the day of the month, the anniversary, the interval's
/// rhythm) stays the form's; an end after N occurrences counts those
/// before `at`. `None` when the form has no date left from `at` on.
pub fn split_rule(form: &Rule, at: Date) -> Option<Rule> {
    if at <= form.start {
        return Some(form.clone());
    }
    // Its pattern, fixed before the start moves.
    let mut anchored = form.clone();
    if anchored.frequency == crate::recurrence::Frequency::Weekly && anchored.weekdays.is_empty() {
        anchored.weekdays = vec![form.start.weekday()];
    }
    let all = anchored.dates(at.add_days(SPLIT_LOOKAHEAD_DAYS));
    let start = *all.iter().find(|d| **d >= at)?;
    let before = all.iter().filter(|d| **d < at).count();
    let end = match form.end {
        End::Count(count) => {
            let left = usize::try_from(count).unwrap_or(0).checked_sub(before)?;
            End::Count(u32::try_from(left).ok().filter(|n| *n > 0)?)
        }
        other => other,
    };
    Some(Rule {
        start,
        end,
        ..anchored
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recurrence::{Frequency, NonWorkingDay, schedule};

    fn date(text: &str) -> Date {
        Date::parse(text).unwrap_or_else(|| panic!("{text}"))
    }

    fn weekly(start: &str, end: End) -> Rule {
        Rule {
            frequency: Frequency::Weekly,
            interval: 1,
            weekdays: Vec::new(),
            month_day: None,
            start: date(start),
            end,
        }
    }

    fn ticket(planned: &str) -> Ticket {
        Ticket {
            planned: date(planned),
            date: date(planned),
            done: false,
            detached: false,
            worked: false,
        }
    }

    fn every_day(rule: &Rule, through: &str) -> Vec<Occurrence> {
        schedule(
            rule,
            &[],
            NonWorkingDay::Next,
            |_| true,
            date(through),
            usize::MAX,
        )
    }

    #[test]
    fn scopes_read_back_as_written() {
        for scope in [Scope::This, Scope::Following, Scope::All] {
            assert_eq!(Scope::parse(scope.as_str()), Some(scope));
        }
        assert_eq!(Scope::parse("every"), None);
    }

    #[test]
    fn past_completed_and_detached_occurrences_never_change() {
        // Weekly on Mondays; today Wednesday 3 February 2027.
        let today = date("2027-02-03");
        let past = ticket("2027-02-01");
        let done = Ticket {
            done: true,
            ..ticket("2027-02-08")
        };
        let detached = Ticket {
            detached: true,
            ..ticket("2027-02-15")
        };
        let open = ticket("2027-02-22");
        let tickets = [past, done, detached, open];
        let rule = weekly("2027-01-04", End::Never);
        let after = every_day(&rule, "2027-03-31");
        assert_eq!(
            plan(&tickets, today, today, Some(&after)),
            vec![Action::Update {
                planned: date("2027-02-22"),
                date: date("2027-02-22")
            }]
        );
        // Deleted: the open one goes, the others stay.
        assert_eq!(
            plan(&tickets, today, today, None),
            vec![Action::Remove {
                planned: date("2027-02-22")
            }]
        );
    }

    #[test]
    fn occurrences_the_new_rule_drops_go_unless_worked_on_and_moved_ones_follow() {
        let today = date("2027-02-01");
        let tickets = [
            ticket("2027-02-08"),
            Ticket {
                worked: true,
                ..ticket("2027-02-15")
            },
            ticket("2027-02-22"),
        ];
        // Now every two weeks from 8 February, and 22 February moved off a
        // closure to the 23rd.
        let rule = Rule {
            interval: 2,
            ..weekly("2027-02-08", End::Never)
        };
        let after = schedule(
            &rule,
            &[],
            NonWorkingDay::Next,
            |d| d != date("2027-02-22"),
            date("2027-03-31"),
            usize::MAX,
        );
        assert_eq!(
            plan(&tickets, today, today, Some(&after)),
            vec![
                Action::Update {
                    planned: date("2027-02-08"),
                    date: date("2027-02-08")
                },
                Action::Detach {
                    planned: date("2027-02-15")
                },
                Action::Update {
                    planned: date("2027-02-22"),
                    date: date("2027-02-23")
                },
            ]
        );
    }

    #[test]
    fn this_and_following_leaves_the_earlier_occurrences_alone() {
        let today = date("2027-01-20");
        let tickets = [ticket("2027-01-25"), ticket("2027-02-01"), ticket("2027-02-08")];
        let rule = weekly("2027-02-01", End::Never);
        let after = every_day(&rule, "2027-03-31");
        let actions = plan(&tickets, date("2027-02-01"), today, Some(&after));
        assert_eq!(
            actions
                .iter()
                .map(|a| match a {
                    Action::Update { planned, .. }
                    | Action::Remove { planned }
                    | Action::Detach { planned } => planned.to_string(),
                })
                .collect::<Vec<_>>(),
            ["2027-02-01", "2027-02-08"]
        );
    }

    #[test]
    fn a_split_ends_the_series_the_day_before() {
        // Endless, or ending later: the day before.
        assert_eq!(
            split_end(&weekly("2027-01-04", End::Never), date("2027-02-01")),
            Some(End::Until(date("2027-01-31")))
        );
        assert_eq!(
            split_end(
                &weekly("2027-01-04", End::Until(date("2027-06-30"))),
                date("2027-02-01")
            ),
            Some(End::Until(date("2027-01-31")))
        );
        // Ending before anyway: unchanged.
        assert_eq!(
            split_end(
                &weekly("2027-01-04", End::Until(date("2027-01-20"))),
                date("2027-02-01")
            ),
            Some(End::Until(date("2027-01-20")))
        );
        // After 10 occurrences, 4 of them before: until the day before;
        // after 3, all before: unchanged.
        assert_eq!(
            split_end(&weekly("2027-01-04", End::Count(10)), date("2027-02-01")),
            Some(End::Until(date("2027-01-31")))
        );
        assert_eq!(
            split_end(&weekly("2027-01-04", End::Count(3)), date("2027-02-01")),
            Some(End::Count(3))
        );
        // From its start: nothing is left, the whole series goes.
        assert_eq!(
            split_end(&weekly("2027-01-04", End::Never), date("2027-01-04")),
            None
        );
        assert_eq!(
            split_end(&weekly("2027-01-04", End::Never), date("2026-12-01")),
            None
        );
    }

    #[test]
    fn a_split_on_a_daylight_saving_change_day_keeps_its_local_dates() {
        // Daily; split on Sunday 28 March 2027, the spring change in Paris:
        // the old series ends on Saturday 27, the new one starts on the 28th.
        let rule = Rule {
            frequency: Frequency::Daily,
            ..weekly("2027-03-20", End::Never)
        };
        let at = date("2027-03-28");
        let Some(end) = split_end(&rule, at) else {
            panic!("split")
        };
        let before = Rule { end, ..rule.clone() };
        assert_eq!(before.dates(date("2027-04-30")).last(), Some(&date("2027-03-27")));
        let Some(after) = split_rule(&rule, at) else {
            panic!("new series")
        };
        assert_eq!(
            after.dates(date("2027-03-29")),
            vec![date("2027-03-28"), date("2027-03-29")]
        );
        // The autumn change, Sunday 31 October 2027.
        let at = date("2027-10-31");
        let Some(End::Until(last)) = split_end(&before_daily(), at) else {
            panic!("split")
        };
        assert_eq!(last, date("2027-10-30"));
    }

    #[test]
    fn the_new_series_of_a_split_keeps_the_pattern_of_the_form() {
        // Weekly on Mondays (the start's day), split on Wednesday 3 February:
        // from Monday 8 February, still on Mondays.
        let Some(weekly_rule) = split_rule(&weekly("2027-01-04", End::Never), date("2027-02-03")) else {
            panic!("weekly")
        };
        assert_eq!(weekly_rule.start, date("2027-02-08"));
        assert_eq!(
            weekly_rule.dates(date("2027-02-22")),
            vec![date("2027-02-08"), date("2027-02-15"), date("2027-02-22")]
        );
        // Every two days from 1 February, split on the 4th: the 5th, not the 4th.
        let every_other = Rule {
            frequency: Frequency::Daily,
            interval: 2,
            ..weekly("2027-02-01", End::Never)
        };
        assert_eq!(
            split_rule(&every_other, date("2027-02-04")).map(|r| r.start),
            Some(date("2027-02-05"))
        );
        // Yearly on 15 March: the next anniversary.
        let yearly = Rule {
            frequency: Frequency::Yearly,
            ..weekly("2026-03-15", End::Never)
        };
        assert_eq!(
            split_rule(&yearly, date("2027-01-10")).map(|r| r.start),
            Some(date("2027-03-15"))
        );
        // After 10 occurrences, 4 before the split: 6 left; all before: none.
        let ten = weekly("2027-01-04", End::Count(10));
        assert_eq!(
            split_rule(&ten, date("2027-02-01")).map(|r| r.end),
            Some(End::Count(6))
        );
        assert_eq!(
            split_rule(&weekly("2027-01-04", End::Count(3)), date("2027-02-01")),
            None
        );
        // Ended before the split: nothing left.
        assert_eq!(
            split_rule(
                &weekly("2027-01-04", End::Until(date("2027-01-20"))),
                date("2027-02-01")
            ),
            None
        );
        // A split before the start: the form as it is.
        let later = weekly("2027-03-01", End::Never);
        assert_eq!(split_rule(&later, date("2027-02-01")), Some(later));
    }

    fn before_daily() -> Rule {
        Rule {
            frequency: Frequency::Daily,
            ..weekly("2027-10-01", End::Never)
        }
    }
}
