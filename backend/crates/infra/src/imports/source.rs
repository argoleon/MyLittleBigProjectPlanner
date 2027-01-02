//! The sources of imports: one reader per tool, all giving the same model.

use std::time::Duration;

use time::OffsetDateTime;

use domain::import::Catalog;
use hyper::body::Incoming;

use super::docs::TicketDoc;
use super::jira::{FieldBean, Jira};
use super::openproject::{OpenProject, StatusBean};
use crate::http_client::{HttpClient, HttpError};

/// A tool projects are imported from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Jira,
    OpenProject,
}

impl System {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Jira => "jira",
            Self::OpenProject => "openproject",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        [Self::Jira, Self::OpenProject]
            .into_iter()
            .find(|system| system.as_str() == raw)
    }

    /// The page of the ticket `key` on `site`.
    pub fn ticket_url(self, site: &str, key: &str) -> String {
        match self {
            Self::Jira => format!("{site}/browse/{key}"),
            Self::OpenProject => format!("{site}/work_packages/{key}"),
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

pub(crate) fn source_error(err: HttpError) -> SourceError {
    match err {
        HttpError::Status {
            status: 401 | 403, ..
        } => SourceError::Unauthorized,
        HttpError::Status { status: 404, .. } => SourceError::NotFound,
        HttpError::Status {
            status: 429,
            retry_after,
            ..
        } => SourceError::Busy(retry_after),
        HttpError::Status {
            status: 500..,
            retry_after,
            ..
        } => SourceError::Unavailable(retry_after),
        HttpError::Status { status, body, .. } => SourceError::Refused(format!("{status}: {body}")),
        HttpError::Timeout | HttpError::Request(_) => SourceError::Unavailable(None),
        HttpError::PrivateAddress(_) | HttpError::PlainHttp(_) | HttpError::Url(_) => SourceError::Address,
        HttpError::Tls(e) | HttpError::Body(e) => SourceError::Answer(e),
    }
}

/// A numeric id (a project, a ticket, a file), as a query or a path takes
/// it: digits, nothing to escape.
pub(super) fn checked(id: &str) -> Result<&str, SourceError> {
    if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
        Ok(id)
    } else {
        Err(SourceError::NotFound)
    }
}

pub(super) fn query(pairs: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish()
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
    OpenProject(OpenProject),
}

/// What a source needs read once before its pages.
#[derive(Debug, Clone)]
pub enum Metadata {
    Jira(Vec<FieldBean>),
    OpenProject(Vec<StatusBean>),
}

impl Source {
    pub fn new(system: System, http: HttpClient, site: &str, login: &str, secret: &str) -> Self {
        match system {
            System::Jira => Self::Jira(Jira::new(http, site, login, secret)),
            System::OpenProject => Self::OpenProject(OpenProject::new(http, site, login, secret)),
        }
    }

    /// The name of whom it reads as: fails when the credentials do.
    pub async fn account(&self) -> Result<String, SourceError> {
        match self {
            Self::Jira(jira) => jira.account().await,
            Self::OpenProject(openproject) => openproject.account().await,
        }
    }

    pub async fn projects(&self) -> Result<Vec<SourceProject>, SourceError> {
        match self {
            Self::Jira(jira) => jira.projects().await,
            Self::OpenProject(openproject) => openproject.projects().await,
        }
    }

    pub async fn metadata(&self) -> Result<Metadata, SourceError> {
        match self {
            Self::Jira(jira) => Ok(Metadata::Jira(jira.fields().await?)),
            Self::OpenProject(openproject) => Ok(Metadata::OpenProject(openproject.statuses().await?)),
        }
    }

    /// About how many tickets the project `project` has, changed `since` if
    /// given.
    pub async fn count(&self, project: &str, since: Option<OffsetDateTime>) -> Result<i64, SourceError> {
        match self {
            Self::Jira(jira) => jira.count(project, since).await,
            Self::OpenProject(openproject) => openproject.count(project, since).await,
        }
    }

    /// The tickets of the project `project` after `cursor`; those changed
    /// `since` if given, and maybe some that were not.
    pub async fn page(
        &self,
        project: &str,
        cursor: Option<&str>,
        since: Option<OffsetDateTime>,
        metadata: &Metadata,
    ) -> Result<Page, SourceError> {
        match (self, metadata) {
            (Self::Jira(jira), Metadata::Jira(fields)) => jira.page(project, cursor, since, fields).await,
            (Self::OpenProject(openproject), Metadata::OpenProject(statuses)) => {
                openproject.page(project, cursor, since, statuses).await
            }
            _ => Err(SourceError::Answer("metadata of another source".to_owned())),
        }
    }

    /// The content of the file `id`, to read as it comes. `NotFound`: this
    /// file cannot be had, others may.
    pub async fn file(&self, id: &str) -> Result<Incoming, SourceError> {
        match self {
            Self::Jira(jira) => jira.file(id).await,
            Self::OpenProject(openproject) => openproject.file(id).await,
        }
    }
}
