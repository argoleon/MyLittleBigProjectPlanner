//! Linking two tickets (L05-US03): the link, its `issue.linked` event and
//! the history of both. Callers check who links them and that the link
//! closes no cycle.

use domain::links::{Link, Relation};
use sqlx::postgres::PgConnection;
use uuid::Uuid;

use crate::audit::Author;
use crate::issues::Issue;
use crate::links::{self as repo, Exists, StoredLink};

/// Stores `link` between `issue` and `other` as `account`.
pub async fn add(
    conn: &mut PgConnection,
    author: Author,
    account: Uuid,
    link: &Link,
    lag_days: i32,
    issue: &Issue,
    other: &Issue,
) -> Result<Result<StoredLink, Exists>, sqlx::Error> {
    let stored = match repo::insert(conn, crate::id::new_id(), link, lag_days, account).await? {
        Ok(stored) => stored,
        Err(exists) => return Ok(Err(exists)),
    };
    let from_source = stored.source_id == issue.id;
    let (source, target) = if from_source {
        (issue, other)
    } else {
        (other, issue)
    };
    crate::outbox::record(
        conn,
        &crate::outbox::Event {
            kind: "issue.linked",
            aggregate_type: "issue",
            aggregate_id: stored.source_id,
            payload: serde_json::json!({
                "linkId": stored.id,
                "linkType": stored.link_type.as_str(),
                "sourceId": stored.source_id,
                "targetId": stored.target_id,
                "lagDays": stored.lag_days,
                "sourceKey": source.key,
                "targetKey": target.key,
            }),
            actor_id: Some(account),
        },
    )
    .await?;
    for (ticket, linked, reads) in [(issue, other, from_source), (other, issue, !from_source)] {
        let entry = super::history::link(true, Relation::of(stored.link_type, reads), linked.id);
        crate::audit::record(conn, ticket.id, author, &[entry]).await?;
    }
    tracing::info!(target: "audit", actor = %account, link = %stored.id, source = %source.key, target = %target.key, "tickets linked");
    Ok(Ok(stored))
}
