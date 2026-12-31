//! `acdd-gw serve` foreground/daemon channel supervisor subcommand.

use crate::channels::{
    BackoffPolicy, ChannelSupervisor, InboundDispatchSink, InboundFrame, OutboundFrame,
};
use crate::config::GwConfig;
use crate::secrets::SecretBroker;
use acdd_core::errors::{AcddError, ErrorCode::GuardIsolationUnavailable as GwErr};
use clap::Args;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::watch;

#[derive(Debug, Args)]
pub(super) struct ServeArgs {
    #[arg(long, default_value = "gw.yaml")]
    config: PathBuf,
}

struct StderrAuditSink;
impl InboundDispatchSink for StderrAuditSink {
    fn on_inbound(&self, ch: &str, f: InboundFrame) -> Option<OutboundFrame> {
        eprintln!(
            "acdd-gw channel={ch} event=inbound id={} sender={}",
            f.id, f.sender
        );
        None
    }
}

pub(super) fn run_serve(args: ServeArgs) -> Result<(), AcddError> {
    let cfg = GwConfig::load(&args.config)?;
    let broker = SecretBroker::from_env(cfg.gopass_allowed_prefix.clone());
    let sink = Arc::new(StderrAuditSink);
    let sup = Arc::new(ChannelSupervisor::new(
        cfg,
        broker,
        sink,
        BackoffPolicy::default(),
    )?);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| AcddError::new(GwErr, format!("runtime: {e}")))?;
    rt.block_on(async move {
        let (tx, rx) = watch::channel(false);
        let sig = tokio::spawn(async move {
            wait_shutdown_signal().await;
            tx.send_replace(true);
        });
        let res = sup.run(rx).await;
        sig.abort();
        res
    })
}

async fn wait_shutdown_signal() {
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = term.recv() => {} }
        return;
    }
    drop(tokio::signal::ctrl_c().await);
}
