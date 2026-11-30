//! Versions and releases of a project (specification §6, L09-US06).
//!
//! - A version belongs to a project: a name unique there whatever its
//!   case, a description, a release date (planned, then actual).
//! - It is `unreleased`, then `released`; either may be `archived` (hidden
//!   from the pickers) and unarchived back to the status it had.
//! - A ticket is to be delivered in several versions at once, as in Jira
//!   (a fix and its backport), all of its own project.
//! - Releasing a version with open tickets (status not of the `done`
//!   category) moves them to another unreleased version of the project, or
//!   leaves them in it: the release is recorded as is.
//! - Its progress counts its tickets by status category; its release notes
//!   list its done tickets grouped by type, and the others apart.

use crate::validation::{FieldError, Violations};
use crate::workflows::Category;

pub const NAME_MAX_CHARS: usize = 100;
pub const DESCRIPTION_MAX_CHARS: usize = 2000;

/// Where a version stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Unreleased,
    Released,
    Archived,
}

impl Status {
    pub const ALL: [Self; 3] = [Self::Unreleased, Self::Released, Self::Archived];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unreleased => "unreleased",
            Self::Released => "released",
            Self::Archived => "archived",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == raw)
    }

    /// The status an archived version gets back: released if it ever was.
    pub const fn unarchived(released: bool) -> Self {
        if released {
            Self::Released
        } else {
            Self::Unreleased
        }
    }
}

/// A version as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionFields<'a> {
    pub name: &'a str,
    pub description: Option<&'a str>,
}

/// Checks the name (required, 100 characters at most) and the description
/// (2,000 characters at most).
pub fn validate(fields: &VersionFields<'_>) -> Result<(), Vec<FieldError>> {
    let mut v = Violations::new();
    let name = fields.name.trim().chars().count();
    if name == 0 {
        v.add("name", "required");
    } else if name > NAME_MAX_CHARS {
        v.add("name", "too_long");
    }
    if fields
        .description
        .is_some_and(|d| d.trim().chars().count() > DESCRIPTION_MAX_CHARS)
    {
        v.add("description", "too_long");
    }
    v.into_result()
}

/// Why a version cannot be released.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseRefusal {
    /// It is released or archived already.
    NotUnreleased,
    /// The version its open tickets would go to is not another unreleased
    /// version of the same project.
    BadTarget,
}

/// A version, as far as moving tickets to it goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target<Id> {
    pub id: Id,
    pub project: Id,
    pub status: Status,
}

/// Whether the version `id` of `project`, `status`, may be released, its
/// open tickets moved to `target` if given.
pub fn check_release<Id: PartialEq + Copy>(
    id: Id,
    project: Id,
    status: Status,
    target: Option<Target<Id>>,
) -> Result<(), ReleaseRefusal> {
    if status != Status::Unreleased {
        return Err(ReleaseRefusal::NotUnreleased);
    }
    match target {
        Some(t) if t.id == id || t.project != project || t.status != Status::Unreleased => {
            Err(ReleaseRefusal::BadTarget)
        }
        _ => Ok(()),
    }
}

/// Whether a version may be unreleased: only a released one.
pub fn can_unrelease(status: Status) -> bool {
    status == Status::Released
}

/// The versions a ticket of `project` is set to: each of `project`, not
/// archived unless the ticket holds it already (`held`). The first wrong
/// one is refused.
pub fn check_fix_versions<Id: PartialEq + Copy>(
    project: Id,
    wanted: &[(Id, Id, Status)],
    held: &[Id],
) -> Result<(), FieldError> {
    for (id, of, status) in wanted {
        if *of != project {
            return Err(FieldError::new("versionIds", "not_found"));
        }
        if *status == Status::Archived && !held.contains(id) {
            return Err(FieldError::new("versionIds", "archived"));
        }
    }
    Ok(())
}

/// How many tickets of a version are in each status category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Progress {
    pub todo: u32,
    pub in_progress: u32,
    pub done: u32,
}

impl Progress {
    pub fn of(categories: impl IntoIterator<Item = Category>) -> Self {
        categories.into_iter().fold(Self::default(), |mut p, c| {
            match c {
                Category::Todo => p.todo += 1,
                Category::InProgress => p.in_progress += 1,
                Category::Done => p.done += 1,
            }
            p
        })
    }

    pub const fn total(self) -> u32 {
        self.todo + self.in_progress + self.done
    }

    /// Open tickets: not done.
    pub const fn open(self) -> u32 {
        self.todo + self.in_progress
    }
}

/// A ticket of a version, for its release notes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteTicket<Id> {
    pub id: Id,
    pub key: String,
    /// Its number in its project, to order the tickets.
    pub number: i32,
    pub summary: String,
    pub type_id: u128,
    pub done: bool,
}

/// An issue type, in the reader's language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteType {
    pub id: u128,
    pub label: String,
}

/// The done tickets of one type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteGroup<Id> {
    pub type_id: u128,
    pub label: String,
    pub tickets: Vec<NoteTicket<Id>>,
}

/// What a version delivers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notes<Id> {
    /// The done tickets by type, in the order of `types`, then those of
    /// types it lacks; each group by ticket number.
    pub groups: Vec<NoteGroup<Id>>,
    /// The tickets not done, by number.
    pub not_done: Vec<NoteTicket<Id>>,
}

/// The release notes of `tickets`, their types being `types` in the order
/// of the configuration; a type it lacks is labelled `unknown_type`.
pub fn release_notes<Id>(
    mut tickets: Vec<NoteTicket<Id>>,
    types: &[NoteType],
    unknown_type: &str,
) -> Notes<Id> {
    tickets.sort_by(|a, b| a.number.cmp(&b.number).then_with(|| a.key.cmp(&b.key)));
    let (done, not_done): (Vec<_>, Vec<_>) = tickets.into_iter().partition(|t| t.done);
    let mut groups: Vec<NoteGroup<Id>> = Vec::new();
    for ticket in done {
        if let Some(group) = groups.iter_mut().find(|g| g.type_id == ticket.type_id) {
            group.tickets.push(ticket);
        } else {
            let label = types
                .iter()
                .find(|t| t.id == ticket.type_id)
                .map_or_else(|| unknown_type.to_owned(), |t| t.label.clone());
            groups.push(NoteGroup {
                type_id: ticket.type_id,
                label,
                tickets: vec![ticket],
            });
        }
    }
    let position = |id: u128| types.iter().position(|t| t.id == id).unwrap_or(usize::MAX);
    groups.sort_by_key(|g| position(g.type_id));
    Notes { groups, not_done }
}

/// `text` with the characters Markdown reads as formatting escaped.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '|') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The release notes of the version `name` as Markdown: a heading, then a
/// section per type with its done tickets ("- PLAT-142 Summary").
pub fn markdown<Id>(name: &str, notes: &Notes<Id>) -> String {
    let mut out = format!("# {}\n", escape(name.trim()));
    for group in &notes.groups {
        out.push_str(&format!("\n## {}\n\n", escape(&group.label)));
        for ticket in &group.tickets {
            out.push_str(&format!("- {} {}\n", ticket.key, escape(ticket.summary.trim())));
        }
    }
    out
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

    #[test]
    fn a_version_needs_a_name_of_100_characters_and_a_short_description() {
        let ok = VersionFields {
            name: "2.1",
            description: Some("Identity"),
        };
        assert_eq!(validate(&ok), Ok(()));
        assert_eq!(
            codes(validate(&VersionFields {
                name: "  ",
                description: None
            })),
            [("name".to_owned(), "required")]
        );
        let long = "x".repeat(101);
        let description = "y".repeat(2001);
        assert_eq!(
            codes(validate(&VersionFields {
                name: &long,
                description: Some(&description)
            })),
            [
                ("name".to_owned(), "too_long"),
                ("description".to_owned(), "too_long")
            ]
        );
        assert_eq!(
            validate(&VersionFields {
                name: &"é".repeat(100),
                description: None
            }),
            Ok(())
        );
    }

    #[test]
    fn statuses_read_back_and_unarchive_to_what_they_were() {
        for s in Status::ALL {
            assert_eq!(Status::parse(s.as_str()), Some(s));
        }
        assert_eq!(Status::parse("planned"), None);
        assert_eq!(Status::unarchived(true), Status::Released);
        assert_eq!(Status::unarchived(false), Status::Unreleased);
    }

    #[test]
    fn only_an_unreleased_version_is_released_its_open_tickets_to_another_unreleased_one() {
        let target = |id, project, status| Some(Target { id, project, status });
        assert_eq!(check_release(1, 9, Status::Unreleased, None), Ok(()));
        assert_eq!(
            check_release(1, 9, Status::Unreleased, target(2, 9, Status::Unreleased)),
            Ok(())
        );
        assert_eq!(
            check_release(1, 9, Status::Released, None),
            Err(ReleaseRefusal::NotUnreleased)
        );
        assert_eq!(
            check_release(1, 9, Status::Archived, None),
            Err(ReleaseRefusal::NotUnreleased)
        );
        for bad in [
            target(1, 9, Status::Unreleased),
            target(2, 8, Status::Unreleased),
            target(2, 9, Status::Released),
            target(2, 9, Status::Archived),
        ] {
            assert_eq!(
                check_release(1, 9, Status::Unreleased, bad),
                Err(ReleaseRefusal::BadTarget)
            );
        }
        assert!(can_unrelease(Status::Released));
        assert!(!can_unrelease(Status::Unreleased) && !can_unrelease(Status::Archived));
    }

    #[test]
    fn a_ticket_takes_versions_of_its_project_archived_ones_only_if_held() {
        assert_eq!(
            check_fix_versions(9, &[(1, 9, Status::Unreleased), (2, 9, Status::Released)], &[]),
            Ok(())
        );
        assert_eq!(
            check_fix_versions(9, &[(1, 8, Status::Unreleased)], &[]),
            Err(FieldError::new("versionIds", "not_found"))
        );
        assert_eq!(
            check_fix_versions(9, &[(3, 9, Status::Archived)], &[]),
            Err(FieldError::new("versionIds", "archived"))
        );
        assert_eq!(check_fix_versions(9, &[(3, 9, Status::Archived)], &[3]), Ok(()));
        assert_eq!(check_fix_versions::<i32>(9, &[], &[]), Ok(()));
    }

    #[test]
    fn progress_counts_by_category() {
        let p = Progress::of([
            Category::Done,
            Category::Todo,
            Category::Done,
            Category::InProgress,
        ]);
        assert_eq!(
            p,
            Progress {
                todo: 1,
                in_progress: 1,
                done: 2
            }
        );
        assert_eq!((p.total(), p.open()), (4, 2));
        assert_eq!(Progress::of([]).total(), 0);
    }

    fn ticket(number: i32, type_id: u128, done: bool, summary: &str) -> NoteTicket<i32> {
        NoteTicket {
            id: number,
            key: format!("PLAT-{number}"),
            number,
            summary: summary.to_owned(),
            type_id,
            done,
        }
    }

    #[test]
    fn notes_group_done_tickets_by_type_in_configuration_order() {
        let types = [
            NoteType {
                id: 1,
                label: "Story".to_owned(),
            },
            NoteType {
                id: 2,
                label: "Bug".to_owned(),
            },
        ];
        let notes = release_notes(
            vec![
                ticket(151, 1, true, "MFA policy per organisation"),
                ticket(141, 2, true, "Session expiry delay"),
                ticket(142, 1, true, "Sign in with Entra ID"),
                ticket(160, 1, false, "Passkeys"),
                ticket(170, 7, true, "Old type"),
            ],
            &types,
            "Other",
        );
        let groups: Vec<(&str, Vec<&str>)> = notes
            .groups
            .iter()
            .map(|g| {
                (
                    g.label.as_str(),
                    g.tickets.iter().map(|t| t.key.as_str()).collect(),
                )
            })
            .collect();
        assert_eq!(
            groups,
            [
                ("Story", vec!["PLAT-142", "PLAT-151"]),
                ("Bug", vec!["PLAT-141"]),
                ("Other", vec!["PLAT-170"]),
            ]
        );
        assert_eq!(notes.not_done.iter().map(|t| t.number).collect::<Vec<_>>(), [160]);
        assert_eq!(
            markdown("2.1", &notes),
            "# 2.1\n\n## Story\n\n- PLAT-142 Sign in with Entra ID\n- PLAT-151 MFA policy per organisation\n\n\
             ## Bug\n\n- PLAT-141 Session expiry delay\n\n## Other\n\n- PLAT-170 Old type\n"
        );
    }

    #[test]
    fn markdown_escapes_formatting_and_an_empty_version_has_its_heading_only() {
        let notes = release_notes(vec![ticket(1, 1, true, "Fix *bold* [link](x) <b>")], &[], "Other");
        assert_eq!(
            markdown("v_2 #1", &notes),
            "# v\\_2 \\#1\n\n## Other\n\n- PLAT-1 Fix \\*bold\\* \\[link\\](x) \\<b\\>\n"
        );
        let empty: Notes<i32> = release_notes(vec![], &[], "Other");
        assert_eq!(markdown("2.2", &empty), "# 2.2\n");
    }
}
