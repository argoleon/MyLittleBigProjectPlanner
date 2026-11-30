//! The velocity of a Scrum board (specification §6, L09-US05): what its
//! last closed sprints committed to and completed, and their average.
//!
//! - Each closed sprint keeps a snapshot (L09-US02): the estimates of the
//!   tickets in it when it started (committed), and of those done when it
//!   closed (completed), in the estimation the sprint started with.
//! - The board's estimation may have changed since (points to hours, say):
//!   a sprint estimated otherwise still shows its ticket counts, but its
//!   estimates are not comparable and stay out of the chart and the average.
//! - The average is that of the completed estimates of the comparable
//!   sprints shown.

use crate::boards::Estimation;

/// How many closed sprints velocity shows when not asked.
pub const DEFAULT_LAST: u32 = 6;
/// The most it shows.
pub const MAX_LAST: u32 = 50;

/// The number of sprints asked for, `DEFAULT_LAST` when not given; `None`
/// when outside 1 to `MAX_LAST`.
pub fn last(asked: Option<u32>) -> Option<u32> {
    let last = asked.unwrap_or(DEFAULT_LAST);
    (1..=MAX_LAST).contains(&last).then_some(last)
}

/// A closed sprint's snapshot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Closed {
    /// The estimation it started with; `None` if unknown.
    pub estimation: Option<Estimation>,
    pub committed: f64,
    pub completed: f64,
    pub committed_count: u32,
    pub completed_count: u32,
}

/// A sprint as velocity shows it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    /// Its estimates, `None` when not in the board's estimation.
    pub committed: Option<f64>,
    pub completed: Option<f64>,
    pub committed_count: u32,
    pub completed_count: u32,
}

/// The velocity of a board over some closed sprints.
#[derive(Debug, Clone, PartialEq)]
pub struct Velocity {
    /// One per sprint, in the order given.
    pub bars: Vec<Bar>,
    /// The average completed estimate of the comparable sprints, rounded to
    /// the hundredth; `None` when there are none.
    pub average: Option<f64>,
}

fn round(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// The velocity of `sprints` for a board estimated in `estimation`.
pub fn velocity(estimation: Estimation, sprints: &[Closed]) -> Velocity {
    let bars: Vec<Bar> = sprints
        .iter()
        .map(|s| {
            let comparable = s.estimation == Some(estimation);
            Bar {
                committed: comparable.then_some(s.committed),
                completed: comparable.then_some(s.completed),
                committed_count: s.committed_count,
                completed_count: s.completed_count,
            }
        })
        .collect();
    let completed: Vec<f64> = bars.iter().filter_map(|b| b.completed).collect();
    let average = if completed.is_empty() {
        None
    } else {
        let count = u32::try_from(completed.len()).unwrap_or(u32::MAX);
        Some(round(
            completed.iter().fold(0.0, |sum, value| sum + value) / f64::from(count),
        ))
    };
    Velocity { bars, average }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed(estimation: Estimation, committed: f64, completed: f64) -> Closed {
        Closed {
            estimation: Some(estimation),
            committed,
            completed,
            committed_count: 4,
            completed_count: 3,
        }
    }

    #[test]
    fn last_defaults_to_six_and_stays_between_one_and_fifty() {
        assert_eq!(last(None), Some(6));
        assert_eq!(last(Some(3)), Some(3));
        assert_eq!(last(Some(1)), Some(1));
        assert_eq!(last(Some(50)), Some(50));
        assert_eq!(last(Some(0)), None);
        assert_eq!(last(Some(51)), None);
    }

    #[test]
    fn shows_committed_and_completed_per_sprint_and_their_average() {
        let v = velocity(
            Estimation::Points,
            &[
                closed(Estimation::Points, 30.0, 28.0),
                closed(Estimation::Points, 34.0, 31.0),
                closed(Estimation::Points, 32.0, 35.0),
            ],
        );
        assert_eq!(
            v.bars
                .iter()
                .map(|b| (b.committed, b.completed))
                .collect::<Vec<_>>(),
            vec![
                (Some(30.0), Some(28.0)),
                (Some(34.0), Some(31.0)),
                (Some(32.0), Some(35.0))
            ]
        );
        assert_eq!(v.average, Some(31.33));
    }

    #[test]
    fn a_sprint_estimated_otherwise_keeps_its_counts_out_of_the_average() {
        let v = velocity(
            Estimation::Hours,
            &[
                closed(Estimation::Points, 30.0, 28.0),
                closed(Estimation::Hours, 60.0, 50.0),
                Closed {
                    estimation: None,
                    ..closed(Estimation::Hours, 1.0, 1.0)
                },
                closed(Estimation::Hours, 40.0, 45.0),
            ],
        );
        assert_eq!(
            v.bars[0],
            Bar {
                committed: None,
                completed: None,
                committed_count: 4,
                completed_count: 3
            }
        );
        assert_eq!(v.bars[2].completed, None);
        assert_eq!(v.average, Some(47.5));
    }

    #[test]
    fn no_comparable_sprint_has_no_average() {
        assert_eq!(velocity(Estimation::Points, &[]).average, None);
        let v = velocity(Estimation::Points, &[closed(Estimation::Hours, 8.0, 8.0)]);
        assert_eq!(v.bars.len(), 1);
        assert_eq!(v.average, None);
    }

    #[test]
    fn a_sprint_completing_nothing_counts_as_zero() {
        let v = velocity(
            Estimation::Points,
            &[
                closed(Estimation::Points, 20.0, 0.0),
                closed(Estimation::Points, 20.0, 10.0),
            ],
        );
        assert_eq!(v.average, Some(5.0));
    }
}
