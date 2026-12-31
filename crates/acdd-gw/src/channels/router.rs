//! Inbound route matching, bounded workflow/runner dispatch, and direct channel forwarding.
use super::{ChannelSupervisor, InboundDispatchSink, InboundFrame, OutboundFrame};
use crate::config::{GwConfig, RunnerConfig};
use crate::exec::spawn::{spawn_with_secrets, StdioMode};
use crate::secrets::SecretBroker;
use std::io::{self, Read, Write};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;
use tokio::sync::{watch, Semaphore};
use tokio::task::spawn_blocking;
use zeroize::Zeroizing;

pub(crate) const MAX_OUTBOUND_TEXT_BYTES: usize = 64 * 1024;
const KILL_GRACE: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy)]
pub struct RoutePolicy {
    pub timeout: Duration,
    pub max_concurrent: usize,
    pub max_text_bytes: usize,
}
impl Default for RoutePolicy {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(60),
            max_concurrent: 8,
            max_text_bytes: MAX_OUTBOUND_TEXT_BYTES,
        }
    }
}
pub(crate) fn out_frame(chat_id: String, text: String, reply_to: Option<String>) -> OutboundFrame {
    OutboundFrame {
        v: 1,
        chat_id,
        text,
        reply_to,
    }
}
pub(crate) enum RunOutcome {
    Ok(String),
    Err(String),
    Cancelled,
}
pub(crate) fn truncate_utf8(s: &str, max: usize) -> String {
    const SFX: &str = "…[truncated]";
    if s.len() <= max {
        return s.to_owned();
    }
    let add = max > SFX.len();
    let mut end = if add { max - SFX.len() } else { max }.min(s.len());
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    if add {
        format!("{}{SFX}", &s[..end])
    } else {
        s[..end].to_owned()
    }
}
fn read_bounded(mut r: impl Read, max: usize) -> (Vec<u8>, bool) {
    let mut buf = Vec::new();
    drop(r.by_ref().take(max as u64 + 1).read_to_end(&mut buf));
    drop(io::copy(&mut r, &mut io::sink()));
    let over = buf.len() > max;
    buf.truncate(max);
    (buf, over)
}
pub(crate) async fn run_runner_bounded(
    broker: &SecretBroker,
    runner: &RunnerConfig,
    packs: &[String],
    stdin_bytes: Option<Vec<u8>>,
    (timeout, max_bytes): (Duration, usize),
    mut shutdown: watch::Receiver<bool>,
) -> RunOutcome {
    if *shutdown.borrow() {
        return RunOutcome::Cancelled;
    }
    let mut env = match broker.resolve_map(&runner.secrets) {
        Ok(m) => m,
        Err(e) => return RunOutcome::Err(truncate_utf8(&e.message, 200)),
    };
    if !packs.is_empty() {
        env.insert("ACDD_GW_PACKS".into(), Zeroizing::new(packs.join(",")));
    }
    let mut child = match spawn_with_secrets(&runner.command, &runner.args, &env, StdioMode::Piped)
    {
        Ok(c) => c,
        Err(e) => return RunOutcome::Err(truncate_utf8(&e.message, 200)),
    };
    drop(env);
    let pid = child.id();
    let in_h =
        child.stdin.take().zip(stdin_bytes).map(|(mut s, b)| {
            spawn_blocking(move || drop(s.write_all(&b).and_then(|()| s.flush())))
        });
    let out_h = child
        .stdout
        .take()
        .map(|s| spawn_blocking(move || read_bounded(s, max_bytes)));
    let err_h = child
        .stderr
        .take()
        .map(|mut s| spawn_blocking(move || drop(io::copy(&mut s, &mut io::sink()))));
    let mut wait_h = spawn_blocking(move || child.wait());
    let st = tokio::select! {
        r = &mut wait_h => r.ok().and_then(Result::ok).ok_or_else(|| RunOutcome::Err("wait failed".into())),
        () = tokio::time::sleep(timeout) => Err(RunOutcome::Err("timed out".into())),
        r = shutdown.changed() => { drop(r); Err(RunOutcome::Cancelled) }
    };
    if st.is_err() {
        drop(
            spawn_blocking(move || {
                #[cfg(unix)]
                drop(crate::exec::process_tree::kill_process_tree(
                    pid,
                    Some(pid),
                    KILL_GRACE,
                    false,
                ));
                #[cfg(not(unix))]
                let _ = pid;
            })
            .await,
        );
        drop(wait_h.await);
    }
    let (b, over) = match out_h {
        Some(h) => h.await.unwrap_or_default(),
        None => (Vec::new(), false),
    };
    for h in [in_h, err_h].into_iter().flatten() {
        drop(h.await);
    }
    match st {
        Ok(s) if s.success() => {
            let lim = if over {
                max_bytes.saturating_sub(1)
            } else {
                max_bytes
            };
            RunOutcome::Ok(truncate_utf8(&String::from_utf8_lossy(&b), lim))
        }
        Ok(s) => {
            let c = s.code().map_or_else(|| "signal".into(), |n| n.to_string());
            RunOutcome::Err(format!("exited with code {c}"))
        }
        Err(early) => early,
    }
}
pub struct RouteDispatcher {
    config: Arc<GwConfig>,
    broker: Arc<SecretBroker>,
    supervisor: Arc<OnceLock<Weak<ChannelSupervisor>>>,
    semaphore: Arc<Semaphore>,
    policy: RoutePolicy,
    shutdown: watch::Receiver<bool>,
}
impl RouteDispatcher {
    pub fn new(
        config: Arc<GwConfig>,
        broker: Arc<SecretBroker>,
        policy: RoutePolicy,
        shutdown: watch::Receiver<bool>,
    ) -> (Self, Arc<OnceLock<Weak<ChannelSupervisor>>>) {
        let slot = Arc::new(OnceLock::new());
        let semaphore = Arc::new(Semaphore::new(policy.max_concurrent.max(1)));
        let supervisor = Arc::clone(&slot);
        (
            Self {
                config,
                broker,
                supervisor,
                semaphore,
                policy,
                shutdown,
            },
            slot,
        )
    }
}
impl InboundDispatchSink for RouteDispatcher {
    fn on_inbound(&self, ch: &str, frame: InboundFrame) -> Option<OutboundFrame> {
        let route = self.config.routes.iter().find(|r| {
            r.channel == ch
                && r.match_prefix
                    .as_deref()
                    .is_none_or(|p| frame.text.starts_with(p))
        })?;
        let sup = self.supervisor.get().and_then(Weak::upgrade);
        if let (Some(fc), Some(chat)) = (&route.forward_channel, &route.forward_chat_id) {
            let msg = format!("[{ch}:{}] {}", frame.sender, frame.text);
            let out = out_frame(
                chat.clone(),
                truncate_utf8(&msg, self.policy.max_text_bytes),
                None,
            );
            if let Some(s) = sup {
                drop(s.send_outbound(fc, out));
                return None;
            }
            return (fc == ch).then_some(out);
        }
        let runner = self.config.runners.get(route.runner.as_deref()?)?.clone();
        let packs = if route.tool_packs.is_empty() {
            runner.tool_packs.clone()
        } else {
            route.tool_packs.clone()
        };
        let body = serde_json::json!({"channel": ch, "frame": &frame, "tool_packs": &packs});
        let payload = serde_json::to_vec(&body).ok()?;
        let Ok(permit) = self.semaphore.clone().try_acquire_owned() else {
            let text = "[error] gateway busy: max concurrent routes reached".into();
            return Some(out_frame(frame.chat_id, text, Some(frame.id)));
        };
        let (sup, Ok(rt)) = (sup?, tokio::runtime::Handle::try_current()) else {
            return None;
        };
        let (broker, p, rx, ch) = (
            Arc::clone(&self.broker),
            self.policy,
            self.shutdown.clone(),
            ch.to_owned(),
        );
        rt.spawn(async move {
            let _permit = permit;
            let lim = (p.timeout, p.max_text_bytes);
            let res = run_runner_bounded(&broker, &runner, &packs, Some(payload), lim, rx).await;
            let text = match res {
                RunOutcome::Ok(o) if !o.trim().is_empty() => {
                    truncate_utf8(o.trim(), p.max_text_bytes)
                }
                RunOutcome::Err(r) => format!("[error] runner {r}"),
                _ => return,
            };
            drop(sup.send_outbound(&ch, out_frame(frame.chat_id, text, Some(frame.id))));
        });
        None
    }
}
