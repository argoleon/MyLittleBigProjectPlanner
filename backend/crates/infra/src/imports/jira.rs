//! Reads Jira Cloud (REST API v3) into the source-neutral model of imports:
//! its projects, then their tickets page by page with what they use.
//!
//! Signed in with the email and an API token of someone: the import sees
//! what that person sees.

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use domain::fields::Kind;
use domain::import::{
    Catalog, SourceChoice, SourceField, SourcePerson, SourceStatus, SourceType, SourceValue,
};
use domain::workflows::Category;
use hyper::body::Incoming;
use serde::Deserialize;
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::adf;
use super::docs::{CommentDoc, FileDoc, LinkDoc, TicketDoc, WorkDoc, merge};
use super::source::{Page, ReadTicket, SourceError, SourceProject};
use crate::http_client::{HttpClient, HttpError};

/// Tickets asked per page.
const PAGE: usize = 50;
/// Largest page read.
const MAX_PAGE_BYTES: usize = 32 * 1024 * 1024;
/// Most projects listed.
const MAX_LISTED: usize = 2_000;

/// Fields read on their own, or worked out by Jira from others.
const SKIPPED: &[&str] = &[
    "summary",
    "description",
    "issuetype",
    "status",
    "statusCategory",
    "statuscategorychangedate",
    "priority",
    "assignee",
    "reporter",
    "creator",
    "duedate",
    "created",
    "updated",
    "parent",
    "subtasks",
    "issuelinks",
    "project",
    "issuekey",
    "watches",
    "votes",
    "workratio",
    "lastViewed",
    "resolutiondate",
    "progress",
    "aggregateprogress",
    "aggregatetimespent",
    "aggregatetimeestimate",
    "aggregatetimeoriginalestimate",
    "timespent",
    "timetracking",
    "thumbnail",
    "attachment",
    "comment",
    "worklog",
];
/// Kinds of custom fields that only the boards and links of Jira use.
const SKIPPED_CUSTOM: &[&str] = &[
    "gh-lexo-rank",
    "gh-epic-link",
    "gh-epic-label",
    "gh-epic-color",
    "gh-epic-status",
    "devsummarycf",
];

/// A Jira Cloud site, read as someone.
#[derive(Debug, Clone)]
pub struct Jira {
    http: HttpClient,
    site: String,
    authorization: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Myself {
    display_name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectPage {
    #[serde(default)]
    is_last: bool,
    values: Vec<ProjectBean>,
}

#[derive(Debug, Deserialize)]
struct ProjectBean {
    id: String,
    key: String,
    name: String,
}

/// A field of the site.
#[derive(Debug, Clone, Deserialize)]
pub struct FieldBean {
    id: String,
    name: String,
    schema: Option<SchemaBean>,
}

#[derive(Debug, Clone, Deserialize)]
struct SchemaBean {
    #[serde(rename = "type")]
    kind: String,
    items: Option<String>,
    custom: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchPage {
    #[serde(default)]
    issues: Vec<IssueBean>,
    next_page_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CountBean {
    count: i64,
}

#[derive(Debug, Deserialize)]
struct IssueBean {
    id: String,
    key: String,
    fields: BTreeMap<String, Value>,
}

fn source_error(err: HttpError) -> SourceError {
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

/// An id of Jira (a project, a ticket, a file), as a query or a path takes
/// it: digits, nothing to escape.
fn checked(id: &str) -> Result<&str, SourceError> {
    if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
        Ok(id)
    } else {
        Err(SourceError::NotFound)
    }
}

fn query(pairs: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish()
}

impl Jira {
    pub fn new(http: HttpClient, site: &str, email: &str, secret: &str) -> Self {
        Self {
            http,
            site: site.trim_end_matches('/').to_owned(),
            authorization: format!("Basic {}", STANDARD.encode(format!("{email}:{secret}"))),
        }
    }

    async fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T, SourceError> {
        let url = format!("{}/rest/api/3/{path}", self.site);
        self.http
            .get_page(&url, &self.authorization, MAX_PAGE_BYTES)
            .await
            .map_err(source_error)
    }

    /// The name of whom it reads as. Jira answers other requests to anyone:
    /// this one tells whether the token works.
    pub async fn account(&self) -> Result<String, SourceError> {
        Ok(self.get::<Myself>("myself").await?.display_name)
    }

    /// The projects it sees, by key.
    pub async fn projects(&self) -> Result<Vec<SourceProject>, SourceError> {
        let mut found = Vec::new();
        loop {
            let start = found.len().to_string();
            let query = query(&[("startAt", &start), ("maxResults", "100"), ("orderBy", "key")]);
            let page: ProjectPage = self.get(&format!("project/search?{query}")).await?;
            let empty = page.values.is_empty();
            found.extend(page.values.into_iter().map(|p| SourceProject {
                id: p.id,
                key: p.key,
                name: p.name,
            }));
            if page.is_last || empty || found.len() >= MAX_LISTED {
                return Ok(found);
            }
        }
    }

    /// The fields of the site.
    pub async fn fields(&self) -> Result<Vec<FieldBean>, SourceError> {
        self.get("field").await
    }

    /// About how many tickets the project `project` has.
    pub async fn count(&self, project: &str) -> Result<i64, SourceError> {
        let body = serde_json::json!({"jql": format!("project = {}", checked(project)?)});
        let url = format!("{}/rest/api/3/search/approximate-count", self.site);
        self.http
            .post_page::<CountBean>(&url, &self.authorization, &body, MAX_PAGE_BYTES)
            .await
            .map(|c| c.count)
            .map_err(source_error)
    }

    /// The tickets of the project `project` (its id) after `cursor`.
    pub async fn page(
        &self,
        project: &str,
        cursor: Option<&str>,
        fields: &[FieldBean],
    ) -> Result<Page, SourceError> {
        let jql = format!("project = {} ORDER BY key ASC", checked(project)?);
        let size = PAGE.to_string();
        let mut pairs = vec![
            ("jql", jql.as_str()),
            ("maxResults", size.as_str()),
            ("fields", "*all"),
        ];
        if let Some(cursor) = cursor {
            pairs.push(("nextPageToken", cursor));
        }
        let page: SearchPage = match self.get(&format!("search/jql?{}", query(&pairs))).await {
            // A page token lives for a few days: start the project again.
            Err(SourceError::Refused(_)) if cursor.is_some() => return Err(SourceError::CursorExpired),
            other => other?,
        };
        let mut read = Page {
            next: page.next_page_token.filter(|_| !page.issues.is_empty()),
            ..Page::default()
        };
        for mut issue in page.issues {
            self.complete(&mut issue, "comment", "comments").await?;
            self.complete(&mut issue, "worklog", "worklogs").await?;
            let (ticket, used) = ticket(&issue, fields)?;
            merge(&mut read.catalog, used);
            read.tickets.push(ticket);
        }
        Ok(read)
    }

    /// Replaces the list `name` of the field `field` of `issue` by the whole
    /// one, if the page only gave its beginning.
    async fn complete(&self, issue: &mut IssueBean, field: &str, name: &str) -> Result<(), SourceError> {
        let Some(given) = issue.fields.get(field) else {
            return Ok(());
        };
        let listed = given.get(name).and_then(Value::as_array).map_or(0, Vec::len);
        let total = given.get("total").and_then(Value::as_u64).unwrap_or(0);
        if total <= listed as u64 {
            return Ok(());
        }
        let id = checked(&issue.id)?;
        let mut whole: Vec<Value> = Vec::new();
        loop {
            let start = whole.len().to_string();
            let query = query(&[("startAt", &start), ("maxResults", "100")]);
            let mut page: BTreeMap<String, Value> = self.get(&format!("issue/{id}/{field}?{query}")).await?;
            let total = page.get("total").and_then(Value::as_u64).unwrap_or(0);
            let Some(Value::Array(items)) = page.remove(name) else {
                return Err(SourceError::Answer(format!("no {name}")));
            };
            let ended = items.is_empty();
            whole.extend(items);
            if ended || whole.len() as u64 >= total {
                break;
            }
        }
        issue
            .fields
            .insert(field.to_owned(), serde_json::json!({ name: whole }));
        Ok(())
    }

    /// The content of the file `id`. Jira gives it itself when asked not to
    /// redirect to where it stores it.
    pub async fn file(&self, id: &str) -> Result<Incoming, SourceError> {
        let url = format!(
            "{}/rest/api/3/attachment/content/{}?redirect=false",
            self.site,
            checked(id)?
        );
        match self.http.get_file(&url, &self.authorization).await {
            Ok(body) => Ok(body),
            // This file is refused, not the token.
            Err(HttpError::Status {
                status: 400 | 403 | 410,
                ..
            }) => Err(SourceError::NotFound),
            Err(err) => Err(source_error(err)),
        }
    }
}

/// The type of field here that holds the values of `field`; none without
/// one.
fn kind_of(field: &FieldBean) -> Option<Kind> {
    match field.id.as_str() {
        "labels" => return Some(Kind::Labels),
        "components" | "fixVersions" | "versions" => return Some(Kind::MultiSelect),
        "resolution" => return Some(Kind::SingleSelect),
        "environment" => return Some(Kind::RichText),
        "timeoriginalestimate" | "timeestimate" => return Some(Kind::Number),
        _ => {}
    }
    let schema = field.schema.as_ref()?;
    let custom = schema.custom.as_deref().unwrap_or_default();
    let custom = custom.rsplit(':').next().unwrap_or_default();
    Some(match (schema.kind.as_str(), schema.items.as_deref()) {
        ("string", _) if custom == "textarea" => Kind::RichText,
        ("string", _) if custom == "url" => Kind::Url,
        ("string", _) => Kind::ShortText,
        ("number", _) => Kind::Number,
        ("date", _) => Kind::Date,
        ("datetime", _) => Kind::DateTime,
        ("option" | "version", _) => Kind::SingleSelect,
        ("option-with-child", _) => Kind::CascadingSelect,
        ("array", Some("string")) if custom == "labels" => Kind::Labels,
        ("array", Some("option" | "version" | "component")) => Kind::MultiSelect,
        ("user", _) | ("array", Some("user")) => Kind::User,
        _ => return None,
    })
}

fn is_skipped(field: &FieldBean) -> bool {
    let custom = field.schema.as_ref().and_then(|s| s.custom.as_deref());
    SKIPPED.contains(&field.id.as_str())
        || custom.is_some_and(|c| SKIPPED_CUSTOM.contains(&c.rsplit(':').next().unwrap_or_default()))
}

/// Whether Jira sent nothing worth telling.
fn is_blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

fn str_of<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name).and_then(Value::as_str)
}

/// The name of an option, a version, a component…: `value` or `name`.
fn name_of(value: &Value) -> Option<String> {
    value
        .as_str()
        .or_else(|| str_of(value, "value"))
        .or_else(|| str_of(value, "name"))
        .map(str::to_owned)
}

fn items(value: &Value) -> Vec<&Value> {
    match value {
        Value::Array(items) => items.iter().collect(),
        Value::Null => Vec::new(),
        other => vec![other],
    }
}

fn person_of(value: &Value) -> Option<SourcePerson> {
    let id = str_of(value, "accountId")?;
    Some(SourcePerson {
        id: id.to_owned(),
        name: str_of(value, "displayName").unwrap_or(id).to_owned(),
        email: str_of(value, "emailAddress")
            .filter(|e| !e.trim().is_empty())
            .map(str::to_owned),
    })
}

/// A time of Jira (`2027-01-17T12:34:00.000+0000`), whose offset has no
/// colon.
fn time_of(raw: &str) -> Option<OffsetDateTime> {
    let fixed = match raw.len().checked_sub(5).map(|at| raw.split_at_checked(at)) {
        Some(Some((clock, offset))) if offset.starts_with(['+', '-']) && !offset.contains(':') => {
            format!("{clock}{}:{}", &offset[..3], &offset[3..])
        }
        _ => raw.to_owned(),
    };
    OffsetDateTime::parse(&fixed, &Rfc3339).ok()
}

/// `value` of a field of type `kind`, adding whom it names to `people`.
fn value_of(id: &str, kind: Kind, value: &Value, people: &mut Vec<SourcePerson>) -> Option<SourceValue> {
    Some(match kind {
        // Jira counts estimates in seconds; hours here.
        Kind::Number if matches!(id, "timeoriginalestimate" | "timeestimate") => {
            SourceValue::Number(value.as_f64()? / 3600.0)
        }
        Kind::Number => SourceValue::Number(value.as_f64()?),
        Kind::RichText => SourceValue::Text(adf::convert(value).doc.plain_text()),
        Kind::Date => SourceValue::Date(value.as_str()?.to_owned()),
        Kind::DateTime => SourceValue::DateTime(time_of(value.as_str()?)?.format(&Rfc3339).ok()?),
        Kind::SingleSelect | Kind::MultiSelect | Kind::Labels => {
            SourceValue::Names(items(value).into_iter().filter_map(name_of).collect())
        }
        Kind::CascadingSelect => {
            let mut path = vec![name_of(value)?];
            path.extend(value.get("child").and_then(name_of));
            SourceValue::Path(path)
        }
        Kind::User => {
            let found: Vec<SourcePerson> = items(value).into_iter().filter_map(person_of).collect();
            let ids = found.iter().map(|p| p.id.clone()).collect();
            people.extend(found);
            SourceValue::People(ids)
        }
        _ => SourceValue::Text(name_of(value)?),
    })
}

fn choices_of(kind: Kind, value: Option<&SourceValue>) -> Vec<SourceChoice> {
    let choice = |name: &String, children: &[String]| SourceChoice {
        name: name.clone(),
        children: children.to_vec(),
    };
    match value {
        Some(SourceValue::Names(names)) if kind.has_values() => {
            names.iter().map(|n| choice(n, &[])).collect()
        }
        Some(SourceValue::Path(path)) => path
            .first()
            .map(|first| choice(first, &path[1..]))
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

/// The items of the list `name` of the field `field`.
fn listed<'a>(issue: &'a IssueBean, field: &str, name: &str) -> impl Iterator<Item = &'a Value> {
    issue
        .fields
        .get(field)
        .and_then(|f| f.get(name))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn is_restricted(item: &Value) -> bool {
    item.get("visibility").is_some_and(|v| !is_blank(v))
}

/// The author of `item`, added to `people`.
fn author_of(item: &Value, people: &mut Vec<SourcePerson>) -> Option<String> {
    let found = person_of(item.get("author")?)?;
    let id = found.id.clone();
    people.push(found);
    Some(id)
}

/// The comments of `issue`; those that say nothing are left out.
fn comments_of(issue: &IssueBean, people: &mut Vec<SourcePerson>) -> Vec<CommentDoc> {
    // Jira calls every comment public out of its service projects.
    let on_desk = issue
        .fields
        .get("project")
        .and_then(|p| str_of(p, "projectTypeKey"))
        == Some("service_desk");
    listed(issue, "comment", "comments")
        .filter_map(|comment| {
            let created_at = time_of(str_of(comment, "created")?)?;
            let body = adf::convert(comment.get("body")?);
            if body.doc.is_empty() {
                return None;
            }
            let restricted = is_restricted(comment);
            let public = comment.get("jsdPublic").and_then(Value::as_bool) == Some(true);
            Some(CommentDoc {
                external_id: str_of(comment, "id")?.to_owned(),
                author: author_of(comment, people),
                content: crate::rich_text::to_json(&body.doc),
                content_html: body.doc.to_html(),
                simplified: body.simplified,
                public: on_desk && public && !restricted,
                restricted,
                created_at,
                edited_at: str_of(comment, "updated")
                    .and_then(time_of)
                    .filter(|at| *at > created_at),
            })
        })
        .collect()
}

fn work_of(issue: &IssueBean, people: &mut Vec<SourcePerson>) -> Vec<WorkDoc> {
    listed(issue, "worklog", "worklogs")
        .filter_map(|work| {
            let started = time_of(str_of(work, "started")?)?;
            let comment = work
                .get("comment")
                .map(|c| adf::convert(c).doc.plain_text().trim().to_owned());
            Some(WorkDoc {
                external_id: str_of(work, "id")?.to_owned(),
                author: author_of(work, people),
                // The day the offset of Jira says, not the one in UTC.
                date: started.date(),
                seconds: work.get("timeSpentSeconds")?.as_i64()?,
                comment: comment.filter(|c| !c.is_empty()),
                restricted: is_restricted(work),
                created_at: str_of(work, "created").and_then(time_of).unwrap_or(started),
            })
        })
        .collect()
}

fn files_of(issue: &IssueBean, people: &mut Vec<SourcePerson>) -> Vec<FileDoc> {
    issue
        .fields
        .get("attachment")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|file| {
            Some(FileDoc {
                external_id: str_of(file, "id")?.to_owned(),
                author: author_of(file, people),
                name: str_of(file, "filename")
                    .and_then(domain::attachments::clean_name)
                    .unwrap_or_else(|| "file".to_owned()),
                size: file.get("size")?.as_u64()?,
                media_type: str_of(file, "mimeType").map(str::to_owned),
                created_at: time_of(str_of(file, "created")?)?,
            })
        })
        .collect()
}

/// The ticket `issue`, and what it uses.
fn ticket(issue: &IssueBean, metas: &[FieldBean]) -> Result<(ReadTicket, Catalog), SourceError> {
    let missing = |what: &str| SourceError::Answer(format!("{} has no {what}", issue.key));
    let field = |name: &str| issue.fields.get(name).filter(|v| !v.is_null());
    let mut used = Catalog::default();

    let issue_type = field("issuetype").ok_or_else(|| missing("type"))?;
    let type_id = str_of(issue_type, "id").ok_or_else(|| missing("type"))?;
    let status = field("status").ok_or_else(|| missing("status"))?;
    let status_id = str_of(status, "id").ok_or_else(|| missing("status"))?;
    let category = status.get("statusCategory").and_then(|c| str_of(c, "key"));
    used.types.push(SourceType {
        id: type_id.to_owned(),
        name: str_of(issue_type, "name").unwrap_or(type_id).to_owned(),
        is_subtask: issue_type
            .get("subtask")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        statuses: vec![SourceStatus {
            id: status_id.to_owned(),
            name: str_of(status, "name").unwrap_or(status_id).to_owned(),
            category: match category {
                Some("done") => Category::Done,
                Some("indeterminate") => Category::InProgress,
                _ => Category::Todo,
            },
        }],
    });
    let priority = field("priority").and_then(name_of);
    used.priorities.extend(priority.clone());
    let mut person = |name: &str| {
        let found = field(name).and_then(person_of)?;
        let id = found.id.clone();
        used.people.push(found);
        Some(id)
    };
    let reporter = person("reporter");
    let assignee = person("assignee");

    let mut values = BTreeMap::new();
    for meta in metas {
        let Some(raw) = issue.fields.get(&meta.id).filter(|v| !is_blank(v)) else {
            continue;
        };
        if is_skipped(meta) {
            continue;
        }
        let kind = kind_of(meta);
        let value = kind.and_then(|kind| value_of(&meta.id, kind, raw, &mut used.people));
        // The names the fields of a configuration have by default.
        let name = match meta.id.as_str() {
            "timeoriginalestimate" => "Original estimate",
            "timeestimate" => "Remaining work",
            _ => meta.name.trim(),
        };
        used.fields.push(SourceField {
            id: meta.id.clone(),
            name: name.to_owned(),
            kind,
            choices: kind.map_or_else(Vec::new, |kind| choices_of(kind, value.as_ref())),
        });
        // Something the report must name, even unread.
        values.insert(
            meta.id.clone(),
            value.unwrap_or_else(|| SourceValue::Text(String::new())),
        );
    }

    let description = field("description").map(adf::convert);
    let links = field("issuelinks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|link| {
            let outward = link.get("outwardIssue");
            let other = outward.or_else(|| link.get("inwardIssue"))?;
            Some(LinkDoc {
                kind: link
                    .get("type")
                    .and_then(|t| str_of(t, "name"))
                    .unwrap_or_default()
                    .to_owned(),
                outward: outward.is_some(),
                external_id: str_of(other, "id")?.to_owned(),
                external_key: str_of(other, "key")?.to_owned(),
            })
        })
        .collect();
    let time = |name: &str| field(name).and_then(Value::as_str).and_then(time_of);
    let created_at = time("created").ok_or_else(|| missing("creation time"))?;
    let doc = TicketDoc {
        summary: field("summary")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        status_id: status_id.to_owned(),
        simplified: description.as_ref().is_some_and(|d| d.simplified),
        description: description
            .filter(|d| !d.doc.is_empty())
            .map(|d| crate::rich_text::to_json(&d.doc)),
        priority,
        reporter,
        assignee,
        due_date: field("duedate").and_then(Value::as_str).map(str::to_owned),
        created_at,
        updated_at: time("updated").unwrap_or(created_at),
        fields: values,
        links,
        comments: comments_of(issue, &mut used.people),
        work: work_of(issue, &mut used.people),
        files: files_of(issue, &mut used.people),
    };
    let number = issue
        .key
        .rsplit_once('-')
        .and_then(|(_, number)| number.parse().ok())
        .ok_or_else(|| missing("number"))?;
    Ok((
        ReadTicket {
            parent_external_id: field("parent").and_then(|p| str_of(p, "id")).map(str::to_owned),
            type_external_id: type_id.to_owned(),
            external_id: issue.id.clone(),
            external_key: issue.key.clone(),
            number,
            doc,
        },
        used,
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn meta(id: &str, name: &str, schema: Value) -> FieldBean {
        let mut field = json!({"id": id, "name": name});
        field["schema"] = schema;
        serde_json::from_value(field).unwrap()
    }

    fn custom(kind: &str, custom: &str) -> Value {
        json!({"type": kind, "custom": format!("com.atlassian.jira.plugin.system.customfieldtypes:{custom}")})
    }

    fn array(items: &str, name: &str) -> Value {
        let mut schema = custom("array", name);
        schema["items"] = json!(items);
        schema
    }

    #[test]
    fn times_of_jira_are_read() {
        let at = time_of("2021-01-17T12:34:00.000+0200").unwrap();
        assert_eq!(at.format(&Rfc3339).unwrap(), "2021-01-17T12:34:00+02:00");
        assert!(time_of("2021-01-17T12:34:00Z").is_some());
        assert!(time_of("é").is_none());
        assert!(time_of("yesterday").is_none());
    }

    #[test]
    fn fields_have_the_type_that_holds_their_values() {
        for (schema, expected) in [
            (custom("string", "textfield"), Some(Kind::ShortText)),
            (custom("string", "textarea"), Some(Kind::RichText)),
            (custom("string", "url"), Some(Kind::Url)),
            (custom("number", "float"), Some(Kind::Number)),
            (custom("date", "datepicker"), Some(Kind::Date)),
            (custom("datetime", "datetime"), Some(Kind::DateTime)),
            (custom("option", "select"), Some(Kind::SingleSelect)),
            (
                custom("option-with-child", "cascadingselect"),
                Some(Kind::CascadingSelect),
            ),
            (custom("user", "userpicker"), Some(Kind::User)),
            (array("option", "multicheckboxes"), Some(Kind::MultiSelect)),
            (array("user", "multiuserpicker"), Some(Kind::User)),
            (array("string", "labels"), Some(Kind::Labels)),
            (array("json", "gh-sprint"), None),
            (custom("group", "grouppicker"), None),
            (custom("any", "whatever"), None),
        ] {
            assert_eq!(kind_of(&meta("x", "X", schema.clone())), expected, "{schema}");
        }
        assert!(is_skipped(&meta("x", "Rank", custom("any", "gh-lexo-rank"))));
    }

    #[test]
    fn a_ticket_is_read_with_what_it_uses() {
        let metas = [
            meta("summary", "Summary", json!({"type": "string"})),
            meta("labels", "Labels", json!({"type": "array", "items": "string"})),
            meta("timeoriginalestimate", "Estimation", json!({"type": "number"})),
            meta(
                "customfield_1",
                "Zone",
                custom("option-with-child", "cascadingselect"),
            ),
            meta("customfield_2", "Reviewers", array("user", "multiuserpicker")),
            meta("customfield_3", "Sprint", array("json", "gh-sprint")),
            meta("customfield_4", "Empty", custom("string", "textfield")),
        ];
        let issue: IssueBean = serde_json::from_value(json!({
            "id": "10002", "key": "OPS-12",
            "fields": {
                "summary": "Pay",
                "issuetype": {"id": "3", "name": "Task", "subtask": false},
                "status": {"id": "5", "name": "Closed", "statusCategory": {"key": "done"}},
                "priority": {"name": "High"},
                "reporter": {"accountId": "a", "displayName": "Ana", "emailAddress": "ana@example.test"},
                "assignee": null,
                "duedate": "2027-02-01",
                "created": "2026-01-17T12:34:00.000+0000",
                "updated": "2026-01-18T12:34:00.000+0000",
                "parent": {"id": "10001", "key": "OPS-1"},
                "description": {"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "Now"}]}]},
                "labels": ["x"],
                "timeoriginalestimate": 5400,
                "customfield_1": {"value": "EU", "child": {"value": "FR"}},
                "customfield_2": [{"accountId": "b", "displayName": "Bob"}],
                "customfield_3": [{"id": 1, "name": "Sprint 1"}],
                "customfield_4": null,
                "issuelinks": [
                    {"type": {"name": "Blocks"}, "outwardIssue": {"id": "10003", "key": "OPS-13"}},
                    {"type": {"name": "Blocks"}, "inwardIssue": {"id": "10004", "key": "WEB-1"}},
                ],
            },
        }))
        .unwrap();
        let (read, used) = ticket(&issue, &metas).unwrap();
        assert_eq!((read.number, read.external_key.as_str()), (12, "OPS-12"));
        assert_eq!(read.parent_external_id.as_deref(), Some("10001"));
        assert_eq!(read.doc.reporter.as_deref(), Some("a"));
        assert_eq!(
            read.doc.fields,
            BTreeMap::from([
                ("labels".to_owned(), SourceValue::Names(vec!["x".to_owned()])),
                ("timeoriginalestimate".to_owned(), SourceValue::Number(1.5)),
                (
                    "customfield_1".to_owned(),
                    SourceValue::Path(vec!["EU".to_owned(), "FR".to_owned()])
                ),
                (
                    "customfield_2".to_owned(),
                    SourceValue::People(vec!["b".to_owned()])
                ),
                ("customfield_3".to_owned(), SourceValue::Text(String::new())),
            ])
        );
        assert_eq!(
            read.doc.links.iter().map(|l| l.outward).collect::<Vec<_>>(),
            [true, false]
        );
        assert_eq!(used.types[0].statuses[0].category, Category::Done);
        let names: Vec<&str> = used.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            ["Labels", "Original estimate", "Zone", "Reviewers", "Sprint"]
        );
        assert_eq!(used.fields[2].choices[0].children, ["FR"]);
        assert_eq!(used.people.len(), 2);
    }

    fn with_content(project: &str) -> IssueBean {
        let text = |text: &str| json!({"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": text}]}]});
        let ana = json!({"accountId": "a", "displayName": "Ana"});
        serde_json::from_value(json!({
            "id": "1", "key": "OPS-1",
            "fields": {
                "project": {"id": "1", "projectTypeKey": project},
                "comment": {"total": 4, "comments": [
                    {"id": "11", "author": ana, "body": text("Seen"), "jsdPublic": true,
                     "created": "2026-01-17T12:34:00.000+0000", "updated": "2026-01-17T12:34:00.000+0000"},
                    {"id": "12", "author": ana, "body": text("Ours"), "jsdPublic": false,
                     "created": "2026-01-17T12:34:00.000+0000", "updated": "2026-01-18T12:34:00.000+0000"},
                    {"id": "13", "body": text("Admins"), "jsdPublic": true,
                     "visibility": {"type": "role", "value": "Administrators"},
                     "created": "2026-01-17T12:34:00.000+0000"},
                    {"id": "14", "body": text(""), "created": "2026-01-17T12:34:00.000+0000"},
                ]},
                "worklog": {"total": 1, "worklogs": [
                    {"id": "21", "author": ana, "started": "2026-01-17T23:30:00.000-0500",
                     "timeSpentSeconds": 5400, "comment": text("Setup"), "created": "2026-01-19T08:00:00.000+0000"},
                ]},
                "attachment": [
                    {"id": "31", "author": ana, "filename": "../plan.pdf", "size": 12, "mimeType": "application/pdf",
                     "created": "2026-01-17T12:34:00.000+0000"},
                ],
            },
        }))
        .unwrap()
    }

    #[test]
    fn comments_are_public_only_when_a_requester_sees_them() {
        let mut people = Vec::new();
        let desk = comments_of(&with_content("service_desk"), &mut people);
        let seen: Vec<_> = desk.iter().map(|c| (c.public, c.restricted)).collect();
        assert_eq!(seen, [(true, false), (false, false), (false, true)]);
        assert_eq!(desk[0].content_html, "<p>Seen</p>");
        assert_eq!(
            (desk[0].edited_at.is_some(), desk[1].edited_at.is_some()),
            (false, true)
        );
        assert_eq!(desk[2].author, None);
        // Elsewhere Jira calls them all public.
        let software = comments_of(&with_content("software"), &mut people);
        assert!(software.iter().all(|c| !c.public));
        assert!(people.iter().all(|p| p.name == "Ana"));
    }

    #[test]
    fn time_and_files_are_read_as_jira_dates_them() {
        let mut people = Vec::new();
        let issue = with_content("software");
        let work = work_of(&issue, &mut people);
        assert_eq!(work[0].date.to_string(), "2026-01-17", "the day of who reads");
        assert_eq!(
            (work[0].seconds, work[0].comment.as_deref()),
            (5400, Some("Setup"))
        );
        let files = files_of(&issue, &mut people);
        assert_eq!((files[0].name.as_str(), files[0].size), ("plan.pdf", 12));
        assert_eq!(files[0].author.as_deref(), Some("a"));
    }

    #[test]
    fn an_answer_that_is_no_ticket_is_an_error() {
        let issue: IssueBean =
            serde_json::from_value(json!({"id": "1", "key": "OPS-1", "fields": {}})).unwrap();
        assert!(matches!(ticket(&issue, &[]), Err(SourceError::Answer(_))));
    }
}
