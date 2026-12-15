//! Email templates of a portal (specification §11, L13-US06): the emails
//! a requester receives, the acknowledgment of a request, a change of its
//! public status and a new public comment, each with a default template a
//! tenant admin may replace (`/portals/{id}/email-templates`).
//!
//! A template is plain text or rich text, in French and English, with
//! variables (`{{key}}`); rich text is read through the editor's allow-list
//! and plain text escaped when rendered, so no markup gets into an email.
//! The worker sends the emails ([`infra::portal_emails::notify`]).

use std::collections::BTreeMap;

use axum::extract::State;
use axum::http::StatusCode;
use domain::portal_emails::{Bodies, Notice, Reader, Template, Values, default_template, render, validate};
use domain::validation::FieldError;
use infra::portal_emails::{self as repo, StoredTemplate, bodies_json, bodies_of};
use infra::portals::Portal;
use infra::uuid::Uuid;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;

use crate::extract::{ApiJson, ApiPath};
use crate::portal_auth::portal_page;
use crate::portals::{FORBIDDEN, TAG, require_tenant_admin};
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::tenant::{AppState, TenantTx};

type Labels = BTreeMap<String, String>;

/// An email a requester receives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PortalEmailNotice)]
pub enum NoticeView {
    /// The request was received.
    Received,
    /// Its public status changed.
    StatusChanged,
    /// The team wrote a public comment.
    Commented,
}

impl NoticeView {
    fn of(notice: Notice) -> Self {
        match notice {
            Notice::Received => Self::Received,
            Notice::StatusChanged => Self::StatusChanged,
            Notice::Commented => Self::Commented,
        }
    }

    fn notice(self) -> Notice {
        match self {
            Self::Received => Notice::Received,
            Self::StatusChanged => Notice::StatusChanged,
            Self::Commented => Notice::Commented,
        }
    }
}

/// How a template's bodies are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PortalEmailFormat)]
pub enum FormatView {
    /// Plain text: blank lines part paragraphs.
    Text,
    /// Rich text: editor documents.
    Rich,
}

impl FormatView {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Rich => "rich",
        }
    }
}

/// The template of one email of a portal.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalEmailTemplate)]
pub struct TemplateView {
    notice: NoticeView,
    /// Whether the portal wrote its own; `false`: the default.
    customized: bool,
    format: FormatView,
    #[schema(example = json!({"fr": "Demande {{key}} reçue · {{portal}}", "en": "Request {{key}} received · {{portal}}"}))]
    subject_translations: Labels,
    /// By language: a string (`text`) or an editor document (`rich`).
    body_translations: BTreeMap<String, serde_json::Value>,
    /// The variables it may use, `{{name}}`.
    #[schema(example = json!(["portal", "key", "summary", "status"]))]
    variables: Vec<String>,
    /// When the portal last changed it; `null` for the default.
    #[schema(required = true)]
    updated_at: Option<OffsetDateTime>,
}

impl TemplateView {
    fn new(notice: Notice, stored: Option<&StoredTemplate>) -> Self {
        let default = default_template(notice);
        let template = stored.map_or(&default, |s| &s.template);
        let format = match template.body {
            Bodies::Text(_) => FormatView::Text,
            Bodies::Rich(_) => FormatView::Rich,
        };
        let body_translations = match bodies_json(&template.body) {
            serde_json::Value::Object(object) => object.into_iter().collect(),
            _ => BTreeMap::new(),
        };
        Self {
            notice: NoticeView::of(notice),
            customized: stored.is_some(),
            format,
            subject_translations: template.subject.clone(),
            body_translations,
            variables: notice.variables().iter().map(|v| v.name().to_owned()).collect(),
            updated_at: stored.map(|s| s.updated_at),
        }
    }
}

/// The templates of a portal's emails.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalEmailTemplates)]
pub struct TemplatesView {
    /// One per email: acknowledgment, status change, public comment.
    items: Vec<TemplateView>,
}

/// A template to save or preview.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = PortalEmailTemplateBody, example = json!({"format": "text", "subjectTranslations": {"en": "Your request {{key}}", "fr": "Votre demande {{key}}"}, "bodyTranslations": {"en": "Hello, we received {{summary}}.", "fr": "Bonjour, nous avons bien reçu {{summary}}."}}))]
pub struct TemplateBody {
    format: FormatView,
    /// One line each, in French and English.
    subject_translations: Labels,
    /// In French and English: strings for `text`, editor documents for
    /// `rich`.
    body_translations: BTreeMap<String, serde_json::Value>,
}

impl TemplateBody {
    /// The template, read and validated for `notice`.
    fn template(&self, notice: Notice) -> Result<Template, Problem> {
        let json = serde_json::Value::Object(self.body_translations.clone().into_iter().collect());
        let body = bodies_of(self.format.as_str(), &json)
            .map_err(|e| Problem::validation(vec![FieldError::new(e.field, "invalid")]))?;
        let template = Template {
            subject: self.subject_translations.clone(),
            body,
        };
        validate(notice, &template).map_err(Problem::validation)?;
        Ok(template)
    }
}

/// A template to preview, in one language.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = PortalEmailPreviewBody, example = json!({"format": "text", "subjectTranslations": {"en": "Your request {{key}}", "fr": "Votre demande {{key}}"}, "bodyTranslations": {"en": "Hello, we received {{summary}}.", "fr": "Bonjour, nous avons bien reçu {{summary}}."}, "locale": "en"}))]
pub struct PreviewBody {
    format: FormatView,
    subject_translations: Labels,
    body_translations: BTreeMap<String, serde_json::Value>,
    /// `fr` or `en`.
    #[schema(example = "fr")]
    locale: String,
}

impl PreviewBody {
    fn template(&self, notice: Notice) -> Result<Template, Problem> {
        TemplateBody {
            format: self.format,
            subject_translations: self.subject_translations.clone(),
            body_translations: self.body_translations.clone(),
        }
        .template(notice)
    }
}

/// An email as a requester would receive it, with made-up values.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PortalEmailPreview)]
pub struct PreviewView {
    subject: String,
    /// Its body as sanitized HTML, with the button and the closing line.
    html: String,
    /// Its plain text version.
    text: String,
}

/// The portal `id`, for a tenant admin.
async fn managed_portal(tx: &mut TenantTx, id: Uuid) -> Result<Portal, Problem> {
    require_tenant_admin(tx)?;
    infra::portals::find(tx, id)
        .await?
        .ok_or_else(|| Problem::new(ErrorCode::NotFound))
}

/// `GET /api/v1/portals/{id}/email-templates`.
#[utoipa::path(
    get,
    path = "/portals/{id}/email-templates",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "listPortalEmailTemplates",
    summary = "The templates of a portal's emails to requesters",
    description = "Tenant admins only. One per email: the acknowledgment of a request (`received`), a change \
                   of its public status (`status_changed`), a public comment of the team (`commented`); the \
                   portal's own, else the default (`customized: false`).",
    params(("id" = Uuid, Path, description = "Id of the portal")),
    responses(
        (status = 200, description = "The templates", body = TemplatesView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn list(mut tx: TenantTx, ApiPath(id): ApiPath<Uuid>) -> Result<ApiJson<TemplatesView>, Problem> {
    let portal = managed_portal(&mut tx, id).await?;
    let stored = repo::list(&mut tx, portal.id).await?;
    tx.commit().await?;
    Ok(ApiJson(TemplatesView {
        items: Notice::ALL
            .into_iter()
            .map(|notice| TemplateView::new(notice, stored.get(&notice)))
            .collect(),
    }))
}

const INVALID: &str = "`validation_failed`: a subject and a body in French and English \
                       (`required`), within 200 and 10,000 characters (`too_long`), one-line subjects, no \
                       mention nor picked ticket nor unreadable document (`invalid`), only the variables of \
                       the email (`unknown_variable`)";

/// `PUT /api/v1/portals/{id}/email-templates/{notice}`.
#[utoipa::path(
    put,
    path = "/portals/{id}/email-templates/{notice}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "updatePortalEmailTemplate",
    summary = "Write a portal's own template of an email",
    description = "Tenant admins only. Replaces the template the portal uses for this email: plain text, \
                   escaped when sent, or rich text read through the editor's allow-list. The server always \
                   adds the button opening the request and a closing line.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("notice" = NoticeView, Path, description = "The email"),
    ),
    request_body = TemplateBody,
    responses(
        (status = 200, description = "Saved", body = TemplateView),
        (status = 400, description = INVALID, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal or email", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn update(
    mut tx: TenantTx,
    ApiPath((id, notice)): ApiPath<(Uuid, NoticeView)>,
    ApiJson(body): ApiJson<TemplateBody>,
) -> Result<ApiJson<TemplateView>, Problem> {
    let portal = managed_portal(&mut tx, id).await?;
    let notice = notice.notice();
    let template = body.template(notice)?;
    let by = tx.account_id();
    let stored = repo::save(&mut tx, portal.id, notice, &template, by).await?;
    tracing::info!(
        target: "audit",
        actor = %by,
        portal = %portal.id,
        notice = notice.as_str(),
        "portal email template changed"
    );
    tx.commit().await?;
    Ok(ApiJson(TemplateView::new(notice, Some(&stored))))
}

/// `DELETE /api/v1/portals/{id}/email-templates/{notice}`.
#[utoipa::path(
    delete,
    path = "/portals/{id}/email-templates/{notice}",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "resetPortalEmailTemplate",
    summary = "Go back to the default template of an email",
    description = "Tenant admins only. Deletes the portal's own template of this email, if any.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("notice" = NoticeView, Path, description = "The email"),
    ),
    responses(
        (status = 204, description = "The default template is used"),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal or email", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn reset(
    mut tx: TenantTx,
    ApiPath((id, notice)): ApiPath<(Uuid, NoticeView)>,
) -> Result<StatusCode, Problem> {
    let portal = managed_portal(&mut tx, id).await?;
    let notice = notice.notice();
    if repo::reset(&mut tx, portal.id, notice).await? {
        tracing::info!(
            target: "audit",
            actor = %tx.account_id(),
            portal = %portal.id,
            notice = notice.as_str(),
            "portal email template reset"
        );
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/v1/portals/{id}/email-templates/{notice}/preview`.
#[utoipa::path(
    post,
    path = "/portals/{id}/email-templates/{notice}/preview",
    tag = TAG,
    security(("session" = []), ("bearer" = ["admin"])),
    operation_id = "previewPortalEmailTemplate",
    summary = "Preview a template of an email",
    description = "Tenant admins only. Renders a template, saved or not, in one language with made-up \
                   values, as a requester signed in on the portal would receive it. Validated as when saved.",
    params(
        ("id" = Uuid, Path, description = "Id of the portal"),
        ("notice" = NoticeView, Path, description = "The email"),
    ),
    request_body = PreviewBody,
    responses(
        (status = 200, description = "The email", body = PreviewView),
        (status = 400, description = INVALID, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 403, description = FORBIDDEN, body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 404, description = "No such portal or email", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn preview(
    State(state): State<AppState>,
    mut tx: TenantTx,
    ApiPath((id, notice)): ApiPath<(Uuid, NoticeView)>,
    ApiJson(body): ApiJson<PreviewBody>,
) -> Result<ApiJson<PreviewView>, Problem> {
    let portal = managed_portal(&mut tx, id).await?;
    if !domain::i18n::is_supported(&body.locale) {
        return Err(Problem::validation(vec![FieldError::new(
            "locale",
            "unsupported_locale",
        )]));
    }
    let template = body.template(notice.notice())?;
    let values = Values::sample(&body.locale, &portal.name);
    let link = portal_page(
        &state,
        tx.slug(),
        &portal.slug,
        &format!("requests/{}", values.key),
    );
    let fallback = tx.default_locale().to_owned();
    tx.commit().await?;
    let email = render(&template, &body.locale, &fallback, &values, &link, Reader::Member);
    Ok(ApiJson(PreviewView {
        subject: email.subject,
        html: email.fragment,
        text: email.text,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_preview_body_holds_a_template_and_a_language() {
        let body: PreviewBody = serde_json::from_value(json!({
            "format": "text",
            "subjectTranslations": {"fr": "Reçue", "en": "Received"},
            "bodyTranslations": {"fr": "Bonjour", "en": "Hello"},
            "locale": "en",
        }))
        .unwrap();
        assert_eq!(body.locale, "en");
        assert!(body.template(Notice::Received).is_ok());
    }

    #[test]
    fn the_default_template_is_shown_until_the_portal_writes_its_own() {
        let view = TemplateView::new(Notice::Commented, None);
        assert!(!view.customized);
        assert_eq!(view.format, FormatView::Text);
        assert!(view.variables.contains(&"comment".to_owned()));
        assert!(
            view.body_translations["en"]
                .as_str()
                .unwrap()
                .contains("{{comment}}")
        );
    }

    #[test]
    fn an_unreadable_body_is_invalid_at_its_field() {
        let body = TemplateBody {
            format: FormatView::Rich,
            subject_translations: Labels::from([
                ("fr".to_owned(), "x".to_owned()),
                ("en".to_owned(), "x".to_owned()),
            ]),
            body_translations: BTreeMap::from([("fr".to_owned(), json!("not a document"))]),
        };
        let problem = body.template(Notice::Received).unwrap_err();
        assert_eq!(problem.errors[0].field, "bodyTranslations.fr");
        assert_eq!(problem.errors[0].code, "invalid");
    }
}
