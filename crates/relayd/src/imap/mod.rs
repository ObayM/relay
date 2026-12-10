pub mod conn;
pub mod sync;

use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
    time::Duration,
};

use anyhow::{Result, anyhow};
use async_imap::extensions::idle::IdleResponse;
use relay_proto::ServerMsg;
use rusqlite::OptionalExtension;
use tokio::{
    sync::{broadcast, mpsc, oneshot},
    time::Instant,
};

use crate::{
    config::Config,
    db::{Db, now_ms},
    ops,
};

pub type FetchReply = oneshot::Sender<Result<Option<Vec<u8>>>>;

pub enum Job {
    SyncFolder(i64),
    Ops,
    /// Bodies a client is waiting for, fetched before the background queue.
    Bodies(Vec<i64>),
    /// A raw message (`section` None) or one part, straight from IMAP.
    Fetch { message_id: i64, section: Option<String>, reply: FetchReply },
    /// APPEND a message; replies with its APPENDUID.
    Append { path: String, flags: String, data: Vec<u8>, reply: oneshot::Sender<Result<Option<u32>>> },
    Expunge { path: String, uid: u32 },
    /// Sets a flag bit locally and its IMAP flag on the server (\Answered, $Forwarded after a send).
    Flag { message_id: i64, bit: i64, flag: &'static str },
    /// Re-LIST folders, creating the sorting folders that are switched on.
    Discover,
}

#[derive(Default)]
pub struct Status {
    pub worker_connected: AtomicBool,
    pub idle_connected: AtomicBool,
    pub last_idle_event_ms: AtomicI64,
}

/// Folder each connected client is looking at, polled every `poll_active_secs`.
pub type Viewing = Arc<Mutex<HashMap<u64, i64>>>;

#[derive(Clone)]
pub struct Engine {
    pub jobs: mpsc::UnboundedSender<Job>,
    pub status: Arc<Status>,
    pub events: broadcast::Sender<ServerMsg>,
    pub viewing: Viewing,
}

pub fn start(cfg: Arc<Config>, db: Db, proxy_key: Vec<u8>) -> Engine {
    let (tx, rx) = mpsc::unbounded_channel();
    let engine = Engine {
        jobs: tx.clone(),
        status: Arc::new(Status::default()),
        events: broadcast::channel(256).0,
        viewing: Viewing::default(),
    };
    tokio::spawn(worker(cfg.clone(), db.clone(), proxy_key, rx, engine.clone()));
    tokio::spawn(idle(cfg, db, tx, engine.status.clone()));
    engine
}

struct Backoff(u32);

impl Backoff {
    async fn wait(&mut self) {
        let base = 1u64 << self.0.min(6);
        let jitter = (now_ms() % 1000) as u64;
        tokio::time::sleep(Duration::from_millis(base.min(60) * 1000 + jitter)).await;
        self.0 += 1;
    }
}

/// Lives across reconnects, so a dropped connection doesn't lose what was waiting.
#[derive(Default)]
struct Queue {
    /// Each with how many connections it has already failed on.
    direct: VecDeque<(Job, u8)>,
    ops: bool,
    want: Vec<i64>,
    folders: BTreeSet<i64>,
    discover: bool,
}

impl Queue {
    fn push(&mut self, j: Job) {
        match j {
            Job::SyncFolder(id) => {
                self.folders.insert(id);
            }
            Job::Ops => self.ops = true,
            Job::Discover => self.discover = true,
            Job::Bodies(ids) => self.want.extend(ids),
            j @ (Job::Fetch { .. } | Job::Append { .. } | Job::Expunge { .. } | Job::Flag { .. }) => self.direct.push_back((j, 0)),
        }
    }

    fn is_empty(&self) -> bool {
        self.direct.is_empty() && !self.ops && self.want.is_empty() && self.folders.is_empty() && !self.discover
    }
}

async fn worker(cfg: Arc<Config>, db: Db, key: Vec<u8>, mut rx: mpsc::UnboundedReceiver<Job>, engine: Engine) {
    let mut backoff = Backoff(0);
    let mut q = Queue::default();
    loop {
        match run_worker(&cfg, &db, &key, &mut rx, &mut q, &engine, &mut backoff).await {
            Ok(()) => return,
            Err(e) => tracing::warn!(error = format!("{e:#}"), "imap worker disconnected"),
        }
        engine.status.worker_connected.store(false, Ordering::Relaxed);
        backoff.wait().await;
    }
}

async fn run_worker(
    cfg: &Config,
    db: &Db,
    key: &[u8],
    rx: &mut mpsc::UnboundedReceiver<Job>,
    q: &mut Queue,
    engine: &Engine,
    backoff: &mut Backoff,
) -> Result<()> {
    let s = conn::connect(&cfg.imap, &cfg.account).await?;
    let own_domain = cfg.account.user.rsplit('@').next().unwrap_or("").to_ascii_lowercase();
    let mut w = sync::Worker::new(s, db.clone(), own_domain, key.to_vec());
    engine.status.worker_connected.store(true, Ordering::Relaxed);
    w.discover().await?;
    ops::run(&mut w, &engine.events).await?;
    w.sync_all().await?;
    backoff.0 = 0;
    tracing::info!("initial sync done");

    let poll = Duration::from_secs(cfg.imap.poll_secs);
    let active = Duration::from_secs(cfg.imap.poll_active_secs);
    let mut next_poll = Instant::now() + poll;
    let mut next_active = Instant::now() + active;
    loop {
        while let Ok(j) = rx.try_recv() {
            q.push(j);
        }
        if !q.is_empty() {
            run_queue(&mut w, q, &engine.events).await?;
            continue;
        }
        if w.fetch_bodies(&[]).await? > 0 {
            continue;
        }
        tokio::select! {
            j = rx.recv() => match j {
                Some(j) => q.push(j),
                None => return Ok(()),
            },
            _ = tokio::time::sleep_until(next_poll) => {
                q.folders.extend(w.poll(None).await?);
                next_poll = Instant::now() + poll;
            }
            _ = tokio::time::sleep_until(next_active) => {
                let inbox: Option<i64> =
                    db.mail().query_row("SELECT id FROM folders WHERE role = 'inbox'", [], |r| r.get(0)).optional()?;
                let mut viewed: Vec<i64> = engine.viewing.lock().unwrap().values().copied().filter(|&f| Some(f) != inbox).collect();
                viewed.sort_unstable();
                viewed.dedup();
                if !viewed.is_empty() {
                    q.folders.extend(w.poll(Some(&viewed)).await?);
                }
                next_active = Instant::now() + active;
            }
        }
    }
}

fn answer<T>(reply: oneshot::Sender<Result<T>>, r: Result<T>) -> Result<()> {
    match r {
        Ok(v) => drop(reply.send(Ok(v))),
        Err(e) if conn::is_permanent(&e) => drop(reply.send(Err(e))),
        Err(e) => {
            let _ = reply.send(Err(anyhow!("{e:#}")));
            return Err(e);
        }
    }
    Ok(())
}

const DIRECT_TRIES: u8 = 3;

/// Nobody waits on these jobs, so one that fails with the connection goes back in the queue for the next one.
fn keep(q: &mut Queue, what: &str, job: Job, tries: u8, r: Result<()>) -> Result<()> {
    match r {
        Err(e) if conn::is_permanent(&e) => {
            tracing::warn!(error = format!("{e:#}"), "{what} refused");
            Ok(())
        }
        Err(e) => {
            if tries + 1 < DIRECT_TRIES {
                q.direct.push_front((job, tries + 1));
            } else {
                tracing::warn!(error = format!("{e:#}"), "{what} dropped after {DIRECT_TRIES} tries");
            }
            Err(e)
        }
        Ok(()) => Ok(()),
    }
}

/// Runs the highest priority tier: direct requests, then ops, then wanted bodies, then syncs.
async fn run_queue(w: &mut sync::Worker, q: &mut Queue, events: &broadcast::Sender<ServerMsg>) -> Result<()> {
    if let Some((j, tries)) = q.direct.pop_front() {
        match j {
            // Whoever asked has given up (and may have asked again), so a late APPEND would be a duplicate.
            Job::Fetch { reply, .. } if reply.is_closed() => {}
            Job::Append { reply, .. } if reply.is_closed() => {}
            Job::Fetch { message_id, section, reply } => answer(reply, w.fetch_section(message_id, section.as_deref()).await)?,
            Job::Append { path, flags, data, reply } => answer(reply, w.append(&path, &flags, &data).await)?,
            Job::Expunge { path, uid } => {
                let r = w.expunge_uid(&path, uid).await;
                keep(q, "expunge", Job::Expunge { path, uid }, tries, r)?
            }
            Job::Flag { message_id, bit, flag } => {
                let r = w.add_flag(message_id, bit, flag).await;
                keep(q, "flag", Job::Flag { message_id, bit, flag }, tries, r)?
            }
            _ => {}
        }
    } else if q.discover {
        q.discover = false;
        w.discover().await?;
    } else if q.ops {
        q.ops = false;
        ops::run(w, events).await?;
    } else if !q.want.is_empty() {
        let want = std::mem::take(&mut q.want);
        w.fetch_bodies(&want).await?;
    } else {
        for id in std::mem::take(&mut q.folders) {
            w.sync_folder(id).await?;
        }
    }
    Ok(())
}

async fn idle(cfg: Arc<Config>, db: Db, jobs: mpsc::UnboundedSender<Job>, status: Arc<Status>) {
    let mut backoff = Backoff(0);
    loop {
        if let Err(e) = run_idle(&cfg, &db, &jobs, &status, &mut backoff).await {
            tracing::warn!(error = format!("{e:#}"), "imap idle disconnected");
        }
        if jobs.is_closed() {
            return;
        }
        status.idle_connected.store(false, Ordering::Relaxed);
        backoff.wait().await;
    }
}

/// PLAN 7.4 connection A: IDLE on INBOX, turn pushes into sync jobs, NOOP every 4 minutes.
async fn run_idle(
    cfg: &Config,
    db: &Db,
    jobs: &mpsc::UnboundedSender<Job>,
    status: &Status,
    backoff: &mut Backoff,
) -> Result<()> {
    let inbox = loop {
        let id: Option<i64> = db
            .mail()
            .query_row("SELECT id FROM folders WHERE role = 'inbox'", [], |r| r.get(0))
            .optional()?;
        match id {
            Some(id) => break id,
            None => tokio::time::sleep(Duration::from_secs(2)).await,
        }
    };
    let mut s = conn::connect(&cfg.imap, &cfg.account).await?;
    s.select("INBOX").await?;
    status.idle_connected.store(true, Ordering::Relaxed);
    backoff.0 = 0;
    let _ = jobs.send(Job::SyncFolder(inbox));

    loop {
        let mut handle = s.idle();
        handle.init().await?;
        let res = {
            // Purelymail sits behind a load balancer that silently drops connections quiet for ~350s.
            let (wait, _stop) = handle.wait_with_timeout(Duration::from_secs(4 * 60));
            wait.await?
        };
        s = handle.done().await?;
        match res {
            IdleResponse::NewData(_) => {
                status.last_idle_event_ms.store(now_ms(), Ordering::Relaxed);
                if jobs.send(Job::SyncFolder(inbox)).is_err() {
                    return Ok(());
                }
            }
            IdleResponse::Timeout => s.noop().await?,
            IdleResponse::ManualInterrupt => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_that_fails_with_the_connection_is_kept_for_the_next_one() {
        let mut q = Queue::default();
        let job = || Job::Expunge { path: "Drafts".into(), uid: 7 };

        assert!(keep(&mut q, "expunge", job(), 0, Ok(())).is_ok());
        assert!(q.is_empty());

        assert!(keep(&mut q, "expunge", job(), 0, Err(anyhow::Error::new(conn::ImapNo("no such mailbox".into())))).is_ok());
        assert!(q.is_empty(), "the server said no, asking again won't help");

        assert!(keep(&mut q, "expunge", job(), 0, Err(anyhow!("connection reset"))).is_err());
        let (j, tries) = q.direct.pop_front().unwrap();
        assert!(matches!(j, Job::Expunge { uid: 7, .. }));
        assert_eq!(tries, 1);

        assert!(keep(&mut q, "expunge", job(), DIRECT_TRIES - 1, Err(anyhow!("connection reset"))).is_err());
        assert!(q.is_empty(), "given up after the last try");
    }

    #[test]
    fn waiting_jobs_keep_their_order_behind_a_retried_one() {
        let mut q = Queue::default();
        q.push(Job::Flag { message_id: 1, bit: 4, flag: "\\Answered" });
        let _ = keep(&mut q, "expunge", Job::Expunge { path: "Drafts".into(), uid: 7 }, 0, Err(anyhow!("connection reset")));
        assert!(matches!(q.direct[0].0, Job::Expunge { .. }));
        assert!(matches!(q.direct[1].0, Job::Flag { .. }));
    }
}
