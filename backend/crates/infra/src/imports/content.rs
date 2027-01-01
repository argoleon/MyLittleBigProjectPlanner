//! The comments, the time and the files of the tickets read (P01-US02):
//! what they become, their writing, and the copy of the files to the
//! storage. Nothing here notifies anyone: no event is recorded.

use std::collections::BTreeSet;
use std::time::Duration;

use domain::audit::Origin;
use domain::comments::Visibility;
use domain::import::{Author, Finding, Loss, entries_of, file_loss};
use domain::time_tracking::COMMENT_MAX_CHARS;
use http_body_util::BodyExt;
use hyper::body::{Bytes, Incoming};
use sqlx::postgres::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use super::docs::{CommentDoc, FileDoc, WorkDoc};
use super::plan::Planner;
use super::source::SourceError;
use super::{Import, Item, Part, part};
use crate::attachments::{self, AttachmentJob, ImportedFile};
use crate::storage::{Storage, StorageError};

/// How long the source may stay silent in the middle of a file.
const READ_TIMEOUT: Duration = Duration::from_secs(60);
/// Size of the parts a large file is sent in. A smaller one is sent at once.
const PART_BYTES: usize = 8 * 1024 * 1024;

/// Some time, with the minutes of its entries, and its comment as kept.
type Work<'a> = (&'a WorkDoc, Author, Vec<i32>, Option<String>);

/// What the content of a ticket becomes.
#[derive(Debug, Clone, PartialEq)]
pub struct Ready<'a> {
    comments: Vec<(&'a CommentDoc, Author)>,
    work: Vec<Work<'a>>,
    files: Vec<(&'a FileDoc, Author)>,
    /// Brought earlier: to bring up to date, unless someone here changed
    /// them.
    known_comments: Vec<&'a CommentDoc>,
    known_work: Vec<Work<'a>>,
}

impl Ready<'_> {
    pub fn comments(&self) -> i64 {
        i64::try_from(self.comments.len()).unwrap_or(i64::MAX)
    }

    pub fn time_entries(&self) -> i64 {
        let entries: usize = self.work.iter().map(|(_, _, minutes, _)| minutes.len()).sum();
        i64::try_from(entries).unwrap_or(i64::MAX)
    }

    pub fn files(&self) -> i64 {
        i64::try_from(self.files.len()).unwrap_or(i64::MAX)
    }
}

/// What the content of `item` becomes, and what it loses: once each for the
/// ticket. Whether the files fit is [`Room`]'s.
pub fn prepare<'a>(planner: &Planner, item: &'a Item) -> (Ready<'a>, Vec<Finding>) {
    let doc = &item.doc;
    let brought = |kind, id: &str| {
        let known = item.existing.as_ref();
        known.is_some_and(|known| known.parts.contains(&part(kind, id)))
    };
    let (known_comments, new_comments): (Vec<_>, Vec<_>) = doc
        .comments
        .iter()
        .partition(|c| brought(Part::Comment, &c.external_id));
    let mut losses = BTreeSet::new();
    let mut author = |person: Option<&String>| {
        let author = planner.author(person.map(String::as_str));
        if let Author::Named(name) = &author {
            losses.insert(Finding::new(Loss::AuthorUnknown, name.clone()));
        }
        author
    };
    let comments: Vec<_> = new_comments
        .into_iter()
        .map(|c| (c, author(c.author.as_ref())))
        .collect();
    let (known_work, work): (Vec<_>, Vec<_>) = doc
        .work
        .iter()
        .map(|w| (w, entries_of(w.seconds)))
        .filter(|(_, minutes)| !minutes.is_empty())
        .map(|(w, minutes)| {
            let comment = w
                .comment
                .as_ref()
                .map(|c| c.chars().take(COMMENT_MAX_CHARS).collect::<String>());
            // What one brought earlier lost was said then.
            let by = if brought(Part::Work, &w.external_id) {
                planner.author(w.author.as_deref())
            } else {
                author(w.author.as_ref())
            };
            (w, by, minutes, comment)
        })
        .partition(|(w, ..)| brought(Part::Work, &w.external_id));
    let files = doc
        .files
        .iter()
        .filter(|f| !brought(Part::File, &f.external_id))
        .map(|f| (f, author(f.author.as_ref())))
        .collect();
    let mut lose = |lost: bool, loss: Loss| {
        if lost {
            losses.insert(Finding::new(loss, ""));
        }
    };
    lose(
        comments.iter().any(|(c, _)| c.simplified),
        Loss::CommentSimplified,
    );
    lose(
        comments.iter().any(|(c, _)| c.restricted) || work.iter().any(|(w, ..)| w.restricted),
        Loss::RestrictionLost,
    );
    lose(
        work.iter().any(|(_, _, minutes, _)| minutes.len() > 1),
        Loss::TimeSplit,
    );
    lose(
        work.iter().any(|(w, _, _, comment)| w.comment != *comment),
        Loss::TimeCommentCut,
    );
    let ready = Ready {
        comments,
        work,
        files,
        known_comments,
        known_work,
    };
    (ready, losses.into_iter().collect())
}

/// An author as stored: their account, or their name.
fn stored(author: &Author) -> (Option<Uuid>, Option<&str>) {
    match author {
        Author::Member(id) => (Some(Uuid::from_u128(*id)), None),
        Author::Named(name) => (None, Some(name)),
        Author::Nobody => (None, None),
    }
}

/// Brings what came earlier up to date with the source, apart from what was
/// changed or deleted here since.
async fn refresh(conn: &mut PgConnection, issue: Uuid, ready: &Ready<'_>) -> Result<(), sqlx::Error> {
    for comment in &ready.known_comments {
        sqlx::query!(
            r#"
            UPDATE comment
            SET content = $3, content_html = $4, edited_at = $5, version = version + 1, imported_version = version + 1
            WHERE issue_id = $1 AND external_id = $2 AND deleted_at IS NULL AND version = imported_version
              AND content_html IS DISTINCT FROM $4
            "#,
            issue,
            comment.external_id,
            comment.content,
            comment.content_html,
            comment.edited_at
        )
        .execute(&mut *conn)
        .await?;
    }
    for entry in &ready.known_work {
        let (work, _, entries, comment) = entry;
        // Of their first version: nobody here touched them.
        let replaced = sqlx::query!(
            r#"
            WITH here AS (
                SELECT sum(minutes) AS minutes, max(version) AS version,
                       bool_and(work_date = $3 AND comment IS NOT DISTINCT FROM $4) AS same
                FROM time_entry WHERE issue_id = $1 AND external_id = $2
            )
            DELETE FROM time_entry t USING here
            WHERE t.issue_id = $1 AND t.external_id = $2 AND here.version = 1
              AND NOT (here.same AND here.minutes = $5)
            "#,
            issue,
            work.external_id,
            work.date,
            comment.as_deref(),
            entries.iter().map(|m| i64::from(*m)).sum::<i64>()
        )
        .execute(&mut *conn)
        .await?;
        if replaced.rows_affected() > 0 {
            log(conn, issue, entry).await?;
        }
    }
    Ok(())
}

/// Logs the time `work` on the ticket `issue`.
async fn log(
    conn: &mut PgConnection,
    issue: Uuid,
    (work, author, entries, comment): &Work<'_>,
) -> Result<(), sqlx::Error> {
    let (account, name) = stored(author);
    for minutes in entries {
        sqlx::query!(
            r#"
            INSERT INTO time_entry (id, tenant_id, issue_id, account_id, external_author, external_id, resource_id,
                                    work_date, minutes, comment, origin, created_at)
            VALUES ($1, app_current_tenant(), $2, $3, $4, $5,
                    (SELECT r.id FROM resource r WHERE r.account_id = $3 LIMIT 1), $6, $7, $8, $9, $10)
            "#,
            crate::id::new_id(),
            issue,
            account,
            name,
            work.external_id,
            work.date,
            minutes,
            comment.as_deref(),
            Origin::Import.as_str(),
            work.created_at
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Writes `ready` on the ticket `issue`, that of `item`: its comments
/// and its time. Its files are to copy next ([`next_file`]).
pub async fn write(
    conn: &mut PgConnection,
    import: &Import,
    item: &Item,
    issue: Uuid,
    ready: &Ready<'_>,
) -> Result<(), sqlx::Error> {
    refresh(conn, issue, ready).await?;
    for (comment, author) in &ready.comments {
        let (account, name) = stored(author);
        let visibility = if comment.public {
            Visibility::Public
        } else {
            Visibility::Internal
        };
        sqlx::query!(
            r#"
            INSERT INTO comment (id, tenant_id, issue_id, author_id, external_author, external_id, visibility, source,
                                 content, content_html, mentions, edited_at, created_at,
                                 imported_version)
            VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, 'member', $7, $8, '{}', $9, $10, 1)
            ON CONFLICT (tenant_id, issue_id, external_id) WHERE external_id IS NOT NULL DO NOTHING
            "#,
            crate::id::new_id(),
            issue,
            account,
            name,
            comment.external_id,
            visibility.as_str(),
            comment.content,
            comment.content_html,
            comment.edited_at,
            comment.created_at
        )
        .execute(&mut *conn)
        .await?;
    }
    for work in &ready.work {
        log(conn, issue, work).await?;
    }
    let brought: Vec<String> = ready
        .comments
        .iter()
        .map(|(c, _)| part(Part::Comment, &c.external_id))
        .chain(ready.work.iter().map(|(w, ..)| part(Part::Work, &w.external_id)))
        .collect();
    super::remember_parts(conn, import.id, issue, &brought).await?;
    for (file, author) in &ready.files {
        let (account, name) = stored(author);
        let media_type = file
            .media_type
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty() && t.len() <= 255 && t.is_ascii())
            .unwrap_or("application/octet-stream");
        sqlx::query!(
            r#"
            INSERT INTO data_import_file (id, tenant_id, import_id, issue_id, external_key, external_id, name, size,
                                          media_type, author_id, external_author, attached_at)
            VALUES ($1, app_current_tenant(), $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            ON CONFLICT (tenant_id, import_id, issue_id, external_id) DO NOTHING
            "#,
            crate::id::new_id(),
            import.id,
            issue,
            item.external_key,
            file.external_id,
            file.name,
            i64::try_from(file.size).unwrap_or(i64::MAX),
            media_type,
            account,
            name,
            file.created_at
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

// --- Files -------------------------------------------------------------------

/// The room the files of the current tenant have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Room {
    /// The largest file accepted.
    max: u64,
    used: u64,
    quota: Option<u64>,
}

impl Room {
    pub async fn load(conn: &mut PgConnection, max: u64) -> Result<Self, sqlx::Error> {
        Ok(Self {
            max,
            used: u64::try_from(attachments::used_bytes(conn).await?).unwrap_or(0),
            quota: attachments::quota(conn)
                .await?
                .and_then(|q| u64::try_from(q).ok()),
        })
    }

    /// Why a file of `size` bytes does not fit, if so.
    pub fn loss(&self, size: u64) -> Option<Loss> {
        file_loss(size, self.max, self.used, self.quota)
    }

    /// Foresees the files of `ready`: how many fit, and the others.
    pub fn foresee(&mut self, ready: &Ready<'_>) -> (i64, Vec<Finding>) {
        let mut fit = 0;
        let mut lost = Vec::new();
        for (file, _) in &ready.files {
            if let Some(loss) = self.loss(file.size) {
                lost.push(Finding::new(loss, file.name.clone()));
            } else {
                fit += 1;
                self.used = self.used.saturating_add(file.size);
            }
        }
        (fit, lost)
    }
}

/// A file to copy from the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToCopy {
    /// Of the attachment it becomes.
    pub id: Uuid,
    pub issue_id: Uuid,
    /// The key of its ticket at the source.
    pub external_key: String,
    pub external_id: String,
    pub name: String,
    pub size: i64,
    pub media_type: String,
    pub author_id: Option<Uuid>,
    pub external_author: Option<String>,
    pub attached_at: OffsetDateTime,
}

/// The next file the import `import` has to copy.
pub async fn next_file(conn: &mut PgConnection, import: Uuid) -> Result<Option<ToCopy>, sqlx::Error> {
    sqlx::query_as!(
        ToCopy,
        r#"
        SELECT id, issue_id, external_key, external_id, name, size, media_type, author_id, external_author, attached_at
        FROM data_import_file WHERE import_id = $1 ORDER BY id LIMIT 1
        "#,
        import
    )
    .fetch_optional(conn)
    .await
}

/// Records that `file` was handled; `false` if its ticket was deleted
/// meanwhile.
pub async fn handled(conn: &mut PgConnection, file: &ToCopy) -> Result<bool, sqlx::Error> {
    let deleted = sqlx::query!("DELETE FROM data_import_file WHERE id = $1", file.id)
        .execute(conn)
        .await?;
    Ok(deleted.rows_affected() == 1)
}

/// Attaches `file`, its `size` bytes being in the storage at `object_key`,
/// and queues its scan: nobody downloads it before.
pub async fn attach(
    conn: &mut PgConnection,
    import: Uuid,
    file: &ToCopy,
    size: u64,
    object_key: &str,
) -> Result<(), sqlx::Error> {
    attachments::insert_imported(
        conn,
        &ImportedFile {
            id: file.id,
            issue_id: file.issue_id,
            external_id: &file.external_id,
            name: &file.name,
            size: i64::try_from(size).unwrap_or(i64::MAX),
            media_type: &file.media_type,
            object_key,
            uploaded_by: file.author_id,
            external_author: file.external_author.as_deref(),
            created_at: file.attached_at,
        },
    )
    .await?;
    let brought = [part(Part::File, &file.external_id)];
    super::remember_parts(conn, import, file.issue_id, &brought).await?;
    let payload = serde_json::to_value(AttachmentJob {
        attachment_id: file.id,
    })
    .map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
    crate::jobs::enqueue(conn, attachments::SCAN_JOB, &payload).await?;
    Ok(())
}

/// Why a file could not be copied.
#[derive(Debug)]
pub enum CopyError {
    Source(SourceError),
    Storage(StorageError),
}

impl From<StorageError> for CopyError {
    fn from(err: StorageError) -> Self {
        Self::Storage(err)
    }
}

/// Copies `body` to the object `object_key` as it comes, `max` bytes at
/// most: its size, `None` if it is larger. Nothing is left of it then, nor
/// after an error.
pub async fn copy(
    storage: &Storage,
    object_key: &str,
    body: Incoming,
    max: u64,
) -> Result<Option<u64>, CopyError> {
    let mut upload = Upload {
        storage,
        object_key,
        id: None,
        etags: Vec::new(),
    };
    let copied = upload.copy(body, max).await;
    if !matches!(copied, Ok(Some(_)))
        && let Some(id) = &upload.id
        && let Err(err) = storage.abort_upload(object_key, id).await
    {
        tracing::warn!(error = %err, "parts of an unfinished file left in the storage");
    }
    copied
}

struct Upload<'a> {
    storage: &'a Storage,
    object_key: &'a str,
    /// Of an upload in several parts, once one is needed.
    id: Option<String>,
    etags: Vec<String>,
}

impl Upload<'_> {
    async fn copy(&mut self, mut body: Incoming, max: u64) -> Result<Option<u64>, CopyError> {
        let down = || CopyError::Source(SourceError::Unavailable(None));
        let mut size = 0_u64;
        let mut waiting = Vec::new();
        while let Some(frame) = tokio::time::timeout(READ_TIMEOUT, body.frame())
            .await
            .map_err(|_| down())?
        {
            let frame = frame.map_err(|_| down())?;
            let Some(data) = frame.data_ref() else { continue };
            size = size.saturating_add(data.len() as u64);
            if size > max {
                return Ok(None);
            }
            waiting.extend_from_slice(data);
            if waiting.len() >= PART_BYTES {
                self.send(std::mem::take(&mut waiting)).await?;
            }
        }
        if self.id.is_none() {
            self.storage
                .write(self.object_key, Bytes::from(waiting), "application/octet-stream")
                .await?;
            return Ok(Some(size));
        }
        if !waiting.is_empty() {
            self.send(waiting).await?;
        }
        if let Some(id) = &self.id {
            self.storage
                .finish_upload(self.object_key, id, &self.etags)
                .await?;
        }
        Ok(Some(size))
    }

    async fn send(&mut self, part: Vec<u8>) -> Result<(), StorageError> {
        let id = match &self.id {
            Some(id) => id.clone(),
            None => self
                .id
                .insert(self.storage.start_upload(self.object_key).await?)
                .clone(),
        };
        let number = u16::try_from(self.etags.len() + 1)
            .map_err(|_| StorageError::Request("too many parts".to_owned()))?;
        let etag = self
            .storage
            .upload_part(self.object_key, &id, number, Bytes::from(part))
            .await?;
        self.etags.push(etag);
        Ok(())
    }
}
