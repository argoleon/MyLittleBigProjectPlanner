//! Custom themes of the internal application: colors and corners, shared by
//! an organization or kept by one account.
//!
//! - **Simple**: a main color and an optional accent; the interface derives
//!   every other color from them, light and dark, with readable contrasts.
//! - **Advanced**: each color of [`Palette`] is chosen, for the light mode
//!   and for the dark one. A palette that would not be readable is refused
//!   (RGAA 3.2 and 3.3, WCAG 1.4.3 and 1.4.11): the text needs 4.5:1 on what
//!   is behind it, the outline of fields 3:1. The surfaces of the light mode
//!   must stay light and those of the dark mode dark, so that the colors a
//!   theme does not change (errors, success, charts) stay readable too.

use crate::portal_branding::parse_color;
use crate::validation::{FieldError, Violations};

/// Longest name, in characters.
pub const NAME_MAX_CHARS: usize = 60;
/// Most themes of an organization.
pub const MAX_PER_TENANT: i64 = 50;
/// Most themes an account keeps for itself.
pub const MAX_PER_ACCOUNT: i64 = 10;

/// Contrast needed by text on its background.
pub const TEXT_CONTRAST: f64 = 4.5;
/// Contrast needed by the graphics that carry a meaning.
pub const GRAPHIC_CONTRAST: f64 = 3.0;
/// Lowest relative luminance of a surface of the light mode.
pub const LIGHT_SURFACE_MIN_LUMINANCE: f64 = 0.70;
/// Highest relative luminance of a surface of the dark mode.
pub const DARK_SURFACE_MAX_LUMINANCE: f64 = 0.08;

/// How a theme is defined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Simple,
    Advanced,
}

impl Mode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Simple => "simple",
            Self::Advanced => "advanced",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::Simple, Self::Advanced]
            .into_iter()
            .find(|m| m.as_str() == value)
    }
}

/// The corners of components.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corners {
    Round,
    Sharp,
}

impl Corners {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Round => "round",
            Self::Sharp => "sharp",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::Round, Self::Sharp]
            .into_iter()
            .find(|c| c.as_str() == value)
    }
}

/// The colors chosen for one mode of an advanced theme, `#rrggbb`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Palette {
    /// Behind the page and its cards.
    pub background: String,
    /// Menus, dialogs, table headers, board columns.
    pub panel: String,
    /// The navigation drawer.
    pub navigation: String,
    pub text: String,
    pub muted_text: String,
    /// Around fields and outlined buttons.
    pub outline: String,
    /// Buttons, links, focus.
    pub primary: String,
    pub on_primary: String,
    /// Labels and bars in the main color, softened.
    pub highlight: String,
    pub on_highlight: String,
    /// What is selected, the current page in the navigation.
    pub selection: String,
    pub on_selection: String,
    /// Badges and labels set apart from the main color.
    pub accent: String,
    pub on_accent: String,
}

impl Palette {
    /// Each color with the name of its field.
    fn named(&self) -> [(&'static str, &str); 14] {
        [
            ("background", &self.background),
            ("panel", &self.panel),
            ("navigation", &self.navigation),
            ("text", &self.text),
            ("mutedText", &self.muted_text),
            ("outline", &self.outline),
            ("primary", &self.primary),
            ("onPrimary", &self.on_primary),
            ("highlight", &self.highlight),
            ("onHighlight", &self.on_highlight),
            ("selection", &self.selection),
            ("onSelection", &self.on_selection),
            ("accent", &self.accent),
            ("onAccent", &self.on_accent),
        ]
    }

    /// The palette as stored: each color in lower case.
    fn normalized(&self) -> Self {
        let color = |value: &String| parse_color(value).unwrap_or_else(|| value.clone());
        Self {
            background: color(&self.background),
            panel: color(&self.panel),
            navigation: color(&self.navigation),
            text: color(&self.text),
            muted_text: color(&self.muted_text),
            outline: color(&self.outline),
            primary: color(&self.primary),
            on_primary: color(&self.on_primary),
            highlight: color(&self.highlight),
            on_highlight: color(&self.on_highlight),
            selection: color(&self.selection),
            on_selection: color(&self.on_selection),
            accent: color(&self.accent),
            on_accent: color(&self.on_accent),
        }
    }
}

/// Both modes of an advanced theme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Palettes {
    pub light: Palette,
    pub dark: Palette,
}

/// A theme as its author writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeInput {
    pub name: String,
    pub mode: Mode,
    pub corners: Corners,
    pub primary_color: String,
    pub accent_color: Option<String>,
    /// Advanced themes only.
    pub palettes: Option<Palettes>,
}

/// What needs which contrast: (the color in front, the one behind, ratio).
/// The error is on the color in front.
const CONTRASTS: [(&str, &str, f64); 16] = [
    ("text", "background", TEXT_CONTRAST),
    ("text", "panel", TEXT_CONTRAST),
    ("text", "navigation", TEXT_CONTRAST),
    ("mutedText", "background", TEXT_CONTRAST),
    ("mutedText", "panel", TEXT_CONTRAST),
    ("mutedText", "navigation", TEXT_CONTRAST),
    ("primary", "background", TEXT_CONTRAST),
    ("primary", "panel", TEXT_CONTRAST),
    ("primary", "navigation", TEXT_CONTRAST),
    ("outline", "background", GRAPHIC_CONTRAST),
    ("outline", "panel", GRAPHIC_CONTRAST),
    ("onPrimary", "primary", TEXT_CONTRAST),
    ("onHighlight", "highlight", TEXT_CONTRAST),
    ("onSelection", "selection", TEXT_CONTRAST),
    ("onAccent", "accent", TEXT_CONTRAST),
    // The progress of a Gantt bar on the bar itself.
    ("highlight", "primary", GRAPHIC_CONTRAST),
];

/// The relative luminance of the color `hex` (WCAG 2.1), if it is one.
pub fn luminance(hex: &str) -> Option<f64> {
    let hex = parse_color(hex)?;
    let channel = |at: usize| {
        let value = f64::from(u8::from_str_radix(hex.get(at..at + 2)?, 16).ok()?) / 255.0;
        Some(if value <= 0.040_45 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        })
    };
    Some(0.2126 * channel(1)? + 0.7152 * channel(3)? + 0.0722 * channel(5)?)
}

/// The contrast ratio of two relative luminances, from 1 to 21.
fn ratio(a: f64, b: f64) -> f64 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn check_palette(v: &mut Violations, dark: bool, palette: &Palette) {
    let mode = if dark { "dark" } else { "light" };
    let mut known: Vec<(&str, f64)> = Vec::new();
    for (name, color) in palette.named() {
        match luminance(color) {
            Some(value) => known.push((name, value)),
            None => v.add(format!("colors.{mode}.{name}"), "format"),
        }
    }
    let of = |name: &str| known.iter().find(|(n, _)| *n == name).map(|(_, value)| *value);
    for surface in ["background", "panel", "navigation"] {
        match of(surface) {
            Some(value) if dark && value > DARK_SURFACE_MAX_LUMINANCE => {
                v.add(format!("colors.{mode}.{surface}"), "too_light");
            }
            Some(value) if !dark && value < LIGHT_SURFACE_MIN_LUMINANCE => {
                v.add(format!("colors.{mode}.{surface}"), "too_dark");
            }
            _ => {}
        }
    }
    let mut refused: Vec<&str> = Vec::new();
    for (front, behind, needed) in CONTRASTS {
        if let (Some(a), Some(b)) = (of(front), of(behind))
            && ratio(a, b) < needed
            && !refused.contains(&front)
        {
            refused.push(front);
            v.add(format!("colors.{mode}.{front}"), "low_contrast");
        }
    }
}

/// Checks `input`: the theme as stored (trimmed name, colors in lower case,
/// no palettes in simple mode), or every error found.
pub fn validate(input: &ThemeInput) -> Result<ThemeInput, Vec<FieldError>> {
    let mut v = Violations::new();
    let name = input.name.trim();
    if name.is_empty() {
        v.add("name", "required");
    } else if name.chars().count() > NAME_MAX_CHARS {
        v.add("name", "too_long");
    }
    let primary = parse_color(&input.primary_color);
    if primary.is_none() {
        v.add("primaryColor", "format");
    }
    let accent = input.accent_color.as_deref().map(parse_color);
    if accent == Some(None) {
        v.add("accentColor", "format");
    }
    match (input.mode, &input.palettes) {
        (Mode::Simple, None) => {}
        (Mode::Simple, Some(_)) => v.add("colors", "not_allowed"),
        (Mode::Advanced, None) => v.add("colors", "required"),
        (Mode::Advanced, Some(palettes)) => {
            check_palette(&mut v, false, &palettes.light);
            check_palette(&mut v, true, &palettes.dark);
        }
    }
    v.into_result()?;
    Ok(ThemeInput {
        name: name.to_owned(),
        mode: input.mode,
        corners: input.corners,
        primary_color: primary.unwrap_or_default(),
        accent_color: accent.flatten(),
        palettes: input.palettes.as_ref().map(|p| Palettes {
            light: p.light.normalized(),
            dark: p.dark.normalized(),
        }),
    })
}

/// The theme an organization gives to those who chose none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefaultKind {
    Standard,
    Sharp,
    /// One of its own themes.
    Organization,
}

impl DefaultKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Sharp => "sharp",
            Self::Organization => "organization",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::Standard, Self::Sharp, Self::Organization]
            .into_iter()
            .find(|k| k.as_str() == value)
    }
}

/// The theme a member chose, in one organization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChoiceKind {
    /// The organization's default, whatever it becomes.
    Default,
    Standard,
    Sharp,
    /// A theme of the organization.
    Organization,
    /// One of their own.
    Personal,
}

impl ChoiceKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Standard => "standard",
            Self::Sharp => "sharp",
            Self::Organization => "organization",
            Self::Personal => "personal",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [
            Self::Default,
            Self::Standard,
            Self::Sharp,
            Self::Organization,
            Self::Personal,
        ]
        .into_iter()
        .find(|k| k.as_str() == value)
    }

    /// Whether the choice names a theme.
    pub const fn needs_theme(self) -> bool {
        matches!(self, Self::Organization | Self::Personal)
    }
}

/// Checks that a theme is named when, and only when, the choice needs one.
pub fn validate_theme_id(needs_theme: bool, given: bool) -> Result<(), Vec<FieldError>> {
    match (needs_theme, given) {
        (true, false) => Err(vec![FieldError::new("themeId", "required")]),
        (false, true) => Err(vec![FieldError::new("themeId", "not_allowed")]),
        _ => Ok(()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn light() -> Palette {
        Palette {
            background: "#F9F9FF".into(),
            panel: "#ededf4".into(),
            navigation: "#f3f3fa".into(),
            text: "#191c20".into(),
            muted_text: "#44474e".into(),
            outline: "#74777f".into(),
            primary: "#415f91".into(),
            on_primary: "#ffffff".into(),
            highlight: "#d6e3ff".into(),
            on_highlight: "#284777".into(),
            selection: "#dae2f9".into(),
            on_selection: "#3e4759".into(),
            accent: "#fad8fd".into(),
            on_accent: "#573e5c".into(),
        }
    }

    fn dark() -> Palette {
        Palette {
            background: "#111318".into(),
            panel: "#1d2024".into(),
            navigation: "#191c20".into(),
            text: "#e2e2e9".into(),
            muted_text: "#c4c6d0".into(),
            outline: "#8e9099".into(),
            primary: "#aac7ff".into(),
            on_primary: "#0a305f".into(),
            highlight: "#284777".into(),
            on_highlight: "#d6e3ff".into(),
            selection: "#3e4759".into(),
            on_selection: "#dae2f9".into(),
            accent: "#573e5c".into(),
            on_accent: "#fad8fd".into(),
        }
    }

    fn simple() -> ThemeInput {
        ThemeInput {
            name: "  Forest ".into(),
            mode: Mode::Simple,
            corners: Corners::Round,
            primary_color: "#2E7D32".into(),
            accent_color: None,
            palettes: None,
        }
    }

    fn advanced(light: Palette, dark: Palette) -> ThemeInput {
        ThemeInput {
            mode: Mode::Advanced,
            palettes: Some(Palettes { light, dark }),
            ..simple()
        }
    }

    fn errors(input: &ThemeInput) -> Vec<(String, &'static str)> {
        validate(input)
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|e| (e.field, e.code))
            .collect()
    }

    #[test]
    fn a_simple_theme_is_stored_trimmed_and_in_lower_case() {
        let stored = validate(&ThemeInput {
            accent_color: Some("#FF8800".into()),
            ..simple()
        })
        .unwrap();
        assert_eq!(stored.name, "Forest");
        assert_eq!(stored.primary_color, "#2e7d32");
        assert_eq!(stored.accent_color.as_deref(), Some("#ff8800"));
    }

    #[test]
    fn names_and_colors_are_checked_together() {
        let input = ThemeInput {
            name: " ".into(),
            primary_color: "green".into(),
            accent_color: Some("#12".into()),
            ..simple()
        };
        assert_eq!(
            errors(&input),
            [
                ("name".to_owned(), "required"),
                ("primaryColor".to_owned(), "format"),
                ("accentColor".to_owned(), "format"),
            ]
        );
        let long = ThemeInput {
            name: "é".repeat(NAME_MAX_CHARS + 1),
            ..simple()
        };
        assert_eq!(errors(&long), [("name".to_owned(), "too_long")]);
        let limit = ThemeInput {
            name: "é".repeat(NAME_MAX_CHARS),
            ..simple()
        };
        assert!(errors(&limit).is_empty());
    }

    #[test]
    fn the_palettes_go_with_the_advanced_mode_only() {
        let with = ThemeInput {
            mode: Mode::Simple,
            ..advanced(light(), dark())
        };
        assert_eq!(errors(&with), [("colors".to_owned(), "not_allowed")]);
        let without = ThemeInput {
            mode: Mode::Advanced,
            ..simple()
        };
        assert_eq!(errors(&without), [("colors".to_owned(), "required")]);
    }

    #[test]
    fn a_readable_palette_is_accepted_and_normalized() {
        let stored = validate(&advanced(light(), dark())).unwrap();
        assert_eq!(stored.palettes.unwrap().light.background, "#f9f9ff");
    }

    #[test]
    fn unreadable_colors_are_refused_where_they_are() {
        let faint = Palette {
            text: "#aaaaaa".into(),
            on_primary: "#415f91".into(),
            outline: "#dddddd".into(),
            ..light()
        };
        assert_eq!(
            errors(&advanced(faint, dark())),
            [
                ("colors.light.text".to_owned(), "low_contrast"),
                ("colors.light.outline".to_owned(), "low_contrast"),
                ("colors.light.onPrimary".to_owned(), "low_contrast"),
            ]
        );
        let broken = Palette {
            selection: "blue".into(),
            ..dark()
        };
        assert_eq!(
            errors(&advanced(light(), broken)),
            [("colors.dark.selection".to_owned(), "format")]
        );
    }

    #[test]
    fn each_mode_keeps_its_surfaces() {
        let found = errors(&advanced(dark(), light()));
        for (field, code) in [
            ("colors.light.background", "too_dark"),
            ("colors.light.navigation", "too_dark"),
            ("colors.dark.panel", "too_light"),
        ] {
            assert!(found.contains(&(field.to_owned(), code)), "{found:?}");
        }
    }

    #[test]
    fn contrasts_follow_wcag() {
        let of = |a: &str, b: &str| ratio(luminance(a).unwrap(), luminance(b).unwrap());
        assert!((of("#000000", "#ffffff") - 21.0).abs() < 0.001);
        assert!((of("#777777", "#ffffff") - 4.478).abs() < 0.001);
        assert!((of("#767676", "#ffffff") - 4.542).abs() < 0.001);
        assert_eq!(luminance("#fff"), None);
    }

    #[test]
    fn every_contrast_names_colors_of_the_palette() {
        let palette = light();
        let names: Vec<&str> = palette.named().iter().map(|(n, _)| *n).collect();
        for (front, behind, _) in CONTRASTS {
            assert!(names.contains(&front) && names.contains(&behind));
        }
    }

    #[test]
    fn a_theme_is_named_when_needed_only() {
        assert!(validate_theme_id(true, true).is_ok());
        assert!(validate_theme_id(false, false).is_ok());
        assert_eq!(validate_theme_id(true, false).unwrap_err()[0].code, "required");
        assert_eq!(validate_theme_id(false, true).unwrap_err()[0].code, "not_allowed");
        assert!(ChoiceKind::Personal.needs_theme() && !ChoiceKind::Default.needs_theme());
    }

    #[test]
    fn stored_values_read_back() {
        for kind in ["default", "standard", "sharp", "organization", "personal"] {
            assert_eq!(ChoiceKind::parse(kind).unwrap().as_str(), kind);
        }
        for kind in ["standard", "sharp", "organization"] {
            assert_eq!(DefaultKind::parse(kind).unwrap().as_str(), kind);
        }
        for (mode, corners) in [("simple", "round"), ("advanced", "sharp")] {
            assert_eq!(Mode::parse(mode).unwrap().as_str(), mode);
            assert_eq!(Corners::parse(corners).unwrap().as_str(), corners);
        }
        assert_eq!(DefaultKind::parse("personal"), None);
    }
}
