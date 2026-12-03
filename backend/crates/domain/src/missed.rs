//! Missed occurrences of recurring series (specification §9, L11-US05).
//!
//! An occurrence is missed when its day has passed while it is still open:
//! "today" is the series' own (its time zone), so an occurrence of Monday
//! is late from Tuesday in the series' zone, whatever the server's.
//!
//! - By default it stays open, marked late from the day after its day
//!   ([`late_from`]), and its assignee is alerted once.
//! - A series set to close them ([`Missed::Close`]) closes it, as not done,
//!   once the next occurrence's day has come ([`to_close`]): its tickets
//!   are created ahead of time, so its creation alone says nothing.

use crate::dates::Date;

/// What happens to a series' missed occurrences.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Missed {
    /// It stays open, marked late, and its assignee is alerted.
    #[default]
    StayOpen,
    /// It is closed as not done when the next occurrence comes.
    Close,
}

impl Missed {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StayOpen => "stay_open",
            Self::Close => "close",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "stay_open" => Some(Self::StayOpen),
            "close" => Some(Self::Close),
            _ => None,
        }
    }
}

/// An occurrence ticket as the rule sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Occurrence {
    /// The day it takes place.
    pub date: Date,
    /// Its status is a done one.
    pub done: bool,
}

/// Whether the occurrence is late on `today` (in its series' time zone):
/// still open, its day passed.
pub fn is_late(occurrence: &Occurrence, today: Date) -> bool {
    !occurrence.done && occurrence.date < today
}

/// The first day an occurrence of `date` is late.
pub const fn late_from(date: Date) -> Date {
    date.add_days(1)
}

/// The indexes of the `occurrences` of a series closing its missed ones
/// to close on `today`: each late one followed by an occurrence whose day
/// has come (today or before).
pub fn to_close(occurrences: &[Occurrence], today: Date) -> Vec<usize> {
    occurrences
        .iter()
        .enumerate()
        .filter(|(_, o)| is_late(o, today))
        .filter(|(_, missed)| {
            occurrences
                .iter()
                .any(|next| next.date > missed.date && next.date <= today)
        })
        .map(|(index, _)| index)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> Date {
        Date::parse(text).unwrap_or_else(|| panic!("{text}"))
    }

    fn open(day: &str) -> Occurrence {
        Occurrence {
            date: date(day),
            done: false,
        }
    }

    #[test]
    fn policies_read_back_as_written() {
        for missed in [Missed::StayOpen, Missed::Close] {
            assert_eq!(Missed::parse(missed.as_str()), Some(missed));
        }
        assert_eq!(Missed::parse("drop"), None);
        assert_eq!(Missed::default(), Missed::StayOpen);
    }

    #[test]
    fn an_open_occurrence_is_late_from_the_day_after_its_day() {
        let monday = open("2027-02-01");
        assert!(!is_late(&monday, date("2027-02-01")), "on its day");
        assert!(is_late(&monday, date("2027-02-02")));
        assert_eq!(late_from(monday.date), date("2027-02-02"));
        // Done: never late.
        let done = Occurrence { done: true, ..monday };
        assert!(!is_late(&done, date("2027-03-01")));
    }

    #[test]
    fn late_follows_the_series_time_zone() {
        // Monday 23:30 in Paris is Tuesday 07:30 in Tokyo: a series of
        // Paris is not late yet, one of Tokyo is (its own "today").
        let monday = open("2027-02-01");
        let today_in_paris = date("2027-02-01");
        let today_in_tokyo = date("2027-02-02");
        assert!(!is_late(&monday, today_in_paris));
        assert!(is_late(&monday, today_in_tokyo));
        // Across the spring change (28 March 2027 in Paris), a Saturday
        // occurrence is late on the Sunday of the change.
        assert!(is_late(&open("2027-03-27"), date("2027-03-28")));
    }

    #[test]
    fn a_missed_occurrence_closes_when_the_next_one_comes() {
        // Weekly on Mondays; the first missed, the second done, the third
        // open on its day, the fourth to come.
        let occurrences = [
            open("2027-02-01"),
            Occurrence {
                done: true,
                ..open("2027-02-08")
            },
            open("2027-02-15"),
            open("2027-02-22"),
        ];
        // Between the first and the second: late, not closed yet.
        assert!(to_close(&occurrences, date("2027-02-05")).is_empty());
        // The second's day came: the first closes.
        assert_eq!(to_close(&occurrences, date("2027-02-08")), [0]);
        // On the 15th the third is on its day, not missed; on the 16th it
        // is, but the fourth has not come.
        assert_eq!(to_close(&occurrences, date("2027-02-15")), [0]);
        assert_eq!(to_close(&occurrences, date("2027-02-16")), [0]);
        assert_eq!(to_close(&occurrences, date("2027-02-22")), [0, 2]);
        // The last one never closes: nothing follows it.
        assert_eq!(
            to_close(&[open("2027-02-01")], date("2027-12-31")),
            Vec::<usize>::new()
        );
    }
}
