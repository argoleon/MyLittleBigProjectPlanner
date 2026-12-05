//! The Gantt chart's rules (specification §7, L12-US02): the tickets of a
//! query grouped by project, each project once with a summary over its
//! tickets; how far a ticket and a project are; and the finish-to-start
//! dependencies read from the links between tickets.

use crate::links::LinkType;
use crate::workflows::Category;

/// The most tickets a Gantt shows: the rendering's target (5,000 rows).
pub const MAX_ROWS: usize = 5_000;

/// How far a ticket is, in whole percent: the share of its children done
/// when it has some (an epic, a story with sub-tasks), else its own status
/// category: nothing to do 0, in progress 50, done 100.
pub fn ticket_progress(own: Category, children: &[Category]) -> u8 {
    if children.is_empty() {
        return match own {
            Category::Todo => 0,
            Category::InProgress => 50,
            Category::Done => 100,
        };
    }
    let done = children.iter().filter(|c| **c == Category::Done).count();
    // Rounded down: 100 means all of them done.
    u8::try_from(done * 100 / children.len()).unwrap_or(100)
}

/// How far a project is: the share of its tickets done, as its aggregates
/// count it (`aggregates::Figures::progress_percent`); 0 without tickets.
pub fn project_progress(tickets: &[Category]) -> u8 {
    let done = tickets.iter().filter(|c| **c == Category::Done).count();
    u8::try_from((done * 100).checked_div(tickets.len()).unwrap_or(0)).unwrap_or(100)
}

/// The days a project's summary spans: from the earliest start to the
/// latest end of its tickets, a ticket with one date lasting that day;
/// none when none is dated.
pub fn summary_span<T: Ord + Copy>(
    dates: impl IntoIterator<Item = (Option<T>, Option<T>)>,
) -> Option<(T, T)> {
    dates
        .into_iter()
        .filter_map(|(start, due)| Some((start.or(due)?, due.or(start)?)))
        .fold(None, |span, (start, end)| match span {
            None => Some((start, end)),
            Some((first, last)) => Some((first.min(start), last.max(end))),
        })
}

/// The finish-to-start dependency a link between `source` and `target`
/// stands for, as (predecessor, successor): "A blocks B" and "B depends on
/// A" both mean that B starts once A is finished. Other links are none.
pub fn finish_to_start<T>(link: LinkType, source: T, target: T) -> Option<(T, T)> {
    match link {
        LinkType::Blocks => Some((source, target)),
        LinkType::DependsOn => Some((target, source)),
        LinkType::Duplicates | LinkType::RelatesTo => None,
    }
}

/// The tickets grouped by project, each project once, in the order its
/// first ticket comes (the query's order kept within each project).
pub fn group_by_project<P: PartialEq + Copy, T>(
    tickets: impl IntoIterator<Item = (P, T)>,
) -> Vec<(P, Vec<T>)> {
    let mut groups: Vec<(P, Vec<T>)> = Vec::new();
    for (project, ticket) in tickets {
        match groups.iter_mut().find(|(p, _)| *p == project) {
            Some((_, list)) => list.push(ticket),
            None => groups.push((project, vec![ticket])),
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    use Category::{Done, InProgress, Todo};

    #[test]
    fn a_ticket_without_children_is_as_far_as_its_status() {
        assert_eq!(ticket_progress(Todo, &[]), 0);
        assert_eq!(ticket_progress(InProgress, &[]), 50);
        assert_eq!(ticket_progress(Done, &[]), 100);
    }

    #[test]
    fn a_ticket_with_children_is_as_far_as_its_children() {
        assert_eq!(ticket_progress(InProgress, &[Done, Todo, InProgress, Done]), 50);
        assert_eq!(ticket_progress(Done, &[Todo]), 0);
        // Rounded down: two of three is 66 %.
        assert_eq!(ticket_progress(Todo, &[Done, Done, InProgress]), 66);
        assert_eq!(ticket_progress(Todo, &[Done, Done]), 100);
    }

    #[test]
    fn a_project_is_as_far_as_its_tickets_done() {
        assert_eq!(project_progress(&[]), 0);
        assert_eq!(project_progress(&[Done, InProgress, Todo, Todo]), 25);
        assert_eq!(project_progress(&[Done, Done, InProgress]), 66);
        assert_eq!(project_progress(&[Done]), 100);
    }

    #[test]
    fn a_summary_spans_its_dated_tickets() {
        assert_eq!(summary_span::<u32>([]), None);
        assert_eq!(summary_span::<u32>([(None, None)]), None);
        assert_eq!(
            summary_span([(Some(5), Some(9)), (None, None), (Some(2), Some(4))]),
            Some((2, 9))
        );
        // One date: that day.
        assert_eq!(summary_span([(None, Some(12)), (Some(3), None)]), Some((3, 12)));
    }

    #[test]
    fn blocks_and_depends_on_are_finish_to_start() {
        assert_eq!(finish_to_start(LinkType::Blocks, 'a', 'b'), Some(('a', 'b')));
        assert_eq!(finish_to_start(LinkType::DependsOn, 'b', 'a'), Some(('a', 'b')));
        assert_eq!(finish_to_start(LinkType::RelatesTo, 'a', 'b'), None);
        assert_eq!(finish_to_start(LinkType::Duplicates, 'a', 'b'), None);
    }

    #[test]
    fn each_project_comes_once_in_the_order_of_its_first_ticket() {
        let grouped = group_by_project([("CRM", 1), ("PLAT", 2), ("CRM", 3), ("DATA", 4), ("PLAT", 5)]);
        assert_eq!(
            grouped,
            [("CRM", vec![1, 3]), ("PLAT", vec![2, 5]), ("DATA", vec![4])]
        );
    }
}
