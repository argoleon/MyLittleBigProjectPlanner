//! Reads OpenProject (API v3) into the source-neutral model of imports: its
//! projects, then their work packages page by page, each page with its
//! relations, its time entries, its comments and its files.
//!
//! Signed in with the API token of someone: the import sees what that
//! person sees.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use domain::fields::Kind;
use domain::import::{
    Catalog, SourceChoice, SourceField, SourcePerson, SourceStatus, SourceType, SourceValue,
};
use domain::workflows::Category;
use futures_util::future::try_join_all;
use hyper::body::Incoming;
use serde::Deserialize;
use serde_json::{Value, json};
use time::format_description::well_known::{Iso8601, Rfc3339};
use time::{Date, OffsetDateTime};

use super::docs::{CommentDoc, FileDoc, LinkDoc, TicketDoc, WorkDoc, merge};
use super::markdown;
use super::source::{Page, ReadTicket, SourceError, SourceProject, checked, query, source_error};
use crate::http_client::{HttpClient, HttpError};

/// Work packages asked per page.
const PAGE: usize = 50;
/// Items asked per page of the other lists.
const LIST_PAGE: usize = 200;
/// Requests in flight at once.
const PARALLEL: usize = 4;
/// Largest answer read.
const MAX_PAGE_BYTES: usize = 32 * 1024 * 1024;
/// Most projects listed.
const MAX_LISTED: usize = 2_000;
/// Most items of a list of a page of work packages (its time entries…).
const MAX_ITEMS: usize = 50_000;
/// A parent the account does not see.
const UNDISCLOSED: &str = "undisclosed";

/// Properties read as fields, with their name when the schema gives none,
/// and their type here.
const FIELDS: &[(&str, &str, Option<Kind>)] = &[
    ("responsible", "Accountable", Some(Kind::User)),
    ("categories", "Category", Some(Kind::MultiSelect)),
    ("targetVersions", "Version", Some(Kind::MultiSelect)),
    (
        "observedInVersions",
        "Observed in versions",
        Some(Kind::MultiSelect),
    ),
    ("labels", "Labels", Some(Kind::Labels)),
    ("projectPhase", "Project phase", Some(Kind::SingleSelect)),
    ("budget", "Budget", Some(Kind::SingleSelect)),
    // The sprints of a board are not fields here: the report names it.
    ("sprint", "Sprint", None),
];

/// An OpenProject instance, read as someone.
#[derive(Debug, Clone)]
pub struct OpenProject {
    http: HttpClient,
    site: String,
    authorization: String,
    known: Arc<Mutex<Known>>,
}

/// What was asked once for a run.
#[derive(Debug, Default)]
struct Known {
    /// The emails of people, none when hidden.
    emails: BTreeMap<String, Option<String>>,
    /// The fields of a type in a project, by the id of their schema.
    schemas: BTreeMap<String, Arc<Schema>>,
}

/// The custom fields and the other properties of a type in a project.
type Schema = BTreeMap<String, PropertyBean>;

#[derive(Debug, Clone, Deserialize)]
struct PropertyBean {
    #[serde(rename = "type")]
    kind: String,
    name: String,
}

#[derive(Debug, Deserialize)]
struct Myself {
    name: String,
}

/// A status of the instance.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusBean {
    id: u64,
    name: String,
    #[serde(default)]
    is_closed: bool,
    #[serde(default)]
    is_default: bool,
    /// `to_do`, `in_progress` or `closed`, in recent versions.
    category: Option<String>,
}

impl StatusBean {
    fn category(&self) -> Category {
        match self.category.as_deref() {
            _ if self.is_closed => Category::Done,
            Some("closed") => Category::Done,
            Some("in_progress") => Category::InProgress,
            Some("to_do") => Category::Todo,
            _ if self.is_default => Category::Todo,
            _ => Category::InProgress,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Collection {
    #[serde(default)]
    total: usize,
    page_size: Option<usize>,
    #[serde(rename = "_embedded", default)]
    embedded: Elements,
}

#[derive(Debug, Default, Deserialize)]
struct Elements {
    #[serde(default)]
    elements: Vec<Value>,
}

/// What people added to a work package.
#[derive(Debug, Default)]
struct Added {
    activities: Vec<Value>,
    files: Vec<Value>,
}

/// Starts a cursor among the time entries.
const TIME: &str = "time:";

/// The filter of a date: `since`, without an end.
fn changed(since: OffsetDateTime) -> Value {
    let since = since.to_offset(time::UtcOffset::UTC);
    let (day, hour, minute) = (since.date(), since.hour(), since.minute());
    json!({"operator": "<>d", "values": [format!("{day}T{hour:02}:{minute:02}:00Z"), ""]})
}

/// The work package the time `entry` was logged on.
fn work_package_of(entry: &Value) -> Option<String> {
    link_id(entry, "entity").or_else(|| link_id(entry, "workPackage"))
}

impl OpenProject {
    /// `login` goes before the token: always `apikey` with OpenProject.
    pub fn new(http: HttpClient, site: &str, login: &str, secret: &str) -> Self {
        Self {
            http,
            site: site.trim_end_matches('/').to_owned(),
            authorization: format!("Basic {}", STANDARD.encode(format!("{login}:{secret}"))),
            known: Arc::default(),
        }
    }

    async fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T, SourceError> {
        let url = format!("{}/api/v3/{path}", self.site);
        self.http
            .get_page(&url, &self.authorization, MAX_PAGE_BYTES)
            .await
            .map_err(source_error)
    }

    /// The items of the list `path`, `most` at most. Some lists come whole,
    /// whatever the page asked.
    async fn listed(
        &self,
        path: &str,
        pairs: &[(&str, &str)],
        most: usize,
    ) -> Result<Vec<Value>, SourceError> {
        let size = LIST_PAGE.to_string();
        let mut found = Vec::new();
        for number in 1.. {
            let number = number.to_string();
            let mut all = vec![("offset", number.as_str()), ("pageSize", size.as_str())];
            all.extend(pairs);
            let page: Collection = self.get(&format!("{path}?{}", query(&all))).await?;
            let ended = page.embedded.elements.is_empty();
            found.extend(page.embedded.elements);
            if ended || found.len() >= page.total || found.len() >= most {
                break;
            }
        }
        Ok(found)
    }

    /// The name of whom it reads as.
    pub async fn account(&self) -> Result<String, SourceError> {
        Ok(self.get::<Myself>("users/me").await?.name)
    }

    /// The projects it sees, by name, without the archived ones.
    pub async fn projects(&self) -> Result<Vec<SourceProject>, SourceError> {
        let active = json!([{"active": {"operator": "=", "values": ["t"]}}]).to_string();
        let pairs = [("filters", active.as_str()), ("sortBy", r#"[["name","asc"]]"#)];
        let found = self.listed("projects", &pairs, MAX_LISTED).await?;
        Ok(found
            .iter()
            .filter_map(|project| {
                let id = project.get("id")?.as_u64()?.to_string();
                Some(SourceProject {
                    key: str_of(project, "identifier").unwrap_or(&id).to_owned(),
                    name: str_of(project, "name").unwrap_or(&id).to_owned(),
                    id,
                })
            })
            .collect())
    }

    pub async fn statuses(&self) -> Result<Vec<StatusBean>, SourceError> {
        self.listed("statuses", &[], MAX_LISTED)
            .await?
            .into_iter()
            .map(|status| serde_json::from_value(status).map_err(|e| SourceError::Answer(e.to_string())))
            .collect()
    }

    /// A page of the work packages of `project`, open or closed, changed
    /// `since` if given, without those of its subprojects.
    async fn work_packages(
        &self,
        project: &str,
        since: Option<OffsetDateTime>,
        number: usize,
        size: usize,
    ) -> Result<Collection, SourceError> {
        let (number, size) = (number.to_string(), size.to_string());
        let filters = since.map_or_else(
            || "[]".to_owned(),
            |since| json!([{"updatedAt": changed(since)}]).to_string(),
        );
        let query = query(&[
            ("filters", &filters),
            ("includeSubprojects", "false"),
            ("sortBy", r#"[["id","asc"]]"#),
            ("offset", &number),
            ("pageSize", &size),
        ]);
        self.get(&format!("projects/{}/work_packages?{query}", checked(project)?))
            .await
    }

    /// Some work packages of `project` whose time changed `since`, those of
    /// the page `number` of that time, and the cursor of the next ones:
    /// logging time on a work package does not change its date.
    async fn with_time(
        &self,
        project: &str,
        since: OffsetDateTime,
        number: usize,
    ) -> Result<(Vec<Value>, Option<String>), SourceError> {
        let filters = json!([
            {"project_id": {"operator": "=", "values": [project]}},
            {"updated_at": changed(since)},
        ])
        .to_string();
        let (at, size) = (number.to_string(), PAGE.to_string());
        let asked = query(&[
            ("offset", at.as_str()),
            ("pageSize", &size),
            ("filters", &filters),
            ("sortBy", r#"[["id","asc"]]"#),
        ]);
        let page: Collection = match self.get(&format!("time_entries?{asked}")).await {
            // Nobody logs time there, or this account may not see it.
            Err(SourceError::Unauthorized) => return Ok((Vec::new(), None)),
            page => page?,
        };
        let size = page.page_size.unwrap_or(PAGE).max(1);
        let entries = page.embedded.elements;
        let goes_on = !entries.is_empty() && number.saturating_mul(size) < page.total;
        let ids: BTreeSet<String> = entries
            .iter()
            .filter_map(work_package_of)
            .filter(|id| checked(id).is_ok())
            .collect();
        let ids: Vec<String> = ids.into_iter().collect();
        let mut read = Vec::new();
        for ids in ids.chunks(PARALLEL) {
            let found = try_join_all(ids.iter().map(|id| self.work_package(id))).await?;
            read.extend(found.into_iter().flatten());
        }
        Ok((read, goes_on.then(|| format!("{TIME}{}", number + 1))))
    }

    /// The work package `id`, if it is still there to see.
    async fn work_package(&self, id: &str) -> Result<Option<Value>, SourceError> {
        match self.get(&format!("work_packages/{id}")).await {
            Ok(ticket) => Ok(Some(ticket)),
            Err(SourceError::NotFound | SourceError::Unauthorized) => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// How many work packages the project `project` has, changed `since` if
    /// given.
    pub async fn count(&self, project: &str, since: Option<OffsetDateTime>) -> Result<i64, SourceError> {
        let total = self.work_packages(project, since, 1, 1).await?.total;
        Ok(i64::try_from(total).unwrap_or(i64::MAX))
    }

    /// The work packages of the project `project` (its id) from `cursor`:
    /// a page number, and how many there were. Fewer since, and some
    /// changed page: the project is read again.
    pub async fn page(
        &self,
        project: &str,
        cursor: Option<&str>,
        since: Option<OffsetDateTime>,
        statuses: &[StatusBean],
    ) -> Result<Page, SourceError> {
        // Once the changed ones are read, those whose time changed.
        if let (Some(number), Some(since)) = (cursor.and_then(|c| c.strip_prefix(TIME)), since) {
            let number = number.parse().map_err(|_| SourceError::CursorExpired)?;
            let (read, next) = self.with_time(project, since, number).await?;
            let mut answer = Page {
                next,
                ..Page::default()
            };
            self.complete(project, read, statuses, &mut answer).await?;
            for ticket in &mut answer.tickets {
                ticket.doc.time_changed = true;
            }
            return Ok(answer);
        }
        let (number, before) = match cursor {
            None => (1, 0),
            Some(cursor) => cursor
                .split_once(':')
                .and_then(|(number, total)| Some((number.parse().ok()?, total.parse().ok()?)))
                .ok_or(SourceError::CursorExpired)?,
        };
        let page = self.work_packages(project, since, number, PAGE).await?;
        if page.total < before {
            return Err(SourceError::CursorExpired);
        }
        let size = page.page_size.unwrap_or(PAGE).max(1);
        let read = page.embedded.elements;
        let goes_on = !read.is_empty() && number.saturating_mul(size) < page.total;
        let mut answer = Page {
            next: if goes_on {
                Some(format!("{}:{}", number + 1, page.total))
            } else {
                since.map(|_| format!("{TIME}1"))
            },
            ..Page::default()
        };
        self.complete(project, read, statuses, &mut answer).await?;
        Ok(answer)
    }

    /// Adds to `answer` those of `project` among the work packages `read`,
    /// with all that comes with them.
    async fn complete(
        &self,
        project: &str,
        read: Vec<Value>,
        statuses: &[StatusBean],
        answer: &mut Page,
    ) -> Result<(), SourceError> {
        // Those of subprojects, should the instance still give them.
        let read: Vec<Value> = read
            .into_iter()
            .filter(|ticket| link_id(ticket, "project").is_none_or(|id| id == project))
            .collect();
        if read.is_empty() {
            return Ok(());
        }
        let ids: Vec<String> = read.iter().filter_map(id_of).collect();
        let relations = self.relations(&ids).await?;
        let mut work: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        for entry in self.time_entries(&ids).await? {
            if let Some(id) = work_package_of(&entry) {
                work.entry(id).or_default().push(entry);
            }
        }
        for tickets in read.chunks(PARALLEL) {
            let added = try_join_all(tickets.iter().map(|ticket| self.added(ticket))).await?;
            for (ticket, added) in tickets.iter().zip(added) {
                let schema = self.schema(ticket).await?;
                let reading = Reading {
                    site: &self.site,
                    statuses,
                    schema: &schema,
                    relations: &relations,
                    work: id_of(ticket).and_then(|id| work.remove(&id)).unwrap_or_default(),
                    added,
                };
                let (ticket, used) = reading.ticket(ticket)?;
                merge(&mut answer.catalog, used);
                answer.tickets.push(ticket);
            }
        }
        self.fill_emails(&mut answer.catalog.people).await
    }

    async fn relations(&self, ids: &[String]) -> Result<Vec<Value>, SourceError> {
        let involved = json!([{"involved": {"operator": "=", "values": ids}}]).to_string();
        self.listed("relations", &[("filters", &involved)], MAX_ITEMS)
            .await
    }

    async fn time_entries(&self, ids: &[String]) -> Result<Vec<Value>, SourceError> {
        let recent = json!([
            {"entity_type": {"operator": "=", "values": ["WorkPackage"]}},
            {"entity_id": {"operator": "=", "values": ids}},
        ]);
        // Before entries could be of something else than a work package.
        let old = json!([{"work_package": {"operator": "=", "values": ids}}]);
        let mut answer = Ok(Vec::new());
        for filters in [recent, old] {
            let filters = filters.to_string();
            answer = self
                .listed("time_entries", &[("filters", &filters)], MAX_ITEMS)
                .await;
            if !matches!(answer, Err(SourceError::Refused(_))) {
                break;
            }
        }
        match answer {
            // Nobody logs time there, or this account may not see it.
            Err(SourceError::Unauthorized) => Ok(Vec::new()),
            answer => answer,
        }
    }

    async fn added(&self, ticket: &Value) -> Result<Added, SourceError> {
        let id = id_of(ticket).ok_or_else(|| SourceError::Answer("a work package has no id".to_owned()))?;
        Ok(Added {
            activities: self
                .listed(&format!("work_packages/{id}/activities"), &[], MAX_ITEMS)
                .await?,
            files: self
                .listed(&format!("work_packages/{id}/attachments"), &[], MAX_ITEMS)
                .await?,
        })
    }

    /// The fields of the type of `ticket` in its project.
    async fn schema(&self, ticket: &Value) -> Result<Arc<Schema>, SourceError> {
        // `/api/v3/work_packages/schemas/<project>-<type>`
        let Some(id) = link_id(ticket, "schema")
            .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
        else {
            return Ok(Arc::default());
        };
        if let Some(known) = self.known(|known| known.schemas.get(&id).cloned()) {
            return Ok(known);
        }
        let read: BTreeMap<String, Value> = self.get(&format!("work_packages/schemas/{id}")).await?;
        let schema: Arc<Schema> = Arc::new(
            read.into_iter()
                .filter_map(|(name, property)| Some((name, serde_json::from_value(property).ok()?)))
                .collect(),
        );
        self.known(|known| known.schemas.insert(id, schema.clone()));
        Ok(schema)
    }

    /// The emails of `people`, which only some accounts see.
    async fn fill_emails(&self, people: &mut [SourcePerson]) -> Result<(), SourceError> {
        let asked: BTreeSet<String> = people
            .iter()
            .filter(|p| checked(&p.id).is_ok())
            .map(|p| p.id.clone())
            .filter(|id| !self.known(|known| known.emails.contains_key(id)))
            .collect();
        let asked: Vec<String> = asked.into_iter().collect();
        for ids in asked.chunks(PARALLEL) {
            let found = try_join_all(ids.iter().map(|id| self.email(id))).await?;
            self.known(|known| known.emails.extend(ids.iter().cloned().zip(found)));
        }
        for person in people {
            person.email = self.known(|known| known.emails.get(&person.id).cloned().flatten());
        }
        Ok(())
    }

    async fn email(&self, id: &str) -> Result<Option<String>, SourceError> {
        match self.get::<Value>(&format!("users/{id}")).await {
            Ok(user) => Ok(str_of(&user, "email")
                .filter(|email| !email.trim().is_empty())
                .map(str::to_owned)),
            // A group, someone deleted, or hidden from this account.
            Err(SourceError::NotFound | SourceError::Unauthorized) => Ok(None),
            Err(err) => Err(err),
        }
    }

    fn known<T>(&self, read: impl FnOnce(&mut Known) -> T) -> T {
        read(&mut self.known.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The content of the file `id`, which the instance may keep in a
    /// storage elsewhere.
    pub async fn file(&self, id: &str) -> Result<Incoming, SourceError> {
        let url = format!("{}/api/v3/attachments/{}/content", self.site, checked(id)?);
        match self.http.get_stored_file(&url, &self.authorization).await {
            Ok(body) => Ok(body),
            // This file is refused (in quarantine, say), not the token.
            Err(HttpError::Status {
                status: 300..=399 | 400 | 403 | 410,
                ..
            }) => Err(SourceError::NotFound),
            // Nor the site, already read: where it keeps this file.
            Err(HttpError::PrivateAddress(_) | HttpError::PlainHttp(_) | HttpError::Url(_)) => {
                Err(SourceError::NotFound)
            }
            Err(err) => Err(source_error(err)),
        }
    }
}

fn str_of<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name).and_then(Value::as_str)
}

fn id_of(value: &Value) -> Option<String> {
    Some(value.get("id")?.as_u64()?.to_string())
}

fn link<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    value.get("_links")?.get(name)
}

/// The id a link leads to: what its address ends with.
fn linked_id(link: &Value) -> Option<String> {
    let href = str_of(link, "href")?;
    let id = href.rsplit(['/', ':']).next().filter(|id| !id.is_empty())?;
    Some(id.to_owned())
}

fn link_id(value: &Value, name: &str) -> Option<String> {
    linked_id(link(value, name)?)
}

fn title_of(link: &Value) -> Option<String> {
    // A link to nothing has neither.
    str_of(link, "href")?;
    str_of(link, "title")
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(str::to_owned)
}

fn person_of(link: &Value) -> Option<SourcePerson> {
    let id = linked_id(link).filter(|id| id != UNDISCLOSED)?;
    Some(SourcePerson {
        name: title_of(link).unwrap_or_else(|| id.clone()),
        email: None,
        id,
    })
}

/// The links of the property `name`, one or several.
fn links_of<'a>(value: &'a Value, name: &str) -> Vec<&'a Value> {
    match link(value, name) {
        Some(Value::Array(links)) => links.iter().collect(),
        Some(link) => vec![link],
        None => Vec::new(),
    }
}

fn time_of(value: &Value, name: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(str_of(value, name)?, &Rfc3339).ok()
}

/// The text of a formattable property (`{"format", "raw", "html"}`).
fn raw_of<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    str_of(value.get(name)?, "raw").filter(|raw| !raw.trim().is_empty())
}

/// The seconds of a duration such as `PT7H30M` or `P1DT2H`, its days of 24
/// hours as OpenProject writes them.
fn seconds_of(duration: &str) -> Option<f64> {
    let rest = duration.strip_prefix('P')?;
    let (days, hours) = rest.split_once('T').unwrap_or((rest, ""));
    let mut total = 0.0;
    for (part, units) in [
        (days, [('W', 604_800.0), ('D', 86_400.0), ('D', 86_400.0)]),
        (hours, [('H', 3_600.0), ('M', 60.0), ('S', 1.0)]),
    ] {
        let mut number = String::new();
        for c in part.chars() {
            if c.is_ascii_digit() || c == '.' {
                number.push(c);
                continue;
            }
            let (_, unit) = units.iter().find(|(name, _)| *name == c)?;
            total += number.parse::<f64>().ok()? * unit;
            number.clear();
        }
        if !number.is_empty() {
            return None;
        }
    }
    Some(total)
}

/// The type of field here for the values of type `kind` of a schema.
fn kind_of(kind: &str) -> Option<Kind> {
    let (several, kind) = match kind.strip_prefix("[]") {
        Some(kind) => (true, kind),
        None => (false, kind),
    };
    Some(match kind {
        "String" => Kind::ShortText,
        "Link" => Kind::Url,
        "Formattable" => Kind::RichText,
        "Integer" | "Float" => Kind::Number,
        "Boolean" => Kind::Checkbox,
        "Date" => Kind::Date,
        "DateTime" => Kind::DateTime,
        "CustomOption" | "Version" | "CustomField::Hierarchy::Item" if several => Kind::MultiSelect,
        "CustomOption" | "Version" | "CustomField::Hierarchy::Item" => Kind::SingleSelect,
        "User" => Kind::User,
        _ => return None,
    })
}

/// A work package, with what was read of it apart.
struct Reading<'a> {
    site: &'a str,
    statuses: &'a [StatusBean],
    schema: &'a Schema,
    /// Of its page, its own among them.
    relations: &'a [Value],
    work: Vec<Value>,
    added: Added,
}

impl Reading<'_> {
    /// The value of the property `name`, for a field of type `kind`, adding
    /// whom it names to `people`. `None`: it has none.
    fn value(
        &self,
        ticket: &Value,
        name: &str,
        kind: Option<Kind>,
        people: &mut Vec<SourcePerson>,
    ) -> Option<SourceValue> {
        let own = ticket.get(name).filter(|v| !v.is_null());
        let links = links_of(ticket, name);
        let titles = || {
            let names: Vec<String> = links.iter().filter_map(|l| title_of(l)).collect();
            (!names.is_empty()).then_some(SourceValue::Names(names))
        };
        match kind {
            Some(Kind::Checkbox) => own?.as_bool().map(SourceValue::Flag),
            Some(Kind::Number) => own?.as_f64().map(SourceValue::Number),
            Some(Kind::Date) => Some(SourceValue::Date(own?.as_str()?.to_owned())),
            Some(Kind::DateTime) => Some(SourceValue::DateTime(own?.as_str()?.to_owned())),
            Some(Kind::RichText) => {
                let text = markdown::convert(raw_of(ticket, name)?, self.site)
                    .doc
                    .plain_text();
                Some(SourceValue::Text(text))
            }
            Some(Kind::User) => {
                let found: Vec<SourcePerson> = links.iter().filter_map(|l| person_of(l)).collect();
                let ids: Vec<String> = found.iter().map(|p| p.id.clone()).collect();
                people.extend(found);
                (!ids.is_empty()).then_some(SourceValue::People(ids))
            }
            Some(kind) if kind.has_values() || kind == Kind::Labels => titles(),
            Some(_) => {
                let text = own?.as_str().filter(|t| !t.trim().is_empty())?;
                Some(SourceValue::Text(text.to_owned()))
            }
            // Something the report must name, even unread.
            None => titles()
                .is_some()
                .then(|| SourceValue::Text(String::new()))
                .or_else(|| own.map(|_| SourceValue::Text(String::new()))),
        }
    }

    fn fields(&self, ticket: &Value, used: &mut Catalog) -> BTreeMap<String, SourceValue> {
        let hours = |name: &str| {
            str_of(ticket, name)
                .and_then(seconds_of)
                .map(|seconds| SourceValue::Number(seconds / 3600.0))
        };
        let number = |name: &str| ticket.get(name).and_then(Value::as_f64).map(SourceValue::Number);
        // A milestone has one date.
        let start = str_of(ticket, "startDate").or_else(|| str_of(ticket, "date"));
        // The names the fields of a configuration have by default.
        let mut found: Vec<(String, String, Option<Kind>, Option<SourceValue>)> = [
            (
                "startDate",
                "Start date",
                Kind::Date,
                start.map(|d| SourceValue::Date(d.to_owned())),
            ),
            (
                "estimatedTime",
                "Original estimate",
                Kind::Number,
                hours("estimatedTime"),
            ),
            (
                "remainingTime",
                "Remaining work",
                Kind::Number,
                hours("remainingTime"),
            ),
            (
                "percentageDone",
                "% Complete",
                Kind::Number,
                number("percentageDone").filter(|v| *v != SourceValue::Number(0.0)),
            ),
            ("storyPoints", "Story points", Kind::Number, number("storyPoints")),
        ]
        .into_iter()
        .map(|(id, name, kind, value)| (id.to_owned(), name.to_owned(), Some(kind), value))
        .collect();
        for (id, name, kind) in FIELDS {
            // Older versions have one version and one category.
            let old = match *id {
                "targetVersions" => "version",
                "categories" => "category",
                id => id,
            };
            let value = self
                .value(ticket, id, *kind, &mut used.people)
                .or_else(|| self.value(ticket, old, *kind, &mut used.people));
            let named = self.schema.get(*id).or_else(|| self.schema.get(old));
            let name = named.map_or(*name, |p| p.name.as_str());
            found.push(((*id).to_owned(), name.to_owned(), *kind, value));
        }
        for (id, property) in self.schema.iter().filter(|(id, _)| id.starts_with("customField")) {
            let kind = kind_of(&property.kind);
            let value = self.value(ticket, id, kind, &mut used.people);
            found.push((id.clone(), property.name.trim().to_owned(), kind, value));
        }
        let mut values = BTreeMap::new();
        for (id, name, kind, value) in found {
            let Some(value) = value else { continue };
            used.fields.push(SourceField {
                id: id.clone(),
                name,
                kind,
                choices: match &value {
                    SourceValue::Names(names) if kind.is_some_and(Kind::has_values) => names
                        .iter()
                        .map(|name| SourceChoice {
                            name: name.clone(),
                            children: Vec::new(),
                        })
                        .collect(),
                    _ => Vec::new(),
                },
            });
            values.insert(id, value);
        }
        values
    }

    /// Its relations, each read from its side.
    fn links(&self, id: &str) -> Vec<LinkDoc> {
        self.relations
            .iter()
            .filter_map(|relation| {
                let (from, to) = (link_id(relation, "from")?, link_id(relation, "to")?);
                let outward = from == id;
                if !outward && to != id {
                    return None;
                }
                let other = if outward { to } else { from };
                Some(LinkDoc {
                    kind: str_of(relation, "type")?.to_owned(),
                    outward,
                    external_key: other.clone(),
                    external_id: other,
                    lag: relation
                        .get("lag")
                        .and_then(Value::as_i64)
                        .and_then(|days| i32::try_from(days).ok())
                        .unwrap_or(0),
                })
            })
            .collect()
    }

    fn comments(&self, people: &mut Vec<SourcePerson>) -> Vec<CommentDoc> {
        self.added
            .activities
            .iter()
            .filter_map(|activity| {
                let created_at = time_of(activity, "createdAt")?;
                let body = markdown::convert(raw_of(activity, "comment")?, self.site);
                if body.doc.is_empty() {
                    return None;
                }
                Some(CommentDoc {
                    external_id: id_of(activity)?,
                    author: named(activity, "user", people),
                    content: crate::rich_text::to_json(&body.doc),
                    content_html: body.doc.to_html(),
                    simplified: body.simplified,
                    // No requester sees OpenProject as a portal.
                    public: false,
                    restricted: activity.get("internal").and_then(Value::as_bool) == Some(true),
                    created_at,
                    edited_at: time_of(activity, "updatedAt").filter(|at| *at > created_at),
                })
            })
            .collect()
    }

    fn work(&self, people: &mut Vec<SourcePerson>) -> Vec<WorkDoc> {
        self.work
            .iter()
            .filter_map(|entry| {
                // One still running has no time yet.
                let seconds = str_of(entry, "hours").and_then(seconds_of)?;
                let date = Date::parse(str_of(entry, "spentOn")?, &Iso8601::DATE).ok()?;
                Some(WorkDoc {
                    external_id: id_of(entry)?,
                    author: named(entry, "user", people),
                    date,
                    #[allow(clippy::cast_possible_truncation)]
                    seconds: seconds.round() as i64,
                    comment: raw_of(entry, "comment").map(|c| c.trim().to_owned()),
                    restricted: false,
                    created_at: time_of(entry, "createdAt").unwrap_or(date.midnight().assume_utc()),
                })
            })
            .collect()
    }

    /// Its files, with those of its comments.
    fn files(&self, people: &mut Vec<SourcePerson>) -> Vec<FileDoc> {
        let of_comments = self.added.activities.iter().flat_map(|activity| {
            activity
                .get("_embedded")
                .and_then(|e| {
                    e.get("attachments")?
                        .get("_embedded")?
                        .get("elements")?
                        .as_array()
                })
                .into_iter()
                .flatten()
        });
        let mut seen = BTreeSet::new();
        self.added
            .files
            .iter()
            .chain(of_comments)
            .filter_map(|file| {
                let external_id = id_of(file)?;
                if !seen.insert(external_id.clone()) {
                    return None;
                }
                Some(FileDoc {
                    external_id,
                    author: named(file, "author", people),
                    name: str_of(file, "fileName")
                        .and_then(domain::attachments::clean_name)
                        .unwrap_or_else(|| "file".to_owned()),
                    size: file.get("fileSize").and_then(Value::as_u64).unwrap_or(0),
                    media_type: str_of(file, "contentType").map(str::to_owned),
                    created_at: time_of(file, "createdAt")?,
                })
            })
            .collect()
    }

    /// The work package `ticket`, and what it uses.
    fn ticket(&self, ticket: &Value) -> Result<(ReadTicket, Catalog), SourceError> {
        let id = id_of(ticket).unwrap_or_default();
        let missing = |what: &str| SourceError::Answer(format!("work package {id} has no {what}"));
        let mut used = Catalog::default();

        let type_id = link_id(ticket, "type").ok_or_else(|| missing("type"))?;
        let status_id = link_id(ticket, "status").ok_or_else(|| missing("status"))?;
        let title = |name: &str| link(ticket, name).and_then(title_of);
        let status = self.statuses.iter().find(|s| s.id.to_string() == status_id);
        used.types.push(SourceType {
            id: type_id.clone(),
            name: title("type").unwrap_or_else(|| type_id.clone()),
            is_subtask: false,
            statuses: vec![SourceStatus {
                id: status_id.clone(),
                name: status
                    .map(|s| s.name.clone())
                    .or_else(|| title("status"))
                    .unwrap_or_else(|| status_id.clone()),
                category: status.map_or(Category::Todo, StatusBean::category),
            }],
        });
        let priority = title("priority");
        used.priorities.extend(priority.clone());
        let reporter =
            named(ticket, "reporter", &mut used.people).or_else(|| named(ticket, "author", &mut used.people));
        let assignee = named(ticket, "assignee", &mut used.people);
        let fields = self.fields(ticket, &mut used);

        let description = raw_of(ticket, "description").map(|raw| markdown::convert(raw, self.site));
        let created_at = time_of(ticket, "createdAt").ok_or_else(|| missing("creation time"))?;
        let doc = TicketDoc {
            time_changed: false,
            summary: str_of(ticket, "subject").unwrap_or_default().to_owned(),
            status_id,
            simplified: description.as_ref().is_some_and(|d| d.simplified),
            description: description
                .filter(|d| !d.doc.is_empty())
                .map(|d| crate::rich_text::to_json(&d.doc)),
            priority,
            reporter,
            assignee,
            due_date: str_of(ticket, "dueDate")
                .or_else(|| str_of(ticket, "date"))
                .map(str::to_owned),
            created_at,
            updated_at: time_of(ticket, "updatedAt").unwrap_or(created_at),
            fields,
            links: self.links(&id),
            comments: self.comments(&mut used.people),
            work: self.work(&mut used.people),
            files: self.files(&mut used.people),
        };
        // `KEY-12` where projects number their own, the id elsewhere.
        let (external_key, number) = str_of(ticket, "displayId")
            .and_then(|key| Some((key.to_owned(), key.rsplit_once('-')?.1.parse().ok()?)))
            .or_else(|| Some((id.clone(), id.parse().ok()?)))
            .ok_or_else(|| missing("number"))?;
        Ok((
            ReadTicket {
                parent_external_id: link_id(ticket, "parent"),
                type_external_id: type_id,
                external_id: id,
                external_key,
                number,
                doc,
            },
            used,
        ))
    }
}

/// Whom the link `name` of `value` names, added to `people`.
fn named(value: &Value, name: &str, people: &mut Vec<SourcePerson>) -> Option<String> {
    let found = person_of(link(value, name)?)?;
    let id = found.id.clone();
    people.push(found);
    Some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(ticket: &Value, schema: &Schema, relations: &[Value]) -> (ReadTicket, Catalog) {
        let statuses: Vec<StatusBean> = serde_json::from_value(json!([
            {"id": 1, "name": "New", "isClosed": false, "isDefault": true},
            {"id": 7, "name": "In progress", "isClosed": false},
            {"id": 12, "name": "Closed", "isClosed": true, "category": "to_do"},
        ]))
        .unwrap();
        Reading {
            site: "https://op.test",
            statuses: &statuses,
            schema,
            relations,
            work: Vec::new(),
            added: Added::default(),
        }
        .ticket(ticket)
        .unwrap()
    }

    fn work_package(more: &Value, links: &Value) -> Value {
        let mut ticket = json!({
            "id": 42, "subject": "A", "createdAt": "2025-03-04T05:06:07.123Z",
            "_links": {
                "type": {"href": "/api/v3/types/1", "title": "Task"},
                "status": {"href": "/api/v3/statuses/7", "title": "In progress"},
                "author": {"href": "/op/api/v3/users/5", "title": "Ana"},
                "assignee": {"href": null},
                "parent": {"href": null, "title": null},
            }
        });
        for (name, value) in more.as_object().unwrap() {
            ticket[name] = value.clone();
        }
        for (name, value) in links.as_object().unwrap() {
            ticket["_links"][name] = value.clone();
        }
        ticket
    }

    #[test]
    fn durations_are_read_in_seconds() {
        for (raw, seconds) in [
            ("PT7H30M", Some(27_000.0)),
            ("P1DT2H", Some(93_600.0)),
            ("P1W", Some(604_800.0)),
            ("PT0.5H", Some(1_800.0)),
            ("PT0S", Some(0.0)),
            ("7h", None),
            ("PT7", None),
            ("P7H", None),
            ("PTH", None),
        ] {
            assert_eq!(seconds_of(raw), seconds, "{raw}");
        }
    }

    #[test]
    fn a_plain_work_package_has_only_what_it_says() {
        let (ticket, used) = read(&work_package(&json!({}), &json!({})), &Schema::new(), &[]);
        assert_eq!((ticket.external_id.as_str(), ticket.number), ("42", 42));
        assert_eq!(ticket.external_key, "42");
        assert_eq!(ticket.parent_external_id, None);
        assert_eq!(ticket.doc.assignee, None);
        // Without a reporter of its own, who wrote it.
        assert_eq!(ticket.doc.reporter.as_deref(), Some("5"));
        assert!(ticket.doc.fields.is_empty() && used.fields.is_empty());
        assert_eq!(used.types[0].statuses[0].category, Category::InProgress);
        assert!(!used.types[0].is_subtask);
    }

    #[test]
    fn keys_of_projects_that_number_their_own_are_kept() {
        let ticket = work_package(&json!({"displayId": "WEB-7"}), &json!({}));
        let (ticket, _) = read(&ticket, &Schema::new(), &[]);
        assert_eq!((ticket.external_key.as_str(), ticket.number), ("WEB-7", 7));
    }

    #[test]
    fn a_hidden_parent_is_not_forgotten() {
        let hidden =
            json!({"parent": {"href": "urn:openproject-org:api:v3:undisclosed", "title": "Undisclosed"}});
        let (ticket, _) = read(&work_package(&json!({}), &hidden), &Schema::new(), &[]);
        assert_eq!(ticket.parent_external_id.as_deref(), Some(UNDISCLOSED));
    }

    #[test]
    fn fields_are_read_by_the_types_of_their_schema() {
        let property = |kind: &str, name: &str| PropertyBean {
            kind: kind.to_owned(),
            name: name.to_owned(),
        };
        let schema = Schema::from([
            ("customField1".to_owned(), property("[]CustomOption", "Browsers")),
            ("customField2".to_owned(), property("Boolean", "Urgent")),
            ("customField3".to_owned(), property("Formattable", "Notes")),
            ("customField4".to_owned(), property("User", "Buyer")),
            ("customField5".to_owned(), property("Mystery", "Other")),
            ("customField6".to_owned(), property("Integer", "Empty")),
            ("version".to_owned(), property("Version", "Livraison")),
        ]);
        let ticket = work_package(
            &json!({"date": "2025-05-01", "estimatedTime": "PT7H30M", "percentageDone": 0,
                    "customField2": false, "customField3": {"raw": "**a**"}, "customField5": 3, "customField6": null}),
            &json!({
                "customField1": [{"href": "/api/v3/custom_options/1", "title": "Firefox"},
                                 {"href": "/api/v3/custom_options/2", "title": "Chrome"}],
                "customField4": {"href": "/api/v3/groups/9", "title": "Buyers"},
                "version": {"href": "/api/v3/versions/3", "title": "2.0"},
                "sprint": {"href": "/api/v3/sprints/3", "title": "S3"},
                "category": {"href": null},
            }),
        );
        let (ticket, used) = read(&ticket, &schema, &[]);
        let names = |n: &[&str]| SourceValue::Names(n.iter().map(|n| (*n).to_owned()).collect());
        assert_eq!(
            ticket.doc.fields,
            BTreeMap::from([
                ("startDate".to_owned(), SourceValue::Date("2025-05-01".to_owned())),
                ("estimatedTime".to_owned(), SourceValue::Number(7.5)),
                ("targetVersions".to_owned(), names(&["2.0"])),
                ("sprint".to_owned(), SourceValue::Text(String::new())),
                ("customField1".to_owned(), names(&["Firefox", "Chrome"])),
                ("customField2".to_owned(), SourceValue::Flag(false)),
                ("customField3".to_owned(), SourceValue::Text("a".to_owned())),
                (
                    "customField4".to_owned(),
                    SourceValue::People(vec!["9".to_owned()])
                ),
                ("customField5".to_owned(), SourceValue::Text(String::new())),
            ])
        );
        assert_eq!(ticket.doc.due_date.as_deref(), Some("2025-05-01"));
        let field = |id: &str| used.fields.iter().find(|f| f.id == id).unwrap();
        assert_eq!(field("targetVersions").name, "Livraison");
        assert_eq!(field("customField1").choices.len(), 2);
        assert_eq!(field("customField5").kind, None);
        assert!(used.people.iter().any(|p| p.name == "Buyers"));
    }

    #[test]
    fn a_relation_reads_from_each_side() {
        let relation = |kind: &str, from: u32, to: u32, lag: Value| {
            json!({"type": kind, "lag": lag, "_links": {
                "from": {"href": format!("/api/v3/work_packages/{from}")},
                "to": {"href": format!("/api/v3/work_packages/{to}")},
            }})
        };
        let relations = [
            relation("follows", 42, 41, json!(2)),
            relation("blocks", 40, 42, Value::Null),
            relation("relates", 1, 2, Value::Null),
        ];
        let (ticket, _) = read(&work_package(&json!({}), &json!({})), &Schema::new(), &relations);
        let read: Vec<_> = ticket
            .doc
            .links
            .iter()
            .map(|l| (l.kind.as_str(), l.outward, l.external_id.as_str(), l.lag))
            .collect();
        assert_eq!(read, [("follows", true, "41", 2), ("blocks", false, "40", 0)]);
    }

    #[test]
    fn a_date_is_filtered_in_utc_without_an_end() {
        let since = OffsetDateTime::parse("2026-03-01T01:05:59+02:00", &Rfc3339).unwrap();
        assert_eq!(
            changed(since),
            json!({"operator": "<>d", "values": ["2026-02-28T23:05:00Z", ""]})
        );
    }
}
