mod api;
mod config;
mod contacts;
mod db;
mod hooks;
mod sorting;
mod imap;
mod mime;
mod ops;
mod parts_cache;
mod proxy;
mod push;
mod search;
mod send;

use std::sync::{Arc, atomic::Ordering};

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderValue, header},
    middleware::{self, Next},
    response::Response,
    routing::get,
};
use relay_proto::{Health, HealthStatus};
use tower_http::services::{ServeDir, ServeFile};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let cfg = Arc::new(config::Config::load()?);
    let db = db::Db::open(&cfg.storage.data_dir)?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("token") {
        return api::auth::token_cli(&db, &args[1..]);
    }
    tracing::info!(listen = %cfg.server.listen, "starting relayd");

    tokio::spawn(db::backup_loop(db.clone(), cfg.storage.data_dir.join("backups")));
    let proxy_key = db.secret("proxy_hmac", 32)?;
    let engine = imap::start(cfg.clone(), db.clone(), proxy_key.clone());
    tokio::spawn(ops::snooze_loop(db.clone(), engine.jobs.clone()));
    send::seed_identity(&db, &cfg)?;
    push::init(db.clone(), &cfg.account.user)?;
    tokio::spawn(contacts::rebuild_loop(db.clone()));
    let sorted = Arc::new(tokio::sync::Notify::new());
    tokio::spawn(push::mail_loop(db.clone(), sorted.clone()));
    tokio::spawn(sorting::sort_loop(db.clone(), engine.jobs.clone(), sorted));
    tokio::spawn(hooks::mail_loop(hooks::init(db.clone(), &cfg, engine.jobs.clone())));
    send::start(send::Ctx { db: db.clone(), cfg: cfg.clone(), engine: engine.clone(), proxy_key: proxy_key.clone() });
    let images = proxy::ImageCache::new(cfg.storage.data_dir.join("images"), cfg.storage.image_cache_mb * 1024 * 1024)?;
    let state = Arc::new(api::AppState {
        db: db.clone(),
        cfg: cfg.clone(),
        engine: engine.clone(),
        proxy_key: proxy_key.clone(),
        images,
        parts: parts_cache::PartCache::new(cfg.storage.data_dir.join("parts"), cfg.storage.attachment_cache_mb * 1024 * 1024)?,
        next_conn: Default::default(),
    });

    let web = &cfg.server.web_dir;
    let spa = ServeDir::new(web).fallback(ServeFile::new(web.join("index.html")));
    let app = Router::new()
        .route("/health", get(health))
        .with_state(engine.status.clone())
        .merge(api::router(state))
        .merge(Router::new().fallback_service(spa).layer(middleware::from_fn(shell_headers)));

    let listener = tokio::net::TcpListener::bind(cfg.server.listen).await?;
    axum::serve(listener, app).with_graceful_shutdown(shutdown()).await?;
    Ok(())
}

const CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; \
    img-src 'self' data: blob:; font-src 'self'; connect-src 'self'; frame-src 'self' blob:; worker-src 'self'; \
    object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

/// PLAN 8.15: the CSP also covers the srcdoc mail iframes. Hashed assets are immutable, everything else revalidates.
async fn shell_headers(req: Request, next: Next) -> Response {
    let immutable = req.uri().path().starts_with("/assets/");
    let mut res = next.run(req).await;
    let ok = res.status().is_success();
    let h = res.headers_mut();
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(CSP));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    let cache = if immutable && ok { "public, max-age=31536000, immutable" } else { "no-cache" };
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    res
}

async fn shutdown() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
}

async fn health(State(st): State<Arc<imap::Status>>) -> Json<Health> {
    let connected = st.worker_connected.load(Ordering::Relaxed) && st.idle_connected.load(Ordering::Relaxed);
    let last = st.last_idle_event_ms.load(Ordering::Relaxed);
    Json(Health {
        status: if connected { HealthStatus::Ok } else { HealthStatus::Degraded },
        version: env!("CARGO_PKG_VERSION").into(),
        imap_connected: connected,
        last_idle_event_secs: (last > 0).then(|| ((db::now_ms() - last) / 1000) as u64),
        outbox_overdue: 0,
    })
}
