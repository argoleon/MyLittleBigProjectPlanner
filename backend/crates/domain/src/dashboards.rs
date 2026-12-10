//! Dashboards (specification §13, L14-US01): a member's page of gadgets.
//!
//! - A dashboard belongs to its owner, who may share it (L14-US04) with
//!   members, groups, teams or the whole organization, as viewer or as
//!   editor ([`Access`]): the strongest role a reader gets wins. Editors
//!   change it and its shares; only the owner deletes it (and a tenant
//!   admin, once it is shared).
//! - Its gadgets flow in a grid of [`COLUMNS`] columns, in order, each
//!   1 to [`COLUMNS`] columns wide and 1 to [`MAX_HEIGHT`] rows high: moving
//!   a gadget changes its place in the order, resizing it its spans.
//! - A gadget is of one [`GadgetKind`], with the settings of its kind.
//! - The dashboards page opens the one its member viewed last, else the
//!   first ([`opening`]).

use crate::query::group::GroupBy;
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

/// Most shares on one dashboard.
pub const MAX_SHARES: usize = 50;

/// The kinds of gadget. "My tickets" comes first (L14-US01), then those
/// fed by a query (L14-US02), then the agile and workload gadgets
/// (L14-US03).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GadgetKind {
    /// Unresolved tickets assigned to the reader: no settings.
    MyTickets,
    /// The tickets a query finds, in chosen columns, page by page.
    FilterResults,
    /// How many tickets a query finds.
    Counter,
    /// The tickets a query finds counted per value of a field, in bars or
    /// a pie.
    Chart,
    /// The burndown of a Scrum board's active sprint.
    Burndown,
    /// A team's occupation rate per resource and week, from the current
    /// week onward.
    WorkloadHeatmap,
}

impl GadgetKind {
    pub const ALL: [Self; 6] = [
        Self::MyTickets,
        Self::FilterResults,
        Self::Counter,
        Self::Chart,
        Self::Burndown,
        Self::WorkloadHeatmap,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MyTickets => "my_tickets",
            Self::FilterResults => "filter_results",
            Self::Counter => "counter",
            Self::Chart => "chart",
            Self::Burndown => "burndown",
            Self::WorkloadHeatmap => "workload_heatmap",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == raw)
    }

    /// Its size when added: `(width, height)`.
    pub const fn default_size(self) -> (u8, u8) {
        match self {
            Self::MyTickets | Self::FilterResults | Self::Chart | Self::Burndown | Self::WorkloadHeatmap => {
                (2, 2)
            }
            Self::Counter => (1, 1),
        }
    }

    /// The query of the language a gadget of this kind runs, when the kind
    /// sets it (the others take theirs from their settings).
    pub const fn query(self) -> Option<&'static str> {
        match self {
            Self::MyTickets => Some(MY_TICKETS_QUERY),
            Self::FilterResults | Self::Counter | Self::Chart | Self::Burndown | Self::WorkloadHeatmap => {
                None
            }
        }
    }
}

/// What "My tickets" shows: unresolved tickets assigned to the reader, the
/// most urgent first.
pub const MY_TICKETS_QUERY: &str =
    "assignee = currentUser() AND statusCategory != done ORDER BY priority DESC, updated DESC";

/// Where a gadget's tickets come from: a query of its own, or a saved
/// filter it follows (edited, the gadget follows; gone or no longer shared
/// with the reader, the gadget says so).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Query(String),
    Filter(u128),
}

/// A column of the filter results gadget: a field of the search results.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Key,
    Summary,
    Type,
    Status,
    Priority,
    Assignee,
    Reporter,
    Project,
    DueDate,
    StartDate,
    CreatedAt,
    UpdatedAt,
}

impl Column {
    pub const ALL: [Self; 12] = [
        Self::Key,
        Self::Summary,
        Self::Type,
        Self::Status,
        Self::Priority,
        Self::Assignee,
        Self::Reporter,
        Self::Project,
        Self::DueDate,
        Self::StartDate,
        Self::CreatedAt,
        Self::UpdatedAt,
    ];

    /// Its name, that of the search result field.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Key => "key",
            Self::Summary => "summary",
            Self::Type => "type",
            Self::Status => "status",
            Self::Priority => "priority",
            Self::Assignee => "assignee",
            Self::Reporter => "reporter",
            Self::Project => "project",
            Self::DueDate => "dueDate",
            Self::StartDate => "startDate",
            Self::CreatedAt => "createdAt",
            Self::UpdatedAt => "updatedAt",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == raw)
    }
}

/// The columns a filter results gadget shows when its settings name none.
pub const DEFAULT_COLUMNS: [Column; 4] = [Column::Key, Column::Summary, Column::Status, Column::Assignee];

/// Most columns of a filter results gadget.
pub const MAX_COLUMNS: usize = 8;

/// Rows per page a filter results gadget may show.
pub const PAGE_SIZES: [i64; 3] = [5, 10, 20];

/// Rows per page by default.
pub const DEFAULT_PAGE_SIZE: i64 = 10;

/// How a chart draws its counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartType {
    Bar,
    Pie,
}

impl ChartType {
    pub const ALL: [Self; 2] = [Self::Bar, Self::Pie];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bar => "bar",
            Self::Pie => "pie",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == raw)
    }
}

/// Values a chart shows at least and at most before "Others".
pub const CHART_MIN_VALUES: i64 = 5;
pub const CHART_MAX_VALUES: i64 = 20;

/// Values a chart shows by default.
pub const CHART_DEFAULT_VALUES: i64 = 10;

/// Weeks a workload mini-heatmap shows at least and at most, from the
/// current week onward.
pub const HEATMAP_MIN_WEEKS: i64 = 2;
pub const HEATMAP_MAX_WEEKS: i64 = 12;

/// Weeks a workload mini-heatmap shows by default.
pub const HEATMAP_DEFAULT_WEEKS: i64 = 4;

/// A gadget's settings, as its kind reads them.
#[derive(Debug, Clone, PartialEq)]
pub enum GadgetSettings {
    MyTickets,
    FilterResults {
        source: Source,
        columns: Vec<Column>,
        page_size: i64,
    },
    Counter {
        source: Source,
    },
    Chart {
        source: Source,
        chart: ChartType,
        group_by: GroupBy,
        /// Values shown before "Others".
        limit: i64,
    },
    Burndown {
        /// The Scrum board whose active sprint burns down.
        board: u128,
    },
    WorkloadHeatmap {
        team: u128,
        /// Weeks shown, the current one first.
        weeks: i64,
    },
}

impl GadgetSettings {
    pub const fn kind(&self) -> GadgetKind {
        match self {
            Self::MyTickets => GadgetKind::MyTickets,
            Self::FilterResults { .. } => GadgetKind::FilterResults,
            Self::Counter { .. } => GadgetKind::Counter,
            Self::Chart { .. } => GadgetKind::Chart,
            Self::Burndown { .. } => GadgetKind::Burndown,
            Self::WorkloadHeatmap { .. } => GadgetKind::WorkloadHeatmap,
        }
    }

    /// Where its tickets come from, for the kinds fed by a query.
    pub const fn source(&self) -> Option<&Source> {
        match self {
            Self::MyTickets | Self::Burndown { .. } | Self::WorkloadHeatmap { .. } => None,
            Self::FilterResults { source, .. } | Self::Counter { source } | Self::Chart { source, .. } => {
                Some(source)
            }
        }
    }
}

/// What a member writes of a gadget.
#[derive(Debug, Clone, PartialEq)]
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
        // Nothing to set, or checked against the tenant by the caller (the
        // board, the team).
        GadgetSettings::MyTickets | GadgetSettings::Counter { .. } | GadgetSettings::Burndown { .. } => {}
        GadgetSettings::WorkloadHeatmap { weeks, .. } => {
            if !(HEATMAP_MIN_WEEKS..=HEATMAP_MAX_WEEKS).contains(weeks) {
                v.add("settings.weeks", "out_of_range");
            }
        }
        GadgetSettings::FilterResults {
            columns, page_size, ..
        } => {
            if columns.is_empty() {
                v.add("settings.columns", "required");
            } else if columns.len() > MAX_COLUMNS {
                v.add("settings.columns", "too_many");
            }
            for (i, column) in columns.iter().enumerate() {
                if columns[..i].contains(column) {
                    v.add(format!("settings.columns[{i}]"), "duplicate");
                }
            }
            if !PAGE_SIZES.contains(page_size) {
                v.add("settings.pageSize", "not_allowed");
            }
        }
        GadgetSettings::Chart { limit, .. } => {
            if !(CHART_MIN_VALUES..=CHART_MAX_VALUES).contains(limit) {
                v.add("settings.limit", "out_of_range");
            }
        }
    }
    // The query itself is checked against the tenant by the caller.
    if let Some(Source::Query(query)) = fields.settings.source()
        && query.chars().count() > crate::query::MAX_QUERY_CHARS
    {
        v.add("settings.query", "too_long");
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

/// What a share gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ShareRole {
    /// Reads the dashboard.
    Viewer,
    /// Also renames it, changes its gadgets and its shares.
    Editor,
}

impl ShareRole {
    pub const ALL: [Self; 2] = [Self::Viewer, Self::Editor];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Editor => "editor",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == raw)
    }
}

/// Whom a share names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareTarget {
    /// One member of the tenant.
    Member,
    /// The members of a group.
    Group,
    /// The members a team's resources are, as the team changes.
    Team,
    /// Every member of the tenant.
    Organization,
}

impl ShareTarget {
    pub const ALL: [Self; 4] = [Self::Member, Self::Group, Self::Team, Self::Organization];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Member => "member",
            Self::Group => "group",
            Self::Team => "team",
            Self::Organization => "organization",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.as_str() == raw)
    }

    /// Whether the share names one of them by id (all but the organization).
    pub const fn names_one(self) -> bool {
        !matches!(self, Self::Organization)
    }
}

/// What a reader may do with a dashboard, weakest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Access {
    Viewer,
    Editor,
    Owner,
}

impl Access {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Editor => "editor",
            Self::Owner => "owner",
        }
    }
}

/// What the reader may do with a dashboard: its owner everything, else the
/// strongest role their shares give; `None`: they do not see it.
pub fn access(is_owner: bool, roles: &[ShareRole]) -> Option<Access> {
    if is_owner {
        return Some(Access::Owner);
    }
    roles.iter().max().map(|role| match role {
        ShareRole::Viewer => Access::Viewer,
        ShareRole::Editor => Access::Editor,
    })
}

/// Whether the reader may change a dashboard (its name, layout and
/// gadgets): its owner and its editors.
pub const fn can_edit(access: Access) -> bool {
    matches!(access, Access::Owner | Access::Editor)
}

/// Whether the reader may share a dashboard, change and revoke its shares:
/// its owner and its editors.
pub const fn can_share(access: Access) -> bool {
    matches!(access, Access::Owner | Access::Editor)
}

/// Whether the reader may delete a dashboard: its owner, or a tenant admin
/// who sees it once it is shared (its owner may have left).
pub const fn can_delete(access: Access, tenant_admin: bool, shared: bool) -> bool {
    matches!(access, Access::Owner) || (tenant_admin && shared)
}

/// A share as written: whom it names (`target` and its id), with what role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShareFields<'a> {
    pub target: &'a str,
    pub target_id: Option<u128>,
    pub role: &'a str,
}

/// Checks a share of a dashboard owned by `owner`: a known target, named
/// by id unless it is the organization, never the owner themselves, and a
/// known role.
pub fn validate_share(
    fields: &ShareFields<'_>,
    owner: Option<u128>,
) -> Result<(ShareTarget, ShareRole), Vec<FieldError>> {
    let mut v = Violations::new();
    let target = ShareTarget::parse(fields.target);
    match target {
        None => v.add("target", "not_allowed"),
        Some(t) if t.names_one() && fields.target_id.is_none() => v.add("targetId", "required"),
        Some(t) if !t.names_one() && fields.target_id.is_some() => v.add("targetId", "not_allowed"),
        Some(ShareTarget::Member) if fields.target_id.is_some() && fields.target_id == owner => {
            v.add("targetId", "owner");
        }
        Some(_) => {}
    }
    let role = ShareRole::parse(fields.role);
    if role.is_none() {
        v.add("role", "not_allowed");
    }
    v.into_result()?;
    target
        .zip(role)
        .ok_or_else(|| vec![FieldError::new("target", "not_allowed")])
}

/// Checks a share's new role.
pub fn validate_role(raw: &str) -> Result<ShareRole, Vec<FieldError>> {
    ShareRole::parse(raw).ok_or_else(|| vec![FieldError::new("role", "not_allowed")])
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
        assert_eq!(GadgetKind::parse("velocity"), None);
        assert_eq!(GadgetKind::parse("burndown"), Some(GadgetKind::Burndown));
        assert_eq!(
            GadgetKind::parse("workload_heatmap"),
            Some(GadgetKind::WorkloadHeatmap)
        );
        assert_eq!(GadgetSettings::MyTickets.kind(), GadgetKind::MyTickets);
        assert_eq!(GadgetKind::Counter.default_size(), (1, 1));
        assert_eq!(GadgetKind::Chart.query(), None);
        assert_eq!(GadgetKind::Burndown.query(), None);
        assert_eq!(GadgetKind::WorkloadHeatmap.default_size(), (2, 2));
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

    fn settings(settings: &GadgetSettings) -> Vec<(String, &'static str)> {
        codes(validate_gadget(&GadgetFields {
            title: None,
            width: 2,
            height: 2,
            settings,
        }))
    }

    fn list(columns: Vec<Column>, page_size: i64) -> GadgetSettings {
        GadgetSettings::FilterResults {
            source: Source::Filter(7),
            columns,
            page_size,
        }
    }

    fn chart(limit: i64) -> GadgetSettings {
        GadgetSettings::Chart {
            source: Source::Query("project = PLAT".to_owned()),
            chart: ChartType::Pie,
            group_by: GroupBy {
                field: crate::query::Field::System(crate::query::SystemField::Status),
                period: None,
                width: None,
            },
            limit,
        }
    }

    #[test]
    fn a_filter_results_gadget_shows_some_columns_once_each_and_a_page_size_offered() {
        assert_eq!(settings(&list(DEFAULT_COLUMNS.to_vec(), DEFAULT_PAGE_SIZE)), []);
        assert_eq!(settings(&list(Column::ALL[..MAX_COLUMNS].to_vec(), 20)), []);
        assert_eq!(
            settings(&list(Vec::new(), 7)),
            [
                ("settings.columns".to_owned(), "required"),
                ("settings.pageSize".to_owned(), "not_allowed"),
            ]
        );
        assert_eq!(
            settings(&list(Column::ALL.to_vec(), 5)),
            [("settings.columns".to_owned(), "too_many")]
        );
        assert_eq!(
            settings(&list(vec![Column::Key, Column::Status, Column::Key], 5)),
            [("settings.columns[2]".to_owned(), "duplicate")]
        );
        for column in Column::ALL {
            assert_eq!(Column::parse(column.as_str()), Some(column));
        }
        assert_eq!(Column::parse("due"), None);
        assert_eq!(list(Vec::new(), 5).source(), Some(&Source::Filter(7)));
    }

    #[test]
    fn a_chart_shows_five_to_twenty_values_and_queries_are_bounded() {
        assert_eq!(settings(&chart(CHART_MIN_VALUES)), []);
        assert_eq!(settings(&chart(CHART_MAX_VALUES)), []);
        assert_eq!(
            settings(&chart(4)),
            [("settings.limit".to_owned(), "out_of_range")]
        );
        assert_eq!(
            settings(&chart(21)),
            [("settings.limit".to_owned(), "out_of_range")]
        );
        assert_eq!(ChartType::parse("pie"), Some(ChartType::Pie));
        assert_eq!(ChartType::parse("line"), None);
        let long = GadgetSettings::Counter {
            source: Source::Query("x".repeat(crate::query::MAX_QUERY_CHARS + 1)),
        };
        assert_eq!(settings(&long), [("settings.query".to_owned(), "too_long")]);
        assert_eq!(long.kind(), GadgetKind::Counter);
        assert_eq!(GadgetSettings::MyTickets.source(), None);
    }

    #[test]
    fn a_mini_heatmap_shows_two_to_twelve_weeks_and_agile_gadgets_run_no_query() {
        let heatmap = |weeks| GadgetSettings::WorkloadHeatmap { team: 3, weeks };
        assert_eq!(settings(&heatmap(HEATMAP_MIN_WEEKS)), []);
        assert_eq!(settings(&heatmap(HEATMAP_DEFAULT_WEEKS)), []);
        assert_eq!(settings(&heatmap(HEATMAP_MAX_WEEKS)), []);
        for weeks in [1, 13, 0, -4] {
            assert_eq!(
                settings(&heatmap(weeks)),
                [("settings.weeks".to_owned(), "out_of_range")],
                "{weeks}"
            );
        }
        let burndown = GadgetSettings::Burndown { board: 5 };
        assert_eq!(settings(&burndown), []);
        assert_eq!(burndown.kind(), GadgetKind::Burndown);
        assert_eq!(burndown.source(), None);
        assert_eq!(heatmap(4).kind(), GadgetKind::WorkloadHeatmap);
        assert_eq!(heatmap(4).source(), None);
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
    fn the_strongest_role_wins_and_the_owner_has_them_all() {
        use ShareRole::{Editor, Viewer};
        assert_eq!(access(true, &[]), Some(Access::Owner));
        assert_eq!(access(true, &[Viewer]), Some(Access::Owner));
        assert_eq!(access(false, &[]), None, "not shared with them");
        assert_eq!(access(false, &[Viewer]), Some(Access::Viewer));
        assert_eq!(access(false, &[Viewer, Editor, Viewer]), Some(Access::Editor));
        assert_eq!(access(false, &[Editor, Viewer]), Some(Access::Editor));
    }

    #[test]
    fn editors_change_and_share_but_only_the_owner_or_an_admin_deletes() {
        assert!(can_edit(Access::Owner) && can_share(Access::Owner));
        assert!(can_edit(Access::Editor) && can_share(Access::Editor));
        assert!(!can_edit(Access::Viewer) && !can_share(Access::Viewer));
        assert!(can_delete(Access::Owner, false, false));
        assert!(can_delete(Access::Owner, false, true));
        assert!(!can_delete(Access::Editor, false, true));
        assert!(!can_delete(Access::Viewer, false, true));
        assert!(
            can_delete(Access::Viewer, true, true),
            "an admin deletes a shared one"
        );
        assert!(can_delete(Access::Editor, true, true));
    }

    #[test]
    fn a_share_names_a_known_target_with_a_known_role() {
        let share = |target, target_id, role| ShareFields {
            target,
            target_id,
            role,
        };
        assert_eq!(
            validate_share(&share("member", Some(7), "viewer"), Some(1)),
            Ok((ShareTarget::Member, ShareRole::Viewer))
        );
        assert_eq!(
            validate_share(&share("group", Some(7), "editor"), Some(1)),
            Ok((ShareTarget::Group, ShareRole::Editor))
        );
        assert_eq!(
            validate_share(&share("team", Some(7), "viewer"), None),
            Ok((ShareTarget::Team, ShareRole::Viewer))
        );
        assert_eq!(
            validate_share(&share("organization", None, "viewer"), Some(1)),
            Ok((ShareTarget::Organization, ShareRole::Viewer))
        );
        let errors = |fields| {
            validate_share(&fields, Some(1))
                .err()
                .unwrap_or_default()
                .into_iter()
                .map(|e| (e.field, e.code))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            errors(share("everyone", None, "owner")),
            [
                ("target".to_owned(), "not_allowed"),
                ("role".to_owned(), "not_allowed")
            ]
        );
        assert_eq!(
            errors(share("group", None, "viewer")),
            [("targetId".to_owned(), "required")]
        );
        assert_eq!(
            errors(share("organization", Some(7), "viewer")),
            [("targetId".to_owned(), "not_allowed")]
        );
        assert_eq!(
            errors(share("member", Some(1), "editor")),
            [("targetId".to_owned(), "owner")]
        );
        assert_eq!(
            validate_share(&share("member", Some(1), "editor"), None).map(|s| s.0),
            Ok(ShareTarget::Member)
        );
        assert_eq!(validate_role("editor"), Ok(ShareRole::Editor));
        assert_eq!(validate_role("Editor").map_err(|e| e[0].code), Err("not_allowed"));
        for role in ShareRole::ALL {
            assert_eq!(ShareRole::parse(role.as_str()), Some(role));
        }
        for target in ShareTarget::ALL {
            assert_eq!(ShareTarget::parse(target.as_str()), Some(target));
        }
    }

    #[test]
    fn the_page_opens_the_last_viewed_dashboard_still_seen_else_the_first() {
        assert_eq!(opening(Some(2), &[1, 2, 3]), Some(2));
        assert_eq!(opening(Some(9), &[1, 2, 3]), Some(1), "no longer seen");
        assert_eq!(opening(None, &[4, 5]), Some(4));
        assert_eq!(opening(Some(1), &[]), None);
    }
}
