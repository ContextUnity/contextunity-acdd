//! `acdd-gw mcp --packs <p1,p2>` filtered stdio MCP proxy subcommand.

use crate::config::GwConfig;
use crate::mcp_proxy::McpProxySession;
use crate::secrets::SecretBroker;
use acdd_core::errors::{AcddError, ErrorCode::GuardIsolationUnavailable as GwErr};
use clap::Args;
use std::io::{self, BufReader};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Args)]
pub(super) struct McpArgs {
    #[arg(long, default_value = "gw.yaml")]
    config: PathBuf,
    #[arg(long, value_delimiter = ',', required = true)]
    packs: Vec<String>,
}

pub(super) fn run_mcp(args: McpArgs) -> Result<(), AcddError> {
    let cfg = GwConfig::load(&args.config)?;
    let broker = SecretBroker::from_env(cfg.gopass_allowed_prefix.clone());
    let session = Arc::new(McpProxySession::start(&cfg, &broker, &args.packs)?);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| AcddError::new(GwErr, format!("runtime: {e}")))?;
    rt.block_on(async move {
        let s = Arc::clone(&session);
        let mut serve = tokio::task::spawn_blocking(move || {
            s.serve_io(&mut BufReader::new(io::stdin().lock()), &mut io::stdout().lock())
        });
        let outcome = tokio::select! {
            res = &mut serve => res.map_err(|e| AcddError::new(GwErr, format!("mcp task: {e}")))?,
            () = async {
                #[cfg(unix)]
                if let Ok(mut t) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
                    tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = t.recv() => {} }
                    return;
                }
                drop(tokio::signal::ctrl_c().await);
            } => Ok(()),
        };
        session.shutdown();
        outcome
    })
}
