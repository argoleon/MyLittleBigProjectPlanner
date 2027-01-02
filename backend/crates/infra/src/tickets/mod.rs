//! The operations on tickets shared by the API and the worker (L06-US08):
//! what an edit, a transition or a move does once the member may do it and
//! the ticket is locked. Callers check who acts and the ticket's version;
//! these write the ticket, its history, its watchers and its outbox events.

pub mod comments;
pub mod content;
pub mod create;
pub mod edit;
pub mod history;
pub mod links;
pub mod moves;
pub mod transition;

pub use content::{
    Content, ContentError, field_defs, ids_in, read_description, read_fields, stored_values, type_ids_of,
    unknown_references,
};

/// Whether the dates of a milestone are one day (L12-US02): the same day,
/// or one of them missing.
pub fn one_day(start: Option<time::Date>, due: Option<time::Date>) -> bool {
    !matches!((start, due), (Some(start), Some(due)) if start != due)
}
