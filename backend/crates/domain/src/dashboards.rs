//! Dashboards (specification §13, L14-US01): a member's page of gadgets.
//!
//! - A dashboard is personal: its owner alone sees, edits and deletes it
//!   (sharing comes with L14-US04).
//! - Its gadgets flow in a grid of [`COLUMNS`] columns, in order, each
//!   1 to [`COLUMNS`] columns wide and 1 to [`MAX_HEIGHT`] rows high: moving
//!   a gadget changes its place in the order, resizing it its spans.
//! - A gadget is of one [`GadgetKind`], with the settings of its kind.
//! - The dashboards page opens the one its member viewed last, else the
//!   first ([`opening`]).

use crate::validation::{FieldError, Violations};

/// Columns of the grid.
pub const COLUMNS: u8 = 4;

/// Rows a gadget spans at most.
pub const MAX_HEIGHT: u8 = 3;

/// Longest dashboard name, in characters.
pub const NAME_MAX_CHARS: usize = 100;

/// Longest gadget title, in characters.
pub const TITLE_MAX_CHARS: usize = 100;

/// Most gadgets on one dashboard.
pub const MAX_GADGETS: usize = 30;

/// Most dashboards one member owns.
pub const MAX_OWNED: usize = 50;

/// The kinds of gadget. "My tickets" comes first (L14-US01); the query,
/// agile and workload gadgets follow (L14-US02, US03).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GadgetKind {
    /// Unresolved tickets assigned to the reader: no settings.
    MyTickets,
}

impl GadgetKind {
    pub const ALL: [Self; 1] = [Self::MyTickets];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MyTickets => "my_tickets",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == raw)
    }

    /// Its size when added: `(width, height)`.
    pub const fn default_size(self) -> (u8, u8) {
        match self {
            Self::MyTickets => (2, 2),
        }
    }

    /// The query of the language a gadget of this kind runs, when it runs
    /// one of its own.
    pub const fn query(self) -> Option<&'static str> {
        match self {
            Self::MyTickets => Some(MY_TICKETS_QUERY),
        }
    }
}

/// What "My tickets" shows: unresolved tickets assigned to the reader, the
/// most urgent first.
pub const MY_TICKETS_QUERY: &str =
    "assignee = currentUser() AND statusCategory != done ORDER BY priority DESC, updated DESC";

/// A gadget's settings, as its kind reads them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GadgetSettings {
    MyTickets,
}

impl GadgetSettings {
    pub const fn kind(&self) -> GadgetKind {
        match self {
            Self::MyTickets => GadgetKind::MyTickets,
        }
    }
}

/// What a member writes of a gadget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GadgetFields<'a> {
    /// `None`: the kind's own title.
    pub title: Option<&'a str>,
    pub width: i64,
    pub height: i64,
    pub settings: &'a GadgetSettings,
}

/// Checks a dashboard's name; it is compared trimmed.
pub fn validate_name(name: &str) -> Result<(), Vec<FieldError>> {
    let mut v = Violations::new();
    check_name(&mut v, name);
    v.into_result()
}

fn check_name(v: &mut Violations, name: &str) {
    let chars = name.trim().chars().count();
    if chars == 0 {
        v.add("name", "required");
    } else if chars > NAME_MAX_CHARS {
        v.add("name", "too_long");
    }
}

/// Checks a gadget's spans, under `prefix` (`""` or `gadgets[2].`).
fn check_size(v: &mut Violations, prefix: &str, width: i64, height: i64) {
    if !(1..=i64::from(COLUMNS)).contains(&width) {
        v.add(format!("{prefix}width"), "out_of_range");
    }
    if !(1..=i64::from(MAX_HEIGHT)).contains(&height) {
        v.add(format!("{prefix}height"), "out_of_range");
    }
}

/// Checks a gadget: its title (compared trimmed, empty meaning none), its
/// spans and its settings.
pub fn validate_gadget(fields: &GadgetFields<'_>) -> Result<(), Vec<FieldError>> {
    let mut v = Violations::new();
    if let Some(title) = fields.title
        && title.trim().chars().count() > TITLE_MAX_CHARS
    {
        v.add("title", "too_long");
    }
    check_size(&mut v, "", fields.width, fields.height);
    match fields.settings {
        // Nothing to set.
        GadgetSettings::MyTickets => {}
    }
    v.into_result()
}

/// One gadget of a new layout: which, and its spans.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub gadget: u128,
    pub width: i64,
    pub height: i64,
}

/// Checks a new layout of the gadgets `current`: every one of them, once
/// each, with spans in the grid. Their order is the new order.
pub fn validate_layout(current: &[u128], layout: &[Placement]) -> Result<(), Vec<FieldError>> {
    let mut v = Violations::new();
    let mut proposed: Vec<u128> = layout.iter().map(|p| p.gadget).collect();
    proposed.sort_unstable();
    let mut existing = current.to_vec();
    existing.sort_unstable();
    if proposed != existing {
        v.add("gadgets", "mismatch");
    }
    for (i, placement) in layout.iter().enumerate() {
        check_size(
            &mut v,
            &format!("gadgets[{i}]."),
            placement.width,
            placement.height,
        );
    }
    v.into_result()
}

/// Whether the reader may change a dashboard (its name, layout and
/// gadgets): its owner.
pub const fn can_edit(is_owner: bool) -> bool {
    is_owner
}

/// Whether the reader may delete a dashboard: its owner.
pub const fn can_delete(is_owner: bool) -> bool {
    is_owner
}

/// The dashboard the dashboards page opens: the one viewed last when the
/// reader still sees it, else the first they see.
pub fn opening(last_viewed: Option<u128>, visible: &[u128]) -> Option<u128> {
    last_viewed
        .filter(|last| visible.contains(last))
        .or_else(|| visible.first().copied())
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

    fn gadget(title: Option<&str>, width: i64, height: i64) -> Result<(), Vec<FieldError>> {
        validate_gadget(&GadgetFields {
            title,
            width,
            height,
            settings: &GadgetSettings::MyTickets,
        })
    }

    #[test]
    fn kinds_have_one_spelling_a_size_in_the_grid_and_my_tickets_its_query() {
        for kind in GadgetKind::ALL {
            assert_eq!(GadgetKind::parse(kind.as_str()), Some(kind));
            let (width, height) = kind.default_size();
            assert!((1..=COLUMNS).contains(&width) && (1..=MAX_HEIGHT).contains(&height));
        }
        assert_eq!(GadgetKind::parse("My_Tickets"), None);
        assert_eq!(GadgetKind::parse("chart"), None);
        assert_eq!(GadgetSettings::MyTickets.kind(), GadgetKind::MyTickets);
        let query = GadgetKind::MyTickets.query().unwrap();
        assert!(crate::query::parse(query).is_ok(), "{query}");
        assert!(query.contains("assignee = currentUser()") && query.contains("statusCategory != done"));
    }

    #[test]
    fn a_name_is_required_and_bounded() {
        assert!(validate_name("Platform").is_ok());
        assert!(validate_name(&"x".repeat(NAME_MAX_CHARS)).is_ok());
        assert_eq!(codes(validate_name("  ")), [("name".to_owned(), "required")]);
        assert_eq!(
            codes(validate_name(&"é".repeat(NAME_MAX_CHARS + 1))),
            [("name".to_owned(), "too_long")]
        );
    }

    #[test]
    fn a_gadget_spans_the_grid_and_its_title_is_bounded() {
        assert!(gadget(None, 1, 1).is_ok());
        assert!(gadget(Some("Mine"), i64::from(COLUMNS), i64::from(MAX_HEIGHT)).is_ok());
        assert!(gadget(Some(&"x".repeat(TITLE_MAX_CHARS)), 2, 2).is_ok());
        assert_eq!(
            codes(gadget(Some(&"x".repeat(TITLE_MAX_CHARS + 1)), 0, 4)),
            [
                ("title".to_owned(), "too_long"),
                ("width".to_owned(), "out_of_range"),
                ("height".to_owned(), "out_of_range"),
            ]
        );
        assert_eq!(
            codes(gadget(None, i64::from(COLUMNS) + 1, 0)),
            [
                ("width".to_owned(), "out_of_range"),
                ("height".to_owned(), "out_of_range"),
            ]
        );
    }

    fn place(gadget: u128, width: i64, height: i64) -> Placement {
        Placement {
            gadget,
            width,
            height,
        }
    }

    #[test]
    fn a_layout_places_every_gadget_once_within_the_grid() {
        assert!(validate_layout(&[1, 2, 3], &[place(3, 4, 1), place(1, 1, 3), place(2, 2, 2)]).is_ok());
        assert!(validate_layout(&[], &[]).is_ok());
        for wrong in [
            vec![place(1, 1, 1), place(2, 1, 1)],
            vec![place(1, 1, 1), place(2, 1, 1), place(3, 1, 1), place(4, 1, 1)],
            vec![place(1, 1, 1), place(1, 1, 1), place(2, 1, 1)],
        ] {
            assert_eq!(
                codes(validate_layout(&[1, 2, 3], &wrong)),
                [("gadgets".to_owned(), "mismatch")],
                "{wrong:?}"
            );
        }
        assert_eq!(
            codes(validate_layout(&[1, 2], &[place(1, 1, 1), place(2, 5, 0)])),
            [
                ("gadgets[1].width".to_owned(), "out_of_range"),
                ("gadgets[1].height".to_owned(), "out_of_range"),
            ]
        );
    }

    #[test]
    fn the_owner_alone_edits_and_deletes() {
        assert!(can_edit(true) && can_delete(true));
        assert!(!can_edit(false) && !can_delete(false));
    }

    #[test]
    fn the_page_opens_the_last_viewed_dashboard_still_seen_else_the_first() {
        assert_eq!(opening(Some(2), &[1, 2, 3]), Some(2));
        assert_eq!(opening(Some(9), &[1, 2, 3]), Some(1), "no longer seen");
        assert_eq!(opening(None, &[4, 5]), Some(4));
        assert_eq!(opening(Some(1), &[]), None);
    }
}
