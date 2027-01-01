//! Real time (specification §12, L05-US08): `GET /api/v1/events`, a
//! Server-Sent Events stream of the signals of the signed-in member's
//! tenant (`infra::events`).
//!
//! Each API instance reads the Valkey stream of a tenant once, however many
//! browsers follow it ([`Realtime`]), and hands the signals to each
//! connection, which keeps those its member may see: tickets of projects
//! they see (tenant admins: all), their own new notifications, and the
//! dashboards that changed (L14-US04: only their id, so that a page showing
//! one reads it again, and finds out if it is no longer shared), how their
//! own background bulk actions move on (L15-US05), and between which days
//! the workload changed (L18-US02: neither whose nor on which project, so
//! that nothing tells of one they do not see). A browser
//! that reconnects sends `Last-Event-ID` and gets exactly what it missed;
//! if the log no longer holds it, a `resync` event tells it to read
//! everything again. Signals carry no data: the browser reads it through
//! the API. A connection ends after [`MAX_LIFETIME`]: the browser reconnects
//! at once, its session checked again.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use domain::permissions::Permission;
use infra::events::{Entry, EventLog, Topic, id_order, is_stream_id};
use infra::uuid::Uuid;
use infra::valkey::Valkey;
use serde::Serialize;
use tokio::sync::{broadcast, mpsc};
use tokio_stream::wrappers::ReceiverStream;
use utoipa::ToSchema;

use crate::nodes::is_tenant_admin;
use crate::problem::{ErrorCode, PROBLEM_JSON, Problem, ProblemBody};
use crate::tenant::{AppState, TenantTx};

const TAG: &str = "events";
/// How long a connection lasts before the browser opens a new one.
pub const MAX_LIFETIME: Duration = Duration::from_secs(10 * 60);
/// Streams an account may follow at once in a tenant, through one instance: a
/// browser opens one per tab.
pub const MAX_STREAMS_PER_ACCOUNT: usize = 20;
/// Streams of one tenant at once, through one instance.
const MAX_STREAMS_PER_TENANT: usize = 5_000;
/// How long a permission found stays trusted by a connection.
const PERMISSION_TTL: Duration = Duration::from_secs(60);
/// How long a read of the Valkey stream waits for signals.
const WAIT_MS: u64 = 1_000;

/// The readers of the event logs of the tenants this instance's browsers
/// follow: one per tenant, shared by its connections, stopped when none is
/// left.
pub struct Realtime {
    log: EventLog,
    channels: Mutex<HashMap<Uuid, broadcast::Sender<Entry>>>,
    /// The open streams, per tenant and account.
    streams: Mutex<HashMap<Uuid, HashMap<Uuid, usize>>>,
}

/// An open stream, counted until dropped.
struct Stream {
    realtime: Arc<Realtime>,
    tenant: Uuid,
    account: Uuid,
}

impl Drop for Stream {
    fn drop(&mut self) {
        let mut streams = self
            .realtime
            .streams
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(accounts) = streams.get_mut(&self.tenant) else {
            return;
        };
        if let Some(open) = accounts.get_mut(&self.account) {
            *open -= 1;
            if *open == 0 {
                accounts.remove(&self.account);
            }
        }
        if accounts.is_empty() {
            streams.remove(&self.tenant);
        }
    }
}

impl std::fmt::Debug for Realtime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Realtime")
            .field("log", &self.log)
            .finish_non_exhaustive()
    }
}

impl Realtime {
    pub fn new(valkey: Valkey, prefix: &str) -> Self {
        Self {
            log: EventLog::new(valkey, prefix),
            channels: Mutex::new(HashMap::new()),
            streams: Mutex::new(HashMap::new()),
        }
    }

    /// Counts one more stream of `account` in `tenant`; `None` when one of
    /// them has too many.
    fn open(self: &Arc<Self>, tenant: Uuid, account: Uuid) -> Option<Stream> {
        let mut streams = self
            .streams
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let accounts = streams.entry(tenant).or_default();
        let mine = accounts.get(&account).copied().unwrap_or_default();
        if mine >= MAX_STREAMS_PER_ACCOUNT || accounts.values().sum::<usize>() >= MAX_STREAMS_PER_TENANT {
            return None;
        }
        accounts.insert(account, mine + 1);
        Some(Stream {
            realtime: Arc::clone(self),
            tenant,
            account,
        })
    }

    /// The signals of `tenant` from now on.
    fn subscribe(self: &Arc<Self>, tenant: Uuid) -> broadcast::Receiver<Entry> {
        let mut channels = self
            .channels
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(sender) = channels.get(&tenant) {
            return sender.subscribe();
        }
        let (sender, receiver) = broadcast::channel(256);
        channels.insert(tenant, sender.clone());
        tokio::spawn(read(Arc::clone(self), tenant, sender));
        receiver
    }
}

/// Reads the log of `tenant` and hands its signals to `sender`'s
/// receivers, until there is none.
async fn read(realtime: Arc<Realtime>, tenant: Uuid, sender: broadcast::Sender<Entry>) {
    // Blocking reads need a connection of their own.
    let reader = realtime.log.reader();
    let key = realtime.log.key(tenant);
    let mut last = realtime
        .log
        .last_id(tenant)
        .await
        .unwrap_or_else(|_| "$".to_owned());
    loop {
        if sender.receiver_count() == 0 {
            let mut channels = realtime
                .channels
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // A connection may have subscribed meanwhile.
            if sender.receiver_count() == 0 {
                if channels.get(&tenant).is_some_and(|s| s.same_channel(&sender)) {
                    channels.remove(&tenant);
                }
                break;
            }
        }
        match EventLog::wait(&reader, &key, &last, WAIT_MS).await {
            Ok(entries) => {
                for entry in entries {
                    last.clone_from(&entry.id);
                    // No receiver right now: dropped, the loop ends next turn.
                    drop(sender.send(entry));
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, %tenant, "real-time events not read");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
    EventLog::close(&reader).await;
}

/// What a browser receives: which ticket changed, that the member has new
/// notifications, which dashboard changed, that one of their bulk actions
/// moved on, or that the workload changed.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = RealtimeSignal)]
pub struct SignalView {
    /// `issue`, `notifications`, `dashboard`, `bulk` or `workload`.
    topic: String,
    /// `issue.updated`, `comment.created`…
    #[schema(required = true)]
    kind: Option<String>,
    #[schema(required = true)]
    issue_id: Option<Uuid>,
    #[schema(required = true)]
    issue_key: Option<String>,
    /// The ticket's project (one the member sees): a Gantt follows the
    /// changes of its projects (L12-US06).
    #[schema(required = true)]
    project_id: Option<Uuid>,
    /// Who changed it; the member's own changes come back too.
    #[schema(required = true)]
    actor_id: Option<Uuid>,
    /// The dashboard that changed (`dashboard`): `kind` says how
    /// (`dashboard.updated`, `dashboard.renamed`, `dashboard.shared`,
    /// `dashboard.deleted`).
    #[schema(required = true)]
    dashboard_id: Option<Uuid>,
    /// The member's bulk action that moved on (`bulk`): `kind` is
    /// `bulk.progressed`, or `bulk.completed` once every ticket is done.
    #[schema(required = true)]
    bulk_id: Option<Uuid>,
    /// The first day whose load or capacity may have changed (`workload`).
    #[schema(required = true, example = "2027-01-04")]
    from: Option<String>,
    /// The last one, included.
    #[schema(required = true, example = "2027-01-10")]
    until: Option<String>,
}

/// Who a connection is for.
struct Viewer {
    state: AppState,
    tenant: Uuid,
    account: Uuid,
    admin: bool,
    /// Projects already checked, with when.
    seen: HashMap<Uuid, (bool, Instant)>,
}

impl Viewer {
    /// Whether the member may see a signal about `project`.
    async fn sees(&mut self, project: Uuid) -> bool {
        if self.admin {
            return true;
        }
        if let Some((sees, at)) = self.seen.get(&project)
            && at.elapsed() < PERMISSION_TTL
        {
            return *sees;
        }
        let sees = self.check(project).await.unwrap_or(false);
        self.seen.insert(project, (sees, Instant::now()));
        sees
    }

    async fn check(&self, project: Uuid) -> Result<bool, infra::sqlx::Error> {
        let mut tx = infra::db::begin_tenant_tx(&self.state.pool, self.tenant).await?;
        infra::db::set_account(&mut tx, self.account).await?;
        let roles = self
            .state
            .grants
            .roles_of(&mut tx, self.account, Some(project))
            .await?;
        let permissions = infra::roles::permissions_of(&mut tx, &roles).await?;
        tx.commit().await?;
        Ok(permissions.contains(Permission::View))
    }

    /// The event to send for `entry`, if the member may see it.
    async fn event_of(&mut self, entry: &Entry) -> Option<Event> {
        let signal = &entry.signal;
        let topic = match signal.topic {
            Topic::Issue => {
                if !self.sees(signal.project_id?).await {
                    return None;
                }
                "issue"
            }
            Topic::Notifications => {
                if !signal.recipients.contains(&self.account) {
                    return None;
                }
                "notifications"
            }
            // Its id only: the page reads it again with the member's rights.
            Topic::Dashboard => "dashboard",
            // Its requester's only.
            Topic::Bulk => {
                if !signal.recipients.contains(&self.account) {
                    return None;
                }
                "bulk"
            }
            // Its days only: the page reads them again with the member's rights.
            Topic::Workload => "workload",
        };
        let view = SignalView {
            topic: topic.to_owned(),
            kind: signal.kind.clone(),
            issue_id: signal.issue_id,
            issue_key: signal.issue_key.clone(),
            project_id: signal.project_id,
            actor_id: signal.actor_id,
            dashboard_id: signal.dashboard_id,
            bulk_id: signal.bulk_id,
            from: signal.from.clone(),
            until: signal.until.clone(),
        };
        Event::default()
            .id(entry.id.clone())
            .event(topic)
            .json_data(view)
            .ok()
    }
}

/// `GET /api/v1/events`.
#[utoipa::path(
    get,
    path = "/events",
    tag = TAG,
    security(("session" = [])),
    operation_id = "streamEvents",
    summary = "Real-time signals (Server-Sent Events)",
    description = "A `text/event-stream` of the changes of the member's tenant they may see: \
                   `issue` (a ticket of a project they see changed: `issueId`, `issueKey`, \
                   `kind`, `actorId`), `notifications` (they have new ones), `dashboard` (a \
                   dashboard changed: `dashboardId`, `kind`), `bulk` (a background bulk action \
                   of theirs moved on: `bulkId`, `kind`), `workload` (someone's load or capacity \
                   changed between the days `from` and `until`), `ready` (the stream \
                   is open; its id is where it starts), `resync` (signals were missed: read \
                   everything again). Signals carry no data: read it through the API. Send \
                   `Last-Event-ID` to resume. A comment line every 15 seconds keeps it open; it \
                   ends after 10 minutes, and the browser reconnects. An account follows 20 \
                   streams at once at most.",
    params(("Last-Event-ID" = Option<String>, Header, description = "The id of the last event received")),
    responses(
        (status = 200, description = "The stream", content_type = "text/event-stream", body = SignalView),
        (status = 401, description = "`unauthenticated`", body = ProblemBody, content_type = PROBLEM_JSON),
        (status = 429, description = "`too_many_requests`: too many streams open, with `Retry-After`", body = ProblemBody, content_type = PROBLEM_JSON),
    )
)]
pub async fn events(
    State(state): State<AppState>,
    tx: TenantTx,
    headers: HeaderMap,
) -> Result<Response, Problem> {
    let (tenant, account, admin) = (tx.tenant_id(), tx.account_id(), is_tenant_admin(&tx));
    tx.commit().await?;
    let realtime = Arc::clone(&state.realtime);
    let Some(counted) = realtime.open(tenant, account) else {
        return Err(Problem::new(ErrorCode::TooManyRequests)
            .with_retry_after(PERMISSION_TTL)
            .with_detail("too many real-time streams are open"));
    };
    // Subscribed first: what comes meanwhile is in the replay or the channel.
    let mut live = realtime.subscribe(tenant);
    let resumed = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .filter(|id| is_stream_id(id))
        .map(str::to_owned);
    let mut start = match &resumed {
        Some(id) => id.clone(),
        None => realtime.log.last_id(tenant).await?,
    };
    let missed = realtime.log.since(tenant, &start).await?;
    if missed.gap && missed.entries.is_empty() {
        // Everything is read again: nothing before now is told.
        start = realtime.log.last_id(tenant).await?;
    }
    let (out, stream) = mpsc::channel::<Result<Event, std::convert::Infallible>>(64);
    let mut viewer = Viewer {
        state: state.clone(),
        tenant,
        account,
        admin,
        seen: HashMap::new(),
    };
    let follow = async move {
        let _counted = counted;
        let mut last = start.clone();
        let first = if missed.gap {
            Event::default().id(start.clone()).event("resync").data("{}")
        } else {
            Event::default().id(start.clone()).event("ready").data("{}")
        };
        if out.send(Ok(first)).await.is_err() {
            return;
        }
        for entry in missed.entries {
            last.clone_from(&entry.id);
            if let Some(event) = viewer.event_of(&entry).await
                && out.send(Ok(event)).await.is_err()
            {
                return;
            }
        }
        loop {
            let entry = tokio::select! {
                () = out.closed() => return,
                entry = live.recv() => entry,
            };
            match entry {
                Ok(entry) => {
                    if id_order(&entry.id, &last) != std::cmp::Ordering::Greater {
                        continue;
                    }
                    last.clone_from(&entry.id);
                    if let Some(event) = viewer.event_of(&entry).await
                        && out.send(Ok(event)).await.is_err()
                    {
                        return;
                    }
                }
                // Too slow to follow: the browser reads everything again.
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    let resync = Event::default().id(last.clone()).event("resync").data("{}");
                    if out.send(Ok(resync)).await.is_err() {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return,
            }
        }
    };
    // The replay counts too: a browser that reads slowly ends like the others.
    tokio::spawn(tokio::time::timeout(MAX_LIFETIME, follow));
    Ok(Sse::new(ReceiverStream::new(stream))
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response())
}
