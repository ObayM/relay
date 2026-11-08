pub mod conn;
pub mod sync;

use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
    time::Duration,
};

use anyhow::Result;
use async_imap::extensions::idle::IdleResponse;
use rusqlite::OptionalExtension;
use tokio::{sync::mpsc, time::Instant};

use crate::{
    config::Config,
    db::{Db, now_ms},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Job {
    SyncFolder(i64),
    SyncAll,
}

#[derive(Default)]
pub struct Status {
    pub worker_connected: AtomicBool,
    pub idle_connected: AtomicBool,
    pub last_idle_event_ms: AtomicI64,
}

pub struct Engine {
    pub jobs: mpsc::UnboundedSender<Job>,
    pub status: Arc<Status>,
}

pub fn start(cfg: Arc<Config>, db: Db, proxy_key: Vec<u8>) -> Engine {
    let (tx, rx) = mpsc::unbounded_channel();
    let status = Arc::new(Status::default());
    tokio::spawn(worker(cfg.clone(), db.clone(), proxy_key, rx, status.clone()));
    tokio::spawn(idle(cfg, db, tx.clone(), status.clone()));
    Engine { jobs: tx, status }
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

async fn worker(cfg: Arc<Config>, db: Db, key: Vec<u8>, mut rx: mpsc::UnboundedReceiver<Job>, status: Arc<Status>) {
    let mut backoff = Backoff(0);
    loop {
        match run_worker(&cfg, &db, &key, &mut rx, &status, &mut backoff).await {
            Ok(()) => return,
            Err(e) => tracing::warn!(error = format!("{e:#}"), "imap worker disconnected"),
        }
        status.worker_connected.store(false, Ordering::Relaxed);
        backoff.wait().await;
    }
}

async fn run_worker(
    cfg: &Config,
    db: &Db,
    key: &[u8],
    rx: &mut mpsc::UnboundedReceiver<Job>,
    status: &Status,
    backoff: &mut Backoff,
) -> Result<()> {
    let s = conn::connect(&cfg.imap, &cfg.account).await?;
    let own_domain = cfg.account.user.rsplit('@').next().unwrap_or("").to_ascii_lowercase();
    let mut w = sync::Worker::new(s, db.clone(), own_domain, key.to_vec());
    status.worker_connected.store(true, Ordering::Relaxed);
    w.discover().await?;
    w.sync_all().await?;
    backoff.0 = 0;
    tracing::info!("initial sync done");

    let poll = Duration::from_secs(cfg.imap.poll_secs);
    let mut next_poll = Instant::now() + poll;
    loop {
        let mut jobs = BTreeSet::new();
        while let Ok(j) = rx.try_recv() {
            jobs.insert(j);
        }
        if !jobs.is_empty() {
            run_jobs(&mut w, jobs).await?;
            continue;
        }
        if w.fetch_bodies().await? > 0 {
            continue;
        }
        tokio::select! {
            j = rx.recv() => match j {
                Some(j) => run_jobs(&mut w, BTreeSet::from([j])).await?,
                None => return Ok(()),
            },
            _ = tokio::time::sleep_until(next_poll) => {
                for id in w.poll().await? {
                    w.sync_folder(id).await?;
                }
                next_poll = Instant::now() + poll;
            }
        }
    }
}

async fn run_jobs(w: &mut sync::Worker, jobs: BTreeSet<Job>) -> Result<()> {
    if jobs.contains(&Job::SyncAll) {
        w.discover().await?;
        return w.sync_all().await;
    }
    for j in jobs {
        if let Job::SyncFolder(id) = j {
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

/// PLAN 7.4 connection A: IDLE on INBOX, turn pushes into sync jobs, NOOP every 10 minutes.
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
            let (wait, _stop) = handle.wait_with_timeout(Duration::from_secs(10 * 60));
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
