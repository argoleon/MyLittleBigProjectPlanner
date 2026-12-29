//! Emails to requesters (`portal_email_template`, `issue.portal_id`,
//! L13-US06).
//!
//! A request sent through a portal keeps its portal ([`set_portal`]). When
//! the worker dispatches an outbox event of its ticket
//! (`crate::notifications::dispatch`), [`notify`] decides whether the
//! requester hears of it (`domain::portal_emails::notice_for`): the
//! acknowledgment once created, a change of the public status label, a
//! public comment of the team. The email follows the portal's own template
//! if it has one, else the default, in the requester's language: a member
//! gets the link to the request on the portal, a requester without an
//! account a new tracking link (tokens are stored hashed only, so each email
//! carries its own; they all work until the requester is erased).

use std::collections::BTreeMap;

use domain::portal_emails::{
    Bodies, Happened, Notice, Reader, Template, Values, default_template, notice_for, render,
};
use domain::request_types::{Labels, public_status_label};
use domain::workflows::Category;
use serde_json::{Map, Value};
use sqlx::postgres::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::email::{EMAIL_JOB, EmailJob, EmailMessage};
use crate::notifications::LinkOf;

// --- Templates --------------------------------------------------------------

/// A portal's own template of one email.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredTemplate {
    pub notice: Notice,
    pub template: Template,
    pub updated_at: OffsetDateTime,
    pub version: i64,
}

/// Why a stored or sent template cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    /// The field at fault: `format`, `bodyTranslations.fr`…
    pub field: String,
}

fn unreadable(field: impl Into<String>) -> Unreadable {
    Unreadable { field: field.into() }
}

/// The subjects of `json`: an object of strings.
pub fn subjects_of(json: &Value) -> Result<Labels, Unreadable> {
    let object = json
        .as_object()
        .ok_or_else(|| unreadable("subjectTranslations"))?;
    object
        .iter()
        .map(|(locale, text)| {
            text.as_str()
                .map(|t| (locale.clone(), t.to_owned()))
                .ok_or_else(|| unreadable(format!("subjectTranslations.{locale}")))
        })
        .collect()
}

/// The bodies of `json` in `format` (`text`: strings, `rich`: documents
/// read through the allow-list of `crate::rich_text`).
pub fn bodies_of(format: &str, json: &Value) -> Result<Bodies, Unreadable> {
    let object = json.as_object().ok_or_else(|| unreadable("bodyTranslations"))?;
    match format {
        "text" => object
            .iter()
            .map(|(locale, text)| {
                text.as_str()
                    .map(|t| (locale.clone(), t.to_owned()))
                    .ok_or_else(|| unreadable(format!("bodyTranslations.{locale}")))
            })
            .collect::<Result<_, _>>()
            .map(Bodies::Text),
        "rich" => object
            .iter()
            .map(|(locale, doc)| {
                crate::rich_text::parse(doc)
                    .map(|doc| (locale.clone(), doc))
                    .map_err(|_| unreadable(format!("bodyTranslations.{locale}")))
            })
            .collect::<Result<_, _>>()
            .map(Bodies::Rich),
        _ => Err(unreadable("format")),
    }
}

/// The bodies of `bodies` as stored and sent: strings or documents.
pub fn bodies_json(bodies: &Bodies) -> Value {
    let object: Map<String, Value> = match bodies {
        Bodies::Text(texts) => texts
            .iter()
            .map(|(locale, text)| (locale.clone(), Value::String(text.clone())))
            .collect(),
        Bodies::Rich(docs) => docs
            .iter()
            .map(|(locale, doc)| (locale.clone(), crate::rich_text::to_json(doc)))
            .collect(),
    };
    Value::Object(object)
}

struct Row {
    notice: String,
    format: String,
    subject: Value,
    body: Value,
    updated_at: OffsetDateTime,
    version: i64,
}

impl Row {
    /// A template the application wrote: readable unless the allow-list
    /// shrank since, then the default stands in.
    fn into_stored(self) -> Option<StoredTemplate> {
        let notice = Notice::parse(&self.notice)?;
        let template = Template {
            subject: subjects_of(&self.subject).ok()?,
            body: bodies_of(&self.format, &self.body).ok()?,
        };
        Some(StoredTemplate {
            notice,
            template,
            updated_at: self.updated_at,
            version: self.version,
        })
    }
}

/// The templates `portal` wrote, by email.
pub async fn list(
    conn: &mut PgConnection,
    portal: Uuid,
) -> Result<BTreeMap<Notice, StoredTemplate>, sqlx::Error> {
    let rows = sqlx::query_as!(
        Row,
        r#"
        SELECT notice, format, subject, body, updated_at, version
        FROM portal_email_template WHERE portal_id = $1
        "#,
        portal
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(Row::into_stored)
        .map(|stored| (stored.notice, stored))
        .collect())
}

/// The template `portal` uses for `notice`: its own, else the default.
pub async fn template_of(
    conn: &mut PgConnection,
    portal: Uuid,
    notice: Notice,
) -> Result<Template, sqlx::Error> {
    let row = sqlx::query_as!(
        Row,
        r#"
        SELECT notice, format, subject, body, updated_at, version
        FROM portal_email_template WHERE portal_id = $1 AND notice = $2
        "#,
        portal,
        notice.as_str()
    )
    .fetch_optional(conn)
    .await?;
    Ok(row
        .and_then(Row::into_stored)
        .map_or_else(|| default_template(notice), |stored| stored.template))
}

/// Writes `template` as the template of `portal` for `notice`, replacing
/// its previous one: validated by the caller.
pub async fn save(
    conn: &mut PgConnection,
    portal: Uuid,
    notice: Notice,
    template: &Template,
    by: Uuid,
) -> Result<StoredTemplate, sqlx::Error> {
    let subject = serde_json::to_value(&template.subject).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
    let row = sqlx::query_as!(
        Row,
        r#"
        INSERT INTO portal_email_template (id, tenant_id, portal_id, notice, format, subject, body, updated_by)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, $7)
        ON CONFLICT (tenant_id, portal_id, notice) DO UPDATE
            SET format = EXCLUDED.format, subject = EXCLUDED.subject, body = EXCLUDED.body,
                updated_by = EXCLUDED.updated_by, version = portal_email_template.version + 1
        RETURNING notice, format, subject, body, updated_at, version
        "#,
        crate::id::new_id(),
        portal,
        notice.as_str(),
        template.body.format(),
        subject,
        bodies_json(&template.body),
        by
    )
    .fetch_one(conn)
    .await?;
    row.into_stored()
        .ok_or_else(|| sqlx::Error::Protocol("a template just written cannot be read".to_owned()))
}

/// Deletes the template of `portal` for `notice`: the default is back.
/// Whether there was one.
pub async fn reset(conn: &mut PgConnection, portal: Uuid, notice: Notice) -> Result<bool, sqlx::Error> {
    let done = sqlx::query!(
        "DELETE FROM portal_email_template WHERE portal_id = $1 AND notice = $2",
        portal,
        notice.as_str()
    )
    .execute(conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

// --- Requests sent through a portal -----------------------------------------

/// Notes that the ticket `issue` is a request sent through `portal`.
pub async fn set_portal(conn: &mut PgConnection, issue: Uuid, portal: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query!("UPDATE issue SET portal_id = $2 WHERE id = $1", issue, portal)
        .execute(conn)
        .await?;
    Ok(())
}

/// Notes the language of a requester without an account, for their emails.
pub async fn set_requester_locale(
    conn: &mut PgConnection,
    requester: Uuid,
    locale: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE anonymous_requester SET locale = $2 WHERE id = $1 AND locale IS DISTINCT FROM $2",
        requester,
        locale
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// The portal a ticket was sent through, if any.
pub async fn portal_of(conn: &mut PgConnection, issue: Uuid) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar!("SELECT portal_id FROM issue WHERE id = $1", issue)
        .fetch_optional(conn)
        .await
        .map(Option::flatten)
}

// --- From an outbox event to an email ---------------------------------------

/// The public labels of a portal's statuses.
struct PublicLabels {
    /// By status: its configuration's portal label and its category.
    statuses: BTreeMap<Uuid, (Labels, Category)>,
    /// The portal's own labels.
    own: BTreeMap<Uuid, Labels>,
}

impl PublicLabels {
    async fn of(conn: &mut PgConnection, project: Uuid, portal: Uuid) -> Result<Self, sqlx::Error> {
        let mut statuses = BTreeMap::new();
        if let Some(config) = crate::configs::of_project(conn, project).await?
            && let Some(version) = crate::configs::find(conn, config).await?.map(|c| c.published.id)
        {
            for status in crate::workflows::load(conn, version).await?.statuses {
                let category = Category::parse(&status.category).unwrap_or(Category::Todo);
                statuses.insert(status.item_id, (status.portal_label_translations, category));
            }
        }
        let own = crate::request_types::status_labels(conn, portal).await?;
        Ok(Self { statuses, own })
    }

    fn label(&self, status: Uuid, locale: &str, fallback: &str) -> String {
        let empty = Labels::new();
        let (configuration, category) = self
            .statuses
            .get(&status)
            .map_or((&empty, Category::Todo), |(labels, category)| (labels, *category));
        let own = self.own.get(&status).unwrap_or(&empty);
        public_status_label(own, configuration, category, locale, fallback).to_owned()
    }
}

fn uuid_in(payload: &Value, name: &str) -> Option<Uuid> {
    payload
        .get(name)
        .and_then(Value::as_str)
        .and_then(|id| Uuid::parse_str(id).ok())
}

/// Emails the requester of the ticket an outbox event (`kind`, on the
/// ticket `issue`, by `actor`) concerns, when it was sent through a
/// published portal still holding it and the event is theirs to hear of.
/// The number of emails queued: 0 or 1.
pub async fn notify(
    conn: &mut PgConnection,
    kind: &str,
    issue: Uuid,
    payload: &Value,
    actor: Option<Uuid>,
    link_of: LinkOf<'_>,
) -> Result<usize, sqlx::Error> {
    if !matches!(kind, "issue.created" | "issue.transitioned" | "comment.created") {
        return Ok(0);
    }
    let Some(portal_id) = portal_of(conn, issue).await? else {
        return Ok(0);
    };
    let Some(ticket) = crate::issues::find(conn, issue).await? else {
        return Ok(0);
    };
    let Some(portal) = crate::portals::find(conn, portal_id).await? else {
        return Ok(0);
    };
    // A ticket moved to another project left its portal behind.
    if !portal.published() || portal.project.id != ticket.project_id {
        return Ok(0);
    }
    let tenant = sqlx::query!("SELECT slug, default_locale FROM tenant WHERE id = app_current_tenant()")
        .fetch_one(&mut *conn)
        .await?;

    // Who reads it, in which language, and how they open the request.
    enum To {
        Member,
        Anonymous(Uuid),
    }
    let (to, email, locale) = if let Some(reporter) = ticket.reporter_id {
        let recipient = sqlx::query!(
            r#"SELECT email AS "email!", locale AS "locale!" FROM app_portal_recipient($1)"#,
            reporter
        )
        .fetch_optional(&mut *conn)
        .await?;
        let Some(recipient) = recipient else {
            return Ok(0);
        };
        (To::Member, recipient.email, recipient.locale)
    } else if let Some(requester) = ticket.anonymous_requester_id {
        let found = sqlx::query!(
            r#"
            SELECT r.email, coalesce(r.locale, t.default_locale) AS "locale!"
            FROM anonymous_requester r JOIN tenant t ON t.id = r.tenant_id
            WHERE r.id = $1
            "#,
            requester
        )
        .fetch_one(&mut *conn)
        .await?;
        let Some(email) = found.email else {
            return Ok(0);
        };
        (To::Anonymous(requester), email, found.locale)
    } else {
        return Ok(0);
    };

    let labels = PublicLabels::of(conn, ticket.project_id, portal.id).await?;
    let fallback = tenant.default_locale.as_str();
    let happened = match kind {
        "issue.created" => Happened::Created,
        "issue.transitioned" => {
            let from = uuid_in(payload, "fromStatusId");
            let to = uuid_in(payload, "toStatusId");
            Happened::StatusChanged {
                label_changed: match (from, to) {
                    (Some(from), Some(to)) => {
                        labels.label(from, &locale, fallback) != labels.label(to, &locale, fallback)
                    }
                    _ => false,
                },
            }
        }
        _ => {
            let public = payload.get("visibility").and_then(Value::as_str) == Some("public");
            let by_requester = match &to {
                To::Member => actor.is_some() && actor == ticket.reporter_id,
                To::Anonymous(requester) => uuid_in(payload, "anonymousRequesterId") == Some(*requester),
            };
            Happened::Commented { public, by_requester }
        }
    };
    let Some(notice) = notice_for(happened) else {
        return Ok(0);
    };
    // The status reached: as the event recorded it, the ticket may have moved on.
    let status = if kind == "issue.transitioned" {
        uuid_in(payload, "toStatusId").unwrap_or(ticket.status_id)
    } else {
        ticket.status_id
    };
    let values = Values {
        portal: portal.name.clone(),
        key: ticket.key.clone(),
        summary: ticket.summary.clone(),
        status: labels.label(status, &locale, fallback),
        comment: payload
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned(),
    };

    let (reader, link) = match to {
        To::Member => {
            let Some(link) = link_of(
                &tenant.slug,
                &format!("portal/{}/requests/{}", portal.slug, ticket.key),
            ) else {
                return Ok(0);
            };
            (Reader::Member, link)
        }
        To::Anonymous(requester) => {
            let token = crate::credentials::random_token();
            let Some(link) = link_of(
                &tenant.slug,
                &format!("portal/{}/track?token={token}", portal.slug),
            ) else {
                return Ok(0);
            };
            crate::anonymous_requests::create_link(
                conn,
                ticket.id,
                requester,
                portal.id,
                &crate::credentials::token_hash(&token),
            )
            .await?;
            (Reader::Anonymous, link)
        }
    };
    let template = template_of(conn, portal.id, notice).await?;
    let rendered = render(&template, &locale, fallback, &values, &link, reader);
    let job = EmailJob {
        to: email,
        locale: locale.clone(),
        message: EmailMessage::PortalNotice {
            subject: rendered.subject,
            text: rendered.text,
            html: rendered.html,
        },
    };
    let payload = serde_json::to_value(&job).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
    crate::jobs::enqueue(conn, EMAIL_JOB, &payload).await?;
    Ok(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn text_and_rich_bodies_round_trip_through_json() {
        let text = json!({"fr": "Bonjour {{key}}", "en": "Hello {{key}}"});
        let bodies = bodies_of("text", &text).unwrap();
        assert_eq!(bodies.format(), "text");
        assert_eq!(bodies_json(&bodies), text);

        let rich = json!({"fr": {"type": "doc", "content": [
            {"type": "paragraph", "content": [{"type": "text", "text": "Bonjour {{key}}", "marks": [{"type": "bold"}]}]}
        ]}});
        let bodies = bodies_of("rich", &rich).unwrap();
        assert_eq!(bodies.format(), "rich");
        assert_eq!(bodies_of("rich", &bodies_json(&bodies)).unwrap(), bodies);
    }

    #[test]
    fn markup_outside_the_allow_list_is_refused_with_its_field() {
        let script = json!({"en": {"type": "doc", "content": [{"type": "script", "text": "alert(1)"}]}});
        assert_eq!(
            bodies_of("rich", &script).unwrap_err().field,
            "bodyTranslations.en"
        );
        assert_eq!(
            bodies_of("text", &json!({"fr": 3})).unwrap_err().field,
            "bodyTranslations.fr"
        );
        assert_eq!(bodies_of("html", &json!({})).unwrap_err().field, "format");
        assert_eq!(
            subjects_of(&json!(["x"])).unwrap_err().field,
            "subjectTranslations"
        );
    }
}
