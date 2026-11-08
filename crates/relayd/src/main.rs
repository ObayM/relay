mod config;
mod mime;

use axum::{Json, Router, routing::get};
use relay_proto::{Health, HealthStatus};
use tower_http::services::{ServeDir, ServeFile};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let cfg = config::Config::load()?;
    tracing::info!(listen = %cfg.server.listen, "starting relayd");

    let web = &cfg.server.web_dir;
    let spa = ServeDir::new(web).fallback(ServeFile::new(web.join("index.html")));
    let app = Router::new()
        .route("/health", get(health))
        .fallback_service(spa);

    let listener = tokio::net::TcpListener::bind(cfg.server.listen).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

async fn shutdown() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
}

async fn health() -> Json<Health> {
    Json(Health {
        status: HealthStatus::Ok,
        version: env!("CARGO_PKG_VERSION").into(),
        imap_connected: false,
        last_idle_event_secs: None,
        outbox_overdue: 0,
    })
}
