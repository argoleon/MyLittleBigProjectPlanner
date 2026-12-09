//! Business rules: capacity, workload, recurrences, workflows, query language.
//!
//! This crate performs no I/O and depends on no other crate, so every rule
//! can be unit-tested in isolation. `just check-domain` enforces it.

pub mod absences;
pub mod account;
pub mod aggregates;
pub mod anonymous_requests;
pub mod assignments;
pub mod attachments;
pub mod audit;
pub mod auth_policy;
pub mod availability;
pub mod boards;
pub mod bulk;
pub mod burndown;
pub mod calendars;
pub mod capacity;
pub mod captcha;
pub mod comments;
pub mod configuration;
pub mod conflicts;
pub mod dates;
pub mod dependencies;
pub mod devices;
pub mod epics;
pub mod erasure;
pub mod export;
pub mod fields;
pub mod gantt;
pub mod grants;
pub mod hierarchy;
pub mod holidays;
pub mod i18n;
pub mod idempotency;
pub mod issue_types;
pub mod issues;
pub mod jobs;
pub mod links;
pub mod members;
pub mod mfa;
pub mod migration;
pub mod missed;
pub mod notifications;
pub mod notify;
pub mod oidc;
pub mod overload;
pub mod permissions;
pub mod portal_accounts;
pub mod portals;
pub mod query;
pub mod rank;
pub mod recurrence;
pub mod recurring_load;
pub mod reference_item;
pub mod request_types;
pub mod reschedule;
pub mod resources;
pub mod rich_text;
pub mod saved_filters;
pub mod screens;
pub mod series_edit;
pub mod sprints;
pub mod teams;
pub mod tenancy;
pub mod tenant;
pub mod text_search;
pub mod time_slot;
pub mod time_tracking;
pub mod transitions;
pub mod validation;
pub mod velocity;
pub mod versions;
pub mod workflows;
pub mod workload;

/// Name of the product, shared by every service.
pub const PRODUCT_NAME: &str = "My Little Big Project Planner";
