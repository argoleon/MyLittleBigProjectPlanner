//! The progress of an epic (specification §6, L09-US07): its tickets
//! counted by status category, with their estimates.
//!
//! - The tickets of an epic are its descendants (stories, tasks, bugs and
//!   what sits under them), sub-tasks left out: they belong to their parent,
//!   as in Jira.
//! - Only the tickets the member may see count: the caller leaves out those
//!   of projects out of sight.
//! - The share done is that of the tickets, by count; estimates are summed
//!   in story points and in hours (original estimate), whichever a board
//!   shows.

use crate::workflows::Category;

/// A ticket under an epic.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Child {
    pub category: Category,
    pub subtask: bool,
    pub points: Option<f64>,
    pub hours: Option<f64>,
}

/// The tickets of one status category.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Share {
    pub count: u32,
    pub points: f64,
    pub hours: f64,
}

impl Share {
    fn add(&mut self, child: &Child) {
        self.count += 1;
        self.points += child.points.unwrap_or(0.0);
        self.hours += child.hours.unwrap_or(0.0);
    }
}

/// How far an epic is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Progress {
    pub todo: Share,
    pub in_progress: Share,
    pub done: Share,
}

impl Progress {
    /// The progress of `children`, sub-tasks left out.
    pub fn of<'a>(children: impl IntoIterator<Item = &'a Child>) -> Self {
        let mut progress = Self::default();
        for child in children.into_iter().filter(|c| !c.subtask) {
            match child.category {
                Category::Todo => progress.todo.add(child),
                Category::InProgress => progress.in_progress.add(child),
                Category::Done => progress.done.add(child),
            }
        }
        progress
    }

    pub const fn total(&self) -> u32 {
        self.todo.count + self.in_progress.count + self.done.count
    }

    /// The share of its tickets done, in whole percent (rounded down, so
    /// that 100 means all done); 0 without tickets.
    pub fn done_percent(&self) -> u32 {
        (self.done.count * 100).checked_div(self.total()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn child(category: Category, points: Option<f64>, hours: Option<f64>) -> Child {
        Child {
            category,
            subtask: false,
            points,
            hours,
        }
    }

    #[test]
    fn ten_tickets_four_done_is_forty_percent_with_three_segments() {
        let mut children: Vec<Child> = (0..4)
            .map(|_| child(Category::Done, Some(3.0), Some(6.0)))
            .collect();
        children.extend((0..2).map(|_| child(Category::InProgress, Some(5.0), None)));
        children.extend((0..4).map(|_| child(Category::Todo, None, Some(2.5))));
        let p = Progress::of(&children);
        assert_eq!((p.todo.count, p.in_progress.count, p.done.count), (4, 2, 4));
        assert_eq!(p.total(), 10);
        assert_eq!(p.done_percent(), 40);
        assert_eq!(
            p.done,
            Share {
                count: 4,
                points: 12.0,
                hours: 24.0
            }
        );
        assert_eq!(
            p.in_progress,
            Share {
                count: 2,
                points: 10.0,
                hours: 0.0
            }
        );
        assert_eq!(p.todo.hours, 10.0);
    }

    #[test]
    fn sub_tasks_belong_to_their_parent() {
        let mut sub = child(Category::Done, Some(1.0), Some(1.0));
        sub.subtask = true;
        let p = Progress::of(&[child(Category::Todo, None, None), sub]);
        assert_eq!((p.total(), p.done.count, p.done_percent()), (1, 0, 0));
    }

    #[test]
    fn nothing_under_it_is_zero_and_all_done_is_a_hundred() {
        assert_eq!(Progress::of(&[]).done_percent(), 0);
        assert_eq!(Progress::of(&[]).total(), 0);
        let all = [
            child(Category::Done, None, None),
            child(Category::Done, None, None),
        ];
        assert_eq!(Progress::of(&all).done_percent(), 100);
        // Rounded down: 2 of 3 is 66, never 100 before the end.
        let most = [
            child(Category::Done, None, None),
            child(Category::Done, None, None),
            child(Category::Todo, None, None),
        ];
        assert_eq!(Progress::of(&most).done_percent(), 66);
    }
}
