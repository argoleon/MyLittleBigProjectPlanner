//! Counting tickets per value of a field (L14-US02): what the chart
//! gadgets show.
//!
//! - Discrete fields (status, type, people, lists…) count one bucket per
//!   value; a field holding several values (multi-select, labels, fix
//!   versions, sprints) counts the ticket once in each.
//! - Dates count per [`Period`] (day, week from Monday, month), in the
//!   member's time zone; numbers per range of a chosen width.
//! - Tickets without a value fall in an empty bucket ("None").
//! - [`shape`] keeps the `limit` biggest buckets and adds the rest up into
//!   "others"; fields with a natural order (dates, numbers, priority,
//!   statuses) keep it, the others list the biggest first.

use crate::fields::Kind;
use crate::validation::{FieldError, Violations};

use super::{Field, SystemField};

/// Fewest and most buckets a count shows before "others".
pub const MIN_LIMIT: usize = 1;
pub const MAX_LIMIT: usize = 50;
/// Buckets shown when the request does not say.
pub const DEFAULT_LIMIT: usize = 10;
/// Widest number range.
pub const MAX_WIDTH: f64 = 1e12;

/// How dates are bucketed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Day,
    /// Weeks start on Monday.
    Week,
    Month,
}

impl Period {
    pub const ALL: [Self; 3] = [Self::Day, Self::Week, Self::Month];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == raw)
    }
}

/// How a field's values make buckets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grouping {
    /// One bucket per value, the biggest first.
    Discrete,
    /// One bucket per value, in the field's own order (priority, status
    /// category, statuses, yes and no).
    Ordered,
    /// Dates, per period.
    Dated,
    /// Numbers, per range.
    Numeric,
}

impl Grouping {
    /// Whether its buckets keep their order rather than the biggest first.
    pub const fn natural_order(self) -> bool {
        !matches!(self, Self::Discrete)
    }
}

/// How the tickets are counted per value of a system field; `None`: it
/// cannot group (keys, texts, parents).
pub const fn system_grouping(field: SystemField) -> Option<Grouping> {
    match field {
        SystemField::Project
        | SystemField::Type
        | SystemField::Assignee
        | SystemField::Reporter
        | SystemField::Sprint
        | SystemField::FixVersion => Some(Grouping::Discrete),
        SystemField::Status | SystemField::StatusCategory | SystemField::Priority | SystemField::Late => {
            Some(Grouping::Ordered)
        }
        SystemField::Created | SystemField::Updated | SystemField::Due | SystemField::Start => {
            Some(Grouping::Dated)
        }
        SystemField::Key
        | SystemField::Summary
        | SystemField::Description
        | SystemField::Text
        | SystemField::Parent => None,
    }
}

/// How the tickets are counted per value of a custom field of `kind`;
/// `None`: it cannot group (texts, links).
pub const fn custom_grouping(kind: Kind) -> Option<Grouping> {
    match kind {
        Kind::SingleSelect
        | Kind::MultiSelect
        | Kind::CascadingSelect
        | Kind::User
        | Kind::Group
        | Kind::Labels => Some(Grouping::Discrete),
        Kind::Checkbox => Some(Grouping::Ordered),
        Kind::Date | Kind::DateTime => Some(Grouping::Dated),
        Kind::Number => Some(Grouping::Numeric),
        Kind::ShortText | Kind::RichText | Kind::Url | Kind::IssueLink => None,
    }
}

/// What to count tickets by, as written.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupBy {
    pub field: Field,
    /// Dates only.
    pub period: Option<Period>,
    /// Numbers only: the width of each range, from 0.
    pub width: Option<f64>,
}

/// Reads the field of a count: a system field that groups, or any custom
/// key (whose kind the tenant's configurations tell). Errors under
/// `prefix` (`groupBy.`).
pub fn parse_field(prefix: &str, name: &str) -> Result<Field, Vec<FieldError>> {
    match Field::parse(name.trim()) {
        Some(Field::System(field)) if system_grouping(field).is_none() => {
            Err(vec![FieldError::new(format!("{prefix}field"), "not_groupable")])
        }
        Some(field) => Ok(field),
        None => Err(vec![FieldError::new(format!("{prefix}field"), "unknown_field")]),
    }
}

/// Checks that `period` and `width` suit `grouping`, and the limit of
/// buckets; errors under `prefix` (`groupBy.`).
pub fn check(
    prefix: &str,
    grouping: Grouping,
    period: Option<Period>,
    width: Option<f64>,
) -> Result<(), Vec<FieldError>> {
    let mut v = Violations::new();
    match (grouping, period) {
        (Grouping::Dated, None) => v.add(format!("{prefix}period"), "required"),
        (Grouping::Dated, Some(_)) | (_, None) => {}
        (_, Some(_)) => v.add(format!("{prefix}period"), "not_allowed"),
    }
    match (grouping, width) {
        (Grouping::Numeric, None) => v.add(format!("{prefix}width"), "required"),
        (Grouping::Numeric, Some(width)) if !(width.is_finite() && width > 0.0 && width <= MAX_WIDTH) => {
            v.add(format!("{prefix}width"), "out_of_range");
        }
        (Grouping::Numeric, Some(_)) | (_, None) => {}
        (_, Some(_)) => v.add(format!("{prefix}width"), "not_allowed"),
    }
    v.into_result()
}

/// Checks a number of buckets to show.
pub fn check_limit(field: &str, limit: usize) -> Result<(), Vec<FieldError>> {
    if (MIN_LIMIT..=MAX_LIMIT).contains(&limit) {
        Ok(())
    } else {
        Err(vec![FieldError::new(field, "out_of_range")])
    }
}

/// One bucket of a count: a value (`None`: tickets without one) and how
/// many tickets hold it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bucket<T> {
    pub value: Option<T>,
    pub count: i64,
}

/// The buckets to show and what the others add up to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shaped<T> {
    pub buckets: Vec<Bucket<T>>,
    /// Tickets counted in the buckets left out (a ticket with several
    /// values counts in each).
    pub others: i64,
}

/// Keeps the `limit` biggest of `buckets` (given in the field's natural
/// order, the empty bucket anywhere) and adds the rest up. With
/// `natural_order`, they stay in that order, the empty bucket last;
/// otherwise the biggest come first, ties in the given order.
pub fn shape<T>(buckets: Vec<Bucket<T>>, limit: usize, natural_order: bool) -> Shaped<T> {
    let mut ranked: Vec<(usize, Bucket<T>)> = buckets.into_iter().enumerate().collect();
    // Biggest first; ties keep the natural order (the sort is stable).
    ranked.sort_by_key(|(_, bucket)| std::cmp::Reverse(bucket.count));
    let others = ranked.iter().skip(limit).map(|(_, b)| b.count).sum();
    ranked.truncate(limit);
    if natural_order {
        ranked.sort_by_key(|(index, bucket)| (bucket.value.is_none(), *index));
    }
    Shaped {
        buckets: ranked.into_iter().map(|(_, bucket)| bucket).collect(),
        others,
    }
}

/// The lower bound of the range of `width` that holds `value`: ranges
/// start at multiples of the width (`[10, 20)` for 12 by 10).
pub fn range_start(value: f64, width: f64) -> f64 {
    (value / width).floor() * width
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(result: Result<(), Vec<FieldError>>) -> Vec<(String, &'static str)> {
        result
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|e| (e.field, e.code))
            .collect()
    }

    fn bucket(value: Option<&'static str>, count: i64) -> Bucket<&'static str> {
        Bucket { value, count }
    }

    #[test]
    fn system_fields_group_by_value_period_or_not_at_all() {
        assert_eq!(system_grouping(SystemField::Assignee), Some(Grouping::Discrete));
        assert_eq!(system_grouping(SystemField::Sprint), Some(Grouping::Discrete));
        assert_eq!(system_grouping(SystemField::Status), Some(Grouping::Ordered));
        assert_eq!(system_grouping(SystemField::Priority), Some(Grouping::Ordered));
        assert_eq!(system_grouping(SystemField::Due), Some(Grouping::Dated));
        for field in [
            SystemField::Key,
            SystemField::Summary,
            SystemField::Description,
            SystemField::Text,
            SystemField::Parent,
        ] {
            assert_eq!(system_grouping(field), None, "{field:?}");
        }
        // Every system field is decided.
        assert_eq!(
            SystemField::ALL
                .into_iter()
                .filter(|f| system_grouping(*f).is_some())
                .count(),
            14
        );
    }

    #[test]
    fn custom_fields_group_by_their_kind() {
        assert_eq!(custom_grouping(Kind::MultiSelect), Some(Grouping::Discrete));
        assert_eq!(custom_grouping(Kind::Labels), Some(Grouping::Discrete));
        assert_eq!(custom_grouping(Kind::Checkbox), Some(Grouping::Ordered));
        assert_eq!(custom_grouping(Kind::DateTime), Some(Grouping::Dated));
        assert_eq!(custom_grouping(Kind::Number), Some(Grouping::Numeric));
        for kind in [Kind::ShortText, Kind::RichText, Kind::Url, Kind::IssueLink] {
            assert_eq!(custom_grouping(kind), None, "{kind:?}");
        }
    }

    #[test]
    fn a_field_is_read_by_name_whatever_its_case() {
        assert_eq!(
            parse_field("groupBy.", " StatusCategory "),
            Ok(Field::System(SystemField::StatusCategory))
        );
        assert_eq!(
            parse_field("groupBy.", "team"),
            Ok(Field::Custom("team".to_owned()))
        );
        assert_eq!(
            codes(parse_field("groupBy.", "summary").map(|_| ())),
            [("groupBy.field".to_owned(), "not_groupable")]
        );
        assert_eq!(
            codes(parse_field("groupBy.", "Not a key!").map(|_| ())),
            [("groupBy.field".to_owned(), "unknown_field")]
        );
    }

    #[test]
    fn dates_need_a_period_and_numbers_a_width_and_nothing_else_does() {
        assert_eq!(check("g.", Grouping::Dated, Some(Period::Week), None), Ok(()));
        assert_eq!(check("g.", Grouping::Numeric, None, Some(2.5)), Ok(()));
        assert_eq!(check("g.", Grouping::Discrete, None, None), Ok(()));
        assert_eq!(
            codes(check("g.", Grouping::Dated, None, Some(1.0))),
            [
                ("g.period".to_owned(), "required"),
                ("g.width".to_owned(), "not_allowed")
            ]
        );
        assert_eq!(
            codes(check("g.", Grouping::Ordered, Some(Period::Day), None)),
            [("g.period".to_owned(), "not_allowed")]
        );
        for width in [0.0, -1.0, f64::NAN, f64::INFINITY, MAX_WIDTH * 2.0] {
            assert_eq!(
                codes(check("g.", Grouping::Numeric, None, Some(width))),
                [("g.width".to_owned(), "out_of_range")]
            );
        }
        assert_eq!(
            codes(check("g.", Grouping::Numeric, None, None)),
            [("g.width".to_owned(), "required")]
        );
        assert_eq!(Period::parse("week"), Some(Period::Week));
        assert_eq!(Period::parse("year"), None);
    }

    #[test]
    fn the_limit_is_between_one_and_fifty() {
        assert_eq!(check_limit("limit", 1), Ok(()));
        assert_eq!(check_limit("limit", 50), Ok(()));
        assert_eq!(
            codes(check_limit("limit", 0)),
            [("limit".to_owned(), "out_of_range")]
        );
        assert_eq!(
            codes(check_limit("limit", 51)),
            [("limit".to_owned(), "out_of_range")]
        );
    }

    #[test]
    fn the_biggest_buckets_come_first_and_the_rest_add_up() {
        let buckets = vec![
            bucket(Some("ana"), 3),
            bucket(None, 5),
            bucket(Some("ben"), 7),
            bucket(Some("chloe"), 3),
            bucket(Some("dan"), 1),
        ];
        let shaped = shape(buckets, 3, false);
        assert_eq!(
            shaped.buckets,
            [bucket(Some("ben"), 7), bucket(None, 5), bucket(Some("ana"), 3)]
        );
        assert_eq!(shaped.others, 4);
    }

    #[test]
    fn ordered_fields_keep_their_order_the_empty_bucket_last() {
        let weeks = vec![
            bucket(None, 9),
            bucket(Some("2026-11-30"), 2),
            bucket(Some("2026-12-07"), 6),
            bucket(Some("2026-12-14"), 1),
            bucket(Some("2026-12-21"), 4),
        ];
        let shaped = shape(weeks, 3, true);
        assert_eq!(
            shaped.buckets,
            [
                bucket(Some("2026-12-07"), 6),
                bucket(Some("2026-12-21"), 4),
                bucket(None, 9)
            ]
        );
        assert_eq!(shaped.others, 3);
        // Room for all: nothing left over.
        let all = shape(vec![bucket(Some("a"), 1), bucket(Some("b"), 2)], 10, true);
        assert_eq!((all.buckets.len(), all.others), (2, 0));
        assert_eq!(shape(Vec::<Bucket<&str>>::new(), 5, false).buckets, []);
    }

    #[test]
    fn number_ranges_start_at_multiples_of_their_width() {
        assert_eq!(range_start(12.0, 10.0), 10.0);
        assert_eq!(range_start(10.0, 10.0), 10.0);
        assert_eq!(range_start(-0.5, 10.0), -10.0);
        assert_eq!(range_start(0.75, 0.5), 0.5);
    }
}
