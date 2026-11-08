use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum HealthStatus {
    Ok,
    Degraded,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Health {
    pub status: HealthStatus,
    pub version: String,
    pub imap_connected: bool,
    pub last_idle_event_secs: Option<u64>,
    pub outbox_overdue: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ApiError {
    pub error: ErrorBody,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Me {
    pub user: String,
    pub account: String,
    pub version: String,
    pub scopes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Addr {
    pub name: Option<String>,
    pub addr: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Folder {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub role: Option<String>,
    pub total: i64,
    pub unread: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ThreadFolder {
    pub folder_id: i64,
    pub sort_date: i64,
    pub count: i64,
    pub unread: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Thread {
    pub id: i64,
    pub subject: Option<String>,
    pub snippet: Option<String>,
    pub first_date: Option<i64>,
    pub last_date: Option<i64>,
    pub participants: Vec<Addr>,
    pub message_count: i64,
    pub unread_count: i64,
    pub starred: bool,
    pub has_attachments: bool,
    pub folders: Vec<ThreadFolder>,
    #[serde(default)]
    pub snooze_until: Option<i64>,
    /// Set when a snooze or follow-up put the thread back on top; folder sort dates are at least this.
    #[serde(default)]
    pub bumped_at: Option<i64>,
    /// Why the thread was put back on top: "snoozed" (woke up) or "no_reply" (follow-up due). Cleared on read.
    #[serde(default)]
    pub badge: Option<String>,
}

/// Message flag bits.
pub mod flags {
    pub const SEEN: i64 = 1;
    pub const FLAGGED: i64 = 2;
    pub const ANSWERED: i64 = 4;
    pub const DRAFT: i64 = 8;
    pub const DELETED: i64 = 16;
    pub const FORWARDED: i64 = 32;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MessageHeader {
    pub id: i64,
    pub thread_id: Option<i64>,
    pub folder_id: i64,
    pub msgid: Option<String>,
    pub date: Option<i64>,
    pub flags: i64,
    pub from: Option<Addr>,
    pub to: Vec<Addr>,
    pub cc: Vec<Addr>,
    pub bcc: Vec<Addr>,
    pub reply_to: Vec<Addr>,
    pub subject: Option<String>,
    pub snippet: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub list_id: Option<String>,
    pub can_unsubscribe: bool,
    pub is_bulk: bool,
    pub has_attachments: bool,
    pub size: Option<i64>,
    pub body_ready: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Part {
    pub section: String,
    pub cid: Option<String>,
    pub filename: Option<String>,
    pub mime: String,
    pub size: i64,
    pub disposition: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Body {
    pub id: i64,
    pub text: String,
    pub safe_html: Option<String>,
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ThreadPage {
    pub threads: Vec<Thread>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ThreadDetail {
    pub thread: Thread,
    pub messages: Vec<MessageHeader>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MessageDetail {
    pub header: MessageHeader,
    /// None while the body hasn't been downloaded yet; it's queued with priority.
    pub body: Option<Body>,
}

/// One changed entity with its current state. `data: None` means it was deleted.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    Folder { id: i64, data: Option<Folder> },
    Thread { id: i64, data: Option<Thread> },
    Message { id: i64, data: Option<MessageHeader> },
    BodyReady { id: i64 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Changes {
    pub from: i64,
    pub to: i64,
    pub items: Vec<Change>,
    /// Client op ids whose effects are included, so optimistic state can be dropped.
    pub ops: Vec<String>,
    /// More changes are waiting after `to`.
    pub more: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Snapshot {
    /// Change log position when this page was read. Catch up from the first page's cursor after the last page.
    pub cursor: i64,
    /// Pass as `?page=` for the next page; None on the last one.
    pub next_page: Option<String>,
    pub folders: Vec<Folder>,
    pub threads: Vec<Thread>,
    pub messages: Vec<MessageHeader>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ActionArgs {
    pub folder_id: Option<i64>,
    /// Snooze: wake time, unix ms.
    #[serde(default)]
    pub until: Option<i64>,
    /// Unsnooze: set by the scheduler so the thread comes back with a "snoozed" badge.
    #[serde(default)]
    pub wake: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ActionRequest {
    pub op_id: String,
    /// archive | trash | delete_forever | spam | not_spam | move | star | unstar | read | unread
    pub op: String,
    #[serde(default)]
    pub thread_ids: Vec<i64>,
    #[serde(default)]
    pub message_ids: Vec<i64>,
    /// The folder the user is looking at; thread moves act on the thread's messages in it.
    pub folder_id: Option<i64>,
    #[serde(default)]
    pub args: ActionArgs,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ActionAccepted {
    pub op_id: String,
    /// The op's effects are in the change log up to here; drop optimistic state once the cursor reaches it.
    pub seq: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Contact {
    pub addr: String,
    pub name: Option<String>,
    pub score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Identity {
    pub id: i64,
    pub addr: String,
    pub name: Option<String>,
    pub signature_html: Option<String>,
    pub is_default: bool,
}

/// An attachment on a draft: an upload, or a part of an existing message (forwards re-attach originals server-side).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DraftAttachment {
    #[serde(default)]
    pub upload_id: Option<String>,
    #[serde(default)]
    pub message_id: Option<i64>,
    #[serde(default)]
    pub section: Option<String>,
    pub filename: String,
    pub mime: String,
    pub size: i64,
    /// Set for pasted inline images; the HTML references them as `cid:<inline_cid>`.
    #[serde(default)]
    pub inline_cid: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Draft {
    /// Client-generated UUID.
    pub id: String,
    /// Local message id being replied to; the server derives In-Reply-To/References from it.
    #[serde(default)]
    pub reply_to: Option<i64>,
    #[serde(default)]
    pub forward_of: Option<i64>,
    pub from: Addr,
    #[serde(default)]
    pub to: Vec<Addr>,
    #[serde(default)]
    pub cc: Vec<Addr>,
    #[serde(default)]
    pub bcc: Vec<Addr>,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub html: String,
    #[serde(default)]
    pub attachments: Vec<DraftAttachment>,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Upload {
    pub id: String,
    pub filename: String,
    pub mime: String,
    pub size: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SendRequest {
    pub draft: Draft,
    /// Unix ms. None means now + the server's undo window.
    #[serde(default)]
    pub send_at: Option<i64>,
    /// Bring the thread back with a "No reply yet" badge if nobody answers within this many days.
    #[serde(default)]
    pub followup_days: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OutboxItem {
    pub id: String,
    pub draft: Draft,
    /// queued | sending | sent | failed | cancelled
    pub status: String,
    pub send_at: i64,
    pub attempts: i64,
    pub last_error: Option<String>,
    pub sent_msgid: Option<String>,
    /// Unix ms when it actually went out; later than `send_at` when the server was down.
    #[serde(default)]
    pub sent_at: Option<i64>,
}

/// `GET /api/v1/search?q=&limit=` (limit default 50, max 200). Operators are in PLAN 7.18.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SearchHit {
    pub thread_id: i64,
    /// The best matching message in the thread.
    pub message_id: i64,
    pub date: i64,
    /// Plain text around the match (not HTML).
    pub snippet: String,
    /// `[start, end)` ranges in `snippet` to highlight, in UTF-16 code units (JS string indices).
    pub marks: Vec<[u32; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SearchResults {
    /// Best first: relevance blended with recency, or newest first when the query has no words.
    pub hits: Vec<SearchHit>,
    /// Thread rows for the hits, for clients that don't have them cached.
    pub threads: Vec<Thread>,
    pub took_ms: u64,
    /// Operators the server couldn't use (unknown folder, bad size or date), shown as a hint.
    pub ignored: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ClientMsg {
    Hello {
        cursor: Option<i64>,
        #[serde(default)]
        client: Option<String>,
        #[serde(default)]
        device: Option<String>,
    },
    View { folder: Option<i64> },
    /// Pull to refresh: sync this folder now instead of waiting for the next poll.
    Refresh { folder: i64 },
    WantBodies { ids: Vec<i64> },
    Ping,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ServerMsg {
    Changes(Changes),
    Bodies { items: Vec<Body> },
    Reset,
    OpFailed { op_id: String, reason: String },
    Outbox { item: OutboxItem },
    SyncProgress { folder: i64, done: u64, total: u64 },
    Pong,
}
