//! Channel subprocess supervisor: SecretRef injection, bounded NDJSON stdio, ACLs, backoff, teardown.

use super::protocol::{
    encode_in_frame, parse_out_frame, read_bounded_line, BackoffPolicy, BoundedLine,
    ChannelInFrame, ChannelOutFrame, InboundFrame, OutboundFrame, SenderAcl,
    MAX_NDJSON_FRAME_BYTES,
};
use crate::config::{ChannelConfig, GwConfig};
use crate::exec::spawn::{spawn_with_secrets, StdioMode};
use crate::secrets::SecretBroker;
use acdd_core::errors::{AcddError, ErrorCode};
use std::collections::BTreeMap;
use std::io::{self, BufReader, Write};
use std::process::{Child, ChildStdout};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;

const OUTBOUND_CAP: usize = 64;
const KILL_GRACE: Duration = Duration::from_millis(250);
type OutboundMap = RwLock<BTreeMap<String, mpsc::Sender<Vec<u8>>>>;

pub trait InboundDispatchSink: Send + Sync {
    fn on_inbound(&self, channel_id: &str, frame: InboundFrame) -> Option<OutboundFrame>;
}

trait ChannelLauncher: Send + Sync {
    fn launch(&self, broker: &SecretBroker, cfg: &ChannelConfig) -> Result<Child, AcddError>;
}

struct SubprocessLauncher;
impl ChannelLauncher for SubprocessLauncher {
    fn launch(&self, broker: &SecretBroker, cfg: &ChannelConfig) -> Result<Child, AcddError> {
        let sec = broker.resolve_map(&cfg.secrets)?;
        let res = spawn_with_secrets(&cfg.command, &cfg.args, &sec, StdioMode::Piped);
        drop(sec);
        res
    }
}

pub struct ChannelSupervisor {
    config: GwConfig,
    broker: SecretBroker,
    sink: Arc<dyn InboundDispatchSink>,
    launcher: Arc<dyn ChannelLauncher>,
    backoff: BackoffPolicy,
    outbound: OutboundMap,
}

impl ChannelSupervisor {
    pub fn new(
        config: GwConfig,
        broker: SecretBroker,
        sink: Arc<dyn InboundDispatchSink>,
        backoff: BackoffPolicy,
    ) -> Result<Self, AcddError> {
        if config.channels.is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "gw.yaml defines zero channels",
            ));
        }
        let launcher = Arc::new(SubprocessLauncher);
        let outbound = RwLock::new(BTreeMap::new());
        Ok(Self {
            config,
            broker,
            sink,
            launcher,
            backoff,
            outbound,
        })
    }

    pub fn send_outbound(&self, channel_id: &str, frame: OutboundFrame) -> Result<(), AcddError> {
        let encoded = encode_in_frame(&ChannelInFrame::Outbound(frame))?;
        let tx = self
            .outbound
            .read()
            .map_err(|_| channel_err("outbound registry poisoned"))?
            .get(channel_id)
            .cloned()
            .ok_or_else(|| channel_err(format!("channel '{channel_id}' is not running")))?;
        tx.try_send(encoded)
            .map_err(|e| channel_err(format!("send '{channel_id}': {e}")))
    }

    pub async fn run(self: &Arc<Self>, shutdown: watch::Receiver<bool>) -> Result<(), AcddError> {
        #[cfg(target_os = "linux")]
        crate::exec::process_tree::enable_subreaper();
        let mut set: JoinSet<Option<(String, u32)>> = JoinSet::new();
        for ch in self.config.channels.keys() {
            let (sup, ch, rx) = (Arc::clone(self), ch.clone(), shutdown.clone());
            set.spawn(async move { run_generation(sup, ch, 0, rx).await });
        }
        while let Some(res) = set.join_next().await {
            if let Ok(Some((ch, attempt))) = res {
                let (sup, rx) = (Arc::clone(self), shutdown.clone());
                set.spawn(async move { run_generation(sup, ch, attempt, rx).await });
            }
        }
        Ok(())
    }
}

fn channel_err(msg: impl Into<String>) -> AcddError {
    AcddError::new(ErrorCode::GuardIsolationUnavailable, msg)
}

async fn run_generation(
    sup: Arc<ChannelSupervisor>,
    ch: String,
    mut attempt: u32,
    mut shutdown: watch::Receiver<bool>,
) -> Option<(String, u32)> {
    if *shutdown.borrow() {
        return None;
    }
    let cfg = sup.config.channels.get(&ch)?.clone();
    let started = Instant::now();
    match sup.launcher.launch(&sup.broker, &cfg) {
        Ok(child) => run_single_child(&sup, &ch, &cfg, child, &mut shutdown).await,
        Err(e) => eprintln!("acdd-gw channel={ch} event=spawn_failed err={}", e.message),
    }
    if *shutdown.borrow() {
        return None;
    }
    attempt = if started.elapsed() >= sup.backoff.max {
        0
    } else {
        attempt
    };
    let delay = sup.backoff.delay_for_attempt(attempt);
    let stopped = tokio::select! {
        () = tokio::time::sleep(delay) => false,
        res = shutdown.changed() => res.is_err() || *shutdown.borrow(),
    };
    (!stopped).then_some((ch, attempt.saturating_add(1)))
}

async fn run_single_child(
    sup: &Arc<ChannelSupervisor>,
    ch: &str,
    cfg: &ChannelConfig,
    mut child: Child,
    shutdown: &mut watch::Receiver<bool>,
) {
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        terminate_child(child).await;
        return;
    };
    let err_drain = child
        .stderr
        .take()
        .map(|mut s| tokio::task::spawn_blocking(move || drop(io::copy(&mut s, &mut io::sink()))));
    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(OUTBOUND_CAP);
    if let Ok(mut map) = sup.outbound.write() {
        map.insert(ch.to_owned(), tx);
    }
    let writer = tokio::task::spawn_blocking(move || {
        while let Some(b) = rx.blocking_recv() {
            if stdin.write_all(&b).is_err() || stdin.flush().is_err() {
                break;
            }
        }
    });
    let (s, name, acl) = (Arc::clone(sup), ch.to_owned(), SenderAcl::from_config(cfg));
    let mut reader =
        tokio::task::spawn_blocking(move || run_stdout_reader(&s, &name, stdout, &acl));
    let reader_done = tokio::select! { _ = &mut reader => true, _ = shutdown.changed() => false };
    if let Ok(mut map) = sup.outbound.write() {
        map.remove(ch);
    }
    terminate_child(child).await;
    if !reader_done {
        drop(reader.await);
    }
    drop(writer.await);
    if let Some(d) = err_drain {
        drop(d.await);
    }
}

fn run_stdout_reader(sup: &ChannelSupervisor, ch: &str, stdout: ChildStdout, acl: &SenderAcl) {
    let mut reader = BufReader::new(stdout);
    while let Ok(rec) = read_bounded_line(&mut reader, MAX_NDJSON_FRAME_BYTES) {
        let line = match rec {
            BoundedLine::Eof => break,
            BoundedLine::Oversized => {
                eprintln!("acdd-gw channel={ch} event=frame_oversized");
                continue;
            }
            BoundedLine::Line(l) if l.is_empty() => continue,
            BoundedLine::Line(l) => l,
        };
        match parse_out_frame(&line) {
            Ok(ChannelOutFrame::Inbound(f)) if !acl.is_allowed(&f.sender, &f.chat_id) => {
                eprintln!("acdd-gw channel={ch} event=acl_drop sender={}", f.sender);
            }
            Ok(ChannelOutFrame::Inbound(f)) => {
                if let Some(r) = sup.sink.on_inbound(ch, f) {
                    if let Err(e) = sup.send_outbound(ch, r) {
                        eprintln!(
                            "acdd-gw channel={ch} event=outbound_failed err={}",
                            e.message
                        );
                    }
                }
            }
            Ok(ChannelOutFrame::Health { status, .. }) => {
                eprintln!("acdd-gw channel={ch} event=health status={status}")
            }
            Ok(ChannelOutFrame::Error { code, .. }) => {
                eprintln!("acdd-gw channel={ch} event=child_error code={code}")
            }
            Err(e) => eprintln!("acdd-gw channel={ch} event=frame_invalid err={}", e.message),
        }
    }
}

async fn terminate_child(mut child: Child) {
    let h = tokio::task::spawn_blocking(move || {
        let pid = child.id();
        #[cfg(unix)]
        drop(crate::exec::process_tree::kill_process_tree(
            pid,
            Some(pid),
            KILL_GRACE,
            true,
        ));
        #[cfg(not(unix))]
        drop(child.kill());
        drop(child.wait());
    });
    drop(h.await);
}
