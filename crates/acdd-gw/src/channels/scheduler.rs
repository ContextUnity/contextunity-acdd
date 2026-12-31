//! Universal periodic `schedules:` heartbeat runner with non-overlap and failure alerts.
use super::router::{
    out_frame, run_runner_bounded, truncate_utf8, RunOutcome, MAX_OUTBOUND_TEXT_BYTES,
};
use super::ChannelSupervisor;
use crate::config::GwConfig;
use crate::secrets::SecretBroker;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::JoinSet;

const MAX_ALERT_BYTES: usize = 512;

pub struct HeartbeatScheduler {
    config: Arc<GwConfig>,
    broker: Arc<SecretBroker>,
    supervisor: Arc<ChannelSupervisor>,
}
impl HeartbeatScheduler {
    pub fn new(
        config: Arc<GwConfig>,
        broker: Arc<SecretBroker>,
        supervisor: Arc<ChannelSupervisor>,
    ) -> Self {
        Self {
            config,
            broker,
            supervisor,
        }
    }
    pub async fn run(self: &Arc<Self>, shutdown: watch::Receiver<bool>) {
        let mut set: JoinSet<Option<String>> = JoinSet::new();
        for name in self.config.schedules.keys() {
            let (s, n, rx) = (Arc::clone(self), name.clone(), shutdown.clone());
            set.spawn(async move { run_tick(s, n, rx).await });
        }
        while let Some(res) = set.join_next().await {
            if let Ok(Some(n)) = res {
                let (s, rx) = (Arc::clone(self), shutdown.clone());
                set.spawn(async move { run_tick(s, n, rx).await });
            }
        }
    }
}
async fn run_tick(
    sched: Arc<HeartbeatScheduler>,
    name: String,
    mut shutdown: watch::Receiver<bool>,
) -> Option<String> {
    let sc = sched.config.schedules.get(&name)?;
    let runner = sched.config.runners.get(&sc.runner)?;
    let stopped = *shutdown.borrow()
        || tokio::select! {
            () = tokio::time::sleep(Duration::from_secs(sc.every_secs)) => false,
            r = shutdown.changed() => r.is_err() || *shutdown.borrow(),
        };
    if stopped {
        return None;
    }
    let lim = (
        Duration::from_secs(sc.timeout_secs),
        MAX_OUTBOUND_TEXT_BYTES,
    );
    let rx = shutdown.clone();
    match run_runner_bounded(&sched.broker, runner, &runner.tool_packs, None, lim, rx).await {
        RunOutcome::Ok(_) => eprintln!("acdd-gw schedule={name} event=ok"),
        RunOutcome::Cancelled => return None,
        RunOutcome::Err(reason) => {
            eprintln!("acdd-gw schedule={name} event=failed reason={reason}");
            if let Some(t) = &sc.on_failure {
                let msg = format!("[schedule:{name}] failed: {reason}");
                let out = out_frame(
                    t.chat_id.clone(),
                    truncate_utf8(&msg, MAX_ALERT_BYTES),
                    None,
                );
                drop(sched.supervisor.send_outbound(&t.channel, out));
            }
        }
    }
    (!*shutdown.borrow()).then_some(name)
}
