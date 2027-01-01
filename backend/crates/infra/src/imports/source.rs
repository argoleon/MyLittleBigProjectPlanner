//! The sources of imports: one reader per tool, all giving the same model.

use std::time::Duration;

use domain::import::Catalog;
use hyper::body::Incoming;

use super::docs::TicketDoc;
use super::jira::{FieldBean, Jira};
use crate::http_client::HttpClient;

/// A tool projects are imported from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Jira,
}

impl System {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Jira => "jira",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        (raw == "jira").then_some(Self::Jira)
    }

    /// The page of the ticket `key` on `site`.
    pub fn ticket_url(self, site: &str, key: &str) -> String {
        match self {
            Self::Jira => format!("{site}/browse/{key}"),
        }
    }
}

/// Why a source could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SourceError {
    /// The login or the token is refused.
    #[error("credentials refused")]
    Unauthorized,
    /// Not such a site, or a project no longer there.
    #[error("not found")]
    NotFound,
    /// An address the server may not reach.
    #[error("address not allowed")]
    Address,
    /// Too many requests: to ask again after this long.
    #[error("too many requests")]
    Busy(Option<Duration>),
    #[error("unavailable")]
    Unavailable(Option<Duration>),
    /// The page asked no longer exists: the project is read again.
    #[error("cursor expired")]
    CursorExpired,
    #[error("request refused: {0}")]
    Refused(String),
    #[error("unexpected answer: {0}")]
    Answer(String),
}

impl SourceError {
    /// A stable code, for the API and the translations. What the source
    /// answered stays in the logs: it may come from anywhere.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unauthorized => "unauthorized",
            Self::NotFound => "not_found",
            Self::Address => "address_refused",
            Self::Busy(_) => "busy",
            Self::Unavailable(_) => "unavailable",
            Self::CursorExpired | Self::Refused(_) | Self::Answer(_) => "unexpected_answer",
        }
    }

    /// Worth another try by itself, and how long the source asks to wait.
    pub const fn retry(&self) -> Option<Option<Duration>> {
        match self {
            Self::Busy(wait) | Self::Unavailable(wait) => Some(*wait),
            _ => None,
        }
    }
}

/// A project of a source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceProject {
    pub id: String,
    pub key: String,
    pub name: String,
}

/// A ticket read.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadTicket {
    pub external_id: String,
    pub external_key: String,
    pub parent_external_id: Option<String>,
    pub type_external_id: String,
    /// The number of its key.
    pub number: i32,
    pub doc: TicketDoc,
}

/// Some tickets of a project, and what they use.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub tickets: Vec<ReadTicket>,
    pub catalog: Catalog,
    /// Where the next page starts; none after the last one.
    pub next: Option<String>,
}

/// A source and the credentials to read it.
#[derive(Debug, Clone)]
pub enum Source {
    Jira(Jira),
}

/// What a source needs read once before its pages.
#[derive(Debug, Clone)]
pub enum Metadata {
    Jira(Vec<FieldBean>),
}

impl Source {
    pub fn new(system: System, http: HttpClient, site: &str, login: &str, secret: &str) -> Self {
        match system {
            System::Jira => Self::Jira(Jira::new(http, site, login, secret)),
        }
    }

    /// The name of whom it reads as: fails when the credentials do.
    pub async fn account(&self) -> Result<String, SourceError> {
        match self {
            Self::Jira(jira) => jira.account().await,
        }
    }

    pub async fn projects(&self) -> Result<Vec<SourceProject>, SourceError> {
        match self {
            Self::Jira(jira) => jira.projects().await,
        }
    }

    pub async fn metadata(&self) -> Result<Metadata, SourceError> {
        match self {
            Self::Jira(jira) => Ok(Metadata::Jira(jira.fields().await?)),
        }
    }

    /// About how many tickets the project `project` has.
    pub async fn count(&self, project: &str) -> Result<i64, SourceError> {
        match self {
            Self::Jira(jira) => jira.count(project).await,
        }
    }

    /// The tickets of the project `project` after `cursor`.
    pub async fn page(
        &self,
        project: &str,
        cursor: Option<&str>,
        metadata: &Metadata,
    ) -> Result<Page, SourceError> {
        match (self, metadata) {
            (Self::Jira(jira), Metadata::Jira(fields)) => jira.page(project, cursor, fields).await,
        }
    }

    /// The content of the file `id`, to read as it comes. `NotFound`: this
    /// file cannot be had, others may.
    pub async fn file(&self, id: &str) -> Result<Incoming, SourceError> {
        match self {
            Self::Jira(jira) => jira.file(id).await,
        }
    }
}
