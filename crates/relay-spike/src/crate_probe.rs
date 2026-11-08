//! Runs the must-have features through async-imap (the plan's first-choice crate).

use std::{fmt::Debug, sync::Arc, time::Duration};

use anyhow::{Context, Result};
use async_imap::{Client, Session, imap_proto::Response};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
};
use tokio_rustls::{TlsConnector, rustls};

pub struct Ctx<'a> {
    pub host: &'a str,
    pub port: u16,
    pub user: &'a str,
    pub pass: &'a str,
    pub folder: &'a str,
    pub compress: bool,
}

type Tls = tokio_rustls::client::TlsStream<TcpStream>;

pub fn run(ctx: &Ctx, expunge_one: impl FnOnce() -> Result<u32>) -> Result<Value> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(probe(ctx, expunge_one))
}

async fn login(ctx: &Ctx<'_>) -> Result<Session<Tls>> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let tcp = TcpStream::connect((ctx.host, ctx.port)).await?;
    let name = rustls::pki_types::ServerName::try_from(ctx.host.to_string())?;
    let tls = TlsConnector::from(Arc::new(config)).connect(name, tcp).await?;

    let mut client = Client::new(tls);
    client.read_response().await?.context("no greeting")?;
    Ok(client.login(ctx.user, ctx.pass).await.map_err(|(e, _)| e)?)
}

async fn probe(ctx: &Ctx<'_>, expunge_one: impl FnOnce() -> Result<u32>) -> Result<Value> {
    let mut first = login(ctx).await?;
    first.run_command_and_check_ok("ENABLE QRESYNC").await?;
    let mb = first.select_condstore(ctx.folder).await.context("select_condstore")?;
    let uidvalidity = mb.uid_validity.context("no uidvalidity")?;
    let modseq = mb.highest_modseq.context("no highest_modseq")?;
    first.logout().await.ok();

    let expunged = expunge_one()?;
    let delay: u64 = std::env::var("RESYNC_DELAY_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    tokio::time::sleep(Duration::from_secs(delay)).await;

    let session = login(ctx).await?;
    let mut out = if ctx.compress {
        let s = session.compress(|s| s).await.context("COMPRESS DEFLATE")?;
        resync_and_idle(s, ctx.folder, uidvalidity, modseq, expunged).await?
    } else {
        resync_and_idle(session, ctx.folder, uidvalidity, modseq, expunged).await?
    };
    out["compress"] = json!(ctx.compress);
    out["resync_delay_secs"] = json!(delay);
    out["select_condstore"] = json!({ "uidvalidity": uidvalidity, "highest_modseq": modseq });
    Ok(out)
}

async fn resync_and_idle<T>(
    mut session: Session<T>,
    folder: &str,
    uidvalidity: u32,
    modseq: u64,
    expunged: u32,
) -> Result<Value>
where
    T: AsyncRead + AsyncWrite + Unpin + Debug + Send,
{
    session.run_command_and_check_ok("ENABLE QRESYNC").await.context("ENABLE QRESYNC")?;
    let id = session
        .run_command(format!("SELECT \"{folder}\" (QRESYNC ({uidvalidity} {modseq}))"))
        .await?;
    let mut vanished_earlier = false;
    let mut status_ok = false;
    let mut seen = vec![];
    while let Some(r) = session.read_response().await? {
        seen.push(format!("{:?}", r.parsed()));
        match r.parsed() {
            Response::Vanished { earlier, uids } => {
                if *earlier && uids.iter().any(|u| u.contains(&expunged)) {
                    vanished_earlier = true;
                }
            }
            Response::Done { tag, status, .. } if *tag == id => {
                status_ok = matches!(status, async_imap::imap_proto::Status::Ok);
                break;
            }
            _ => {}
        }
    }

    session.select("INBOX").await?;
    let mut idle = session.idle();
    idle.init().await.context("IDLE init")?;
    let (wait, stop) = idle.wait_with_timeout(Duration::from_secs(3));
    let idle_result = format!("{:?}", wait.await?);
    drop(stop);
    let mut session = idle.done().await.context("IDLE done")?;
    session.logout().await.ok();

    Ok(json!({
        "crate": "async-imap 0.12 (runtime-tokio, compress)",
        "qresync_select_ok": status_ok,
        "vanished_earlier_parsed": vanished_earlier,
        "expunged_uid": expunged,
        "qresync_select_responses": seen,
        "idle": idle_result,
    }))
}
