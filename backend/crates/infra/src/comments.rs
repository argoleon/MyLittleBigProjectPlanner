//! SQL of comments (L05-US04). Row-level security scopes every query to the
//! current tenant.

use domain::comments::Visibility;
use sqlx::postgres::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

/// Who wrote a comment: a member, a transition's "add a comment", or an
/// automation rule (P02-US03).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Member,
    Transition,
    Automation,
}

impl Source {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Member => "member",
            Self::Transition => "transition",
            Self::Automation => "automation",
        }
    }
}

/// A comment as stored, with its author's name.
#[derive(Debug, Clone, PartialEq)]
pub struct Comment {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub author_id: Option<Uuid>,
    pub author_name: Option<String>,
    /// Who wrote it at the source of an import, without an account here.
    pub external_author: Option<String>,
    /// Written on a portal without an account (L13-US05): the requester,
    /// kept once its tickets are attached to the account of its email.
    pub anonymous_requester_id: Option<Uuid>,
    /// The email of that requester; None once erased.
    pub anonymous_requester_email: Option<String>,
    pub visibility: Visibility,
    pub source: Source,
    /// The rich text document; none once deleted.
    pub content: Option<serde_json::Value>,
    pub content_html: Option<String>,
    pub mentions: Vec<Uuid>,
    pub edited_at: Option<OffsetDateTime>,
    pub deleted_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub version: i64,
}

/// What a comment holds when written or edited.
#[derive(Debug, Clone, PartialEq)]
pub struct Written<'a> {
    pub visibility: Visibility,
    pub content: &'a serde_json::Value,
    pub content_html: &'a str,
    pub mentions: &'a [Uuid],
}

struct Row {
    id: Uuid,
    issue_id: Uuid,
    author_id: Option<Uuid>,
    author_name: Option<String>,
    external_author: Option<String>,
    anonymous_requester_id: Option<Uuid>,
    anonymous_requester_email: Option<String>,
    visibility: String,
    source: String,
    content: Option<serde_json::Value>,
    content_html: Option<String>,
    mentions: Vec<Uuid>,
    edited_at: Option<OffsetDateTime>,
    deleted_at: Option<OffsetDateTime>,
    created_at: OffsetDateTime,
    version: i64,
}

impl From<Row> for Comment {
    fn from(r: Row) -> Self {
        Self {
            id: r.id,
            issue_id: r.issue_id,
            author_id: r.author_id,
            author_name: r.author_name,
            external_author: r.external_author,
            anonymous_requester_id: r.anonymous_requester_id,
            anonymous_requester_email: r.anonymous_requester_email,
            visibility: Visibility::parse(&r.visibility).unwrap_or_default(),
            source: match r.source.as_str() {
                "transition" => Source::Transition,
                "automation" => Source::Automation,
                _ => Source::Member,
            },
            content: r.content,
            content_html: r.content_html,
            mentions: r.mentions,
            edited_at: r.edited_at,
            deleted_at: r.deleted_at,
            created_at: r.created_at,
            version: r.version,
        }
    }
}

/// Writes a comment on the ticket `issue` by `author`; it as stored.
pub async fn insert(
    conn: &mut PgConnection,
    id: Uuid,
    issue: Uuid,
    author: Uuid,
    source: Source,
    written: &Written<'_>,
) -> Result<Comment, sqlx::Error> {
    sqlx::query!(
        r#"
        INSERT INTO comment (id, tenant_id, issue_id, author_id, visibility, source, content, content_html, mentions)
        VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, $7, $8)
        "#,
        id,
        issue,
        author,
        written.visibility.as_str(),
        source.as_str(),
        written.content,
        written.content_html,
        written.mentions
    )
    .execute(&mut *conn)
    .await?;
    find(conn, id).await?.ok_or(sqlx::Error::RowNotFound)
}

/// Writes the public comment of the requester without an account
/// `requester` on the ticket `issue`; it as stored.
pub async fn insert_by_requester(
    conn: &mut PgConnection,
    id: Uuid,
    issue: Uuid,
    requester: Uuid,
    written: &Written<'_>,
) -> Result<Comment, sqlx::Error> {
    sqlx::query!(
        r#"
        INSERT INTO comment
            (id, tenant_id, issue_id, anonymous_requester_id, visibility, source, content, content_html, mentions)
        VALUES ($1, app_current_tenant(), $2, $3, 'public', 'member', $4, $5, '{}')
        "#,
        id,
        issue,
        requester,
        written.content,
        written.content_html
    )
    .execute(&mut *conn)
    .await?;
    find(conn, id).await?.ok_or(sqlx::Error::RowNotFound)
}

/// The comment `id`.
pub async fn find(conn: &mut PgConnection, id: Uuid) -> Result<Option<Comment>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        r#"
        SELECT c.id, c.issue_id, c.author_id, app_member_name(c.author_id) AS "author_name?",
               c.external_author, c.anonymous_requester_id, r.email AS "anonymous_requester_email?", c.visibility, c.source, c.content,
               c.content_html, c.mentions, c.edited_at, c.deleted_at, c.created_at, c.version
        FROM comment c LEFT JOIN anonymous_requester r ON r.id = c.anonymous_requester_id
        WHERE c.id = $1
        "#,
        id
    )
    .fetch_optional(conn)
    .await
    .map(|row| row.map(Comment::from))
}

/// The comments of the ticket `issue`, oldest first; public ones only if
/// `public_only` (what the portal may show).
pub async fn of_issue(
    conn: &mut PgConnection,
    issue: Uuid,
    public_only: bool,
) -> Result<Vec<Comment>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        r#"
        SELECT c.id, c.issue_id, c.author_id, app_member_name(c.author_id) AS "author_name?",
               c.external_author, c.anonymous_requester_id, r.email AS "anonymous_requester_email?", c.visibility, c.source, c.content,
               c.content_html, c.mentions, c.edited_at, c.deleted_at, c.created_at, c.version
        FROM comment c LEFT JOIN anonymous_requester r ON r.id = c.anonymous_requester_id
        WHERE c.issue_id = $1 AND (NOT $2 OR c.visibility = 'public')
        ORDER BY c.created_at, c.id
        "#,
        issue,
        public_only
    )
    .fetch_all(conn)
    .await
    .map(|rows| rows.into_iter().map(Comment::from).collect())
}

/// Locks the comment `id` until the transaction ends; its version.
pub async fn lock(conn: &mut PgConnection, id: Uuid) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar!("SELECT version FROM comment WHERE id = $1 FOR UPDATE", id)
        .fetch_optional(conn)
        .await
}

/// Replaces what the comment `id` holds, marks it edited and bumps its
/// version; it as stored.
pub async fn update(
    conn: &mut PgConnection,
    id: Uuid,
    written: &Written<'_>,
) -> Result<Comment, sqlx::Error> {
    sqlx::query!(
        r#"
        UPDATE comment
        SET visibility = $2, content = $3, content_html = $4, mentions = $5, edited_at = now(),
            version = version + 1, updated_at = now()
        WHERE id = $1
        "#,
        id,
        written.visibility.as_str(),
        written.content,
        written.content_html,
        written.mentions
    )
    .execute(&mut *conn)
    .await?;
    find(conn, id).await?.ok_or(sqlx::Error::RowNotFound)
}

/// Deletes the comment `id` by `by`: its content goes, the placeholder
/// stays; its version is bumped.
pub async fn delete(conn: &mut PgConnection, id: Uuid, by: Uuid) -> Result<Comment, sqlx::Error> {
    sqlx::query!(
        r#"
        UPDATE comment
        SET content = NULL, content_html = NULL, mentions = '{}', deleted_at = now(), deleted_by = $2,
            version = version + 1, updated_at = now()
        WHERE id = $1
        "#,
        id,
        by
    )
    .execute(&mut *conn)
    .await?;
    find(conn, id).await?.ok_or(sqlx::Error::RowNotFound)
}
