//! Seam and E2E contract tests for `acdd-gw serve` bidirectional route dispatch,
//! direct channel-to-channel forwarding, and periodic `schedules:` heartbeats (`GW-000` AC-3).

use acdd_gw::channels::{
    BackoffPolicy, ChannelSupervisor, HeartbeatScheduler, RouteDispatcher, RoutePolicy,
};
use acdd_gw::config::GwConfig;
use acdd_gw::secrets::SecretBroker;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "acdd-gw-e2e-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        fs::create_dir_all(&dir).expect("create scratch dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

#[test]
fn route_config_validation_matrix() {
    let valid_fwd = r#"
channels:
  tg: { command: /bin/true }
  sig: { command: /bin/true }
routes:
  - channel: tg
    match_prefix: "/fwd"
    forward_channel: sig
    forward_chat_id: "chat-sig"
"#;
    let parsed = GwConfig::parse_yaml(valid_fwd).expect("valid forward route");
    assert_eq!(parsed.routes.len(), 1);
    assert_eq!(parsed.routes[0].forward_channel.as_deref(), Some("sig"));
    assert_eq!(
        parsed.routes[0].forward_chat_id.as_deref(),
        Some("chat-sig")
    );
    assert_eq!(parsed.routes[0].runner, None);

    for invalid in [
        "channels:\n  tg: { command: /bin/true }\nroutes:\n  - channel: tg\n",
        "channels:\n  tg: { command: /bin/true }\n  sig: { command: /bin/true }\nrunners:\n  r: { command: /bin/true }\nroutes:\n  - channel: tg\n    runner: r\n    forward_channel: sig\n    forward_chat_id: c\n",
        "channels:\n  tg: { command: /bin/true }\n  sig: { command: /bin/true }\nroutes:\n  - channel: tg\n    forward_channel: sig\n",
        "channels:\n  tg: { command: /bin/true }\n  sig: { command: /bin/true }\nmcp_upstreams:\n  u: { command: /bin/true }\ntool_packs:\n  p: { upstream: u, tools: [t] }\nroutes:\n  - channel: tg\n    forward_channel: sig\n    forward_chat_id: c\n    tool_packs: [p]\n",
    ] {
        let err = GwConfig::parse_yaml(invalid).expect_err("expected schema error");
        assert!(
            err.message.contains("route"),
            "expected route error message, got: {}",
            err.message
        );
    }
}

#[cfg(unix)]
#[test]
fn bidirectional_workflow_bridge_and_schedule_e2e() {
    use std::os::unix::fs::PermissionsExt;

    let scratch = ScratchDir::new("bidir");
    let ch_secret = scratch.path().join("ch_a.secret");
    let runner_secret = scratch.path().join("runner.secret");
    fs::write(&ch_secret, "chan-secret-only\n").unwrap();
    fs::write(&runner_secret, "runner-ok\n").unwrap();
    fs::set_permissions(&ch_secret, fs::Permissions::from_mode(0o600)).unwrap();
    fs::set_permissions(&runner_secret, fs::Permissions::from_mode(0o600)).unwrap();

    let ch_a_out = scratch.path().join("ch_a_received.ndjson");
    let ch_b_out = scratch.path().join("ch_b_received.ndjson");
    let hb_marker = scratch.path().join("hb_ok.log");

    // Mock channel A: emits 4 frames (triage, fail, bridge, unmatched) then logs stdin outbound frames.
    let ch_a_script = scratch.path().join("ch_a.sh");
    fs::write(
        &ch_a_script,
        format!(
            "#!/bin/sh\n\
             printf '%s\\n' '{{\"type\":\"inbound\",\"v\":1,\"id\":\"m-wf\",\"sender\":\"alice\",\"chat_id\":\"chat-a\",\"text\":\"/triage check\"}}'\n\
             printf '%s\\n' '{{\"type\":\"inbound\",\"v\":1,\"id\":\"m-fail\",\"sender\":\"alice\",\"chat_id\":\"chat-a\",\"text\":\"/fail boom\"}}'\n\
             printf '%s\\n' '{{\"type\":\"inbound\",\"v\":1,\"id\":\"m-fwd\",\"sender\":\"alice\",\"chat_id\":\"chat-a\",\"text\":\"/bridge hello signal\"}}'\n\
             printf '%s\\n' '{{\"type\":\"inbound\",\"v\":1,\"id\":\"m-drop\",\"sender\":\"alice\",\"chat_id\":\"chat-a\",\"text\":\"unmatched\"}}'\n\
             while IFS= read -r line; do\n\
               printf '%s\\n' \"$line\" >> \"{}\"\n\
             done\n",
            ch_a_out.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&ch_a_script, fs::Permissions::from_mode(0o700)).unwrap();

    // Mock channel B: logs every outbound frame received on stdin.
    let ch_b_script = scratch.path().join("ch_b.sh");
    fs::write(
        &ch_b_script,
        format!(
            "#!/bin/sh\n\
             while IFS= read -r line; do\n\
               printf '%s\\n' \"$line\" >> \"{}\"\n\
             done\n",
            ch_b_out.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&ch_b_script, fs::Permissions::from_mode(0o700)).unwrap();

    // Workflow runner: proves ACDD_GW_PACKS, runner-only secret, zero channel secret leak, stdin JSON.
    let triage_script = scratch.path().join("triage.sh");
    fs::write(
        &triage_script,
        "#!/bin/sh\n\
         payload=$(cat)\n\
         leak=none\n\
         if [ -n \"${CH_A_SECRET:-}\" ]; then leak=LEAKED; fi\n\
         printf 'packs=%s secret=%s leak=%s payload_has_id=%s\\n' \\\n\
           \"${ACDD_GW_PACKS:-}\" \"${RUNNER_SECRET:-}\" \"$leak\" \\\n\
           \"$(printf '%s' \"$payload\" | grep -q 'm-wf' && echo yes || echo no)\"\n",
    )
    .unwrap();
    fs::set_permissions(&triage_script, fs::Permissions::from_mode(0o700)).unwrap();

    let yaml = format!(
        r#"
channels:
  ch_a:
    command: "{ch_a}"
    secrets:
      CH_A_SECRET: "file://{ch_sec}"
    allowed_senders: ["alice"]
    allowed_chats: ["chat-a"]
  ch_b:
    command: "{ch_b}"
    allowed_senders: ["bob"]
    allowed_chats: ["chat-b"]
mcp_upstreams:
  mock_mcp:
    command: /bin/true
tool_packs:
  read_pack:
    upstream: mock_mcp
    tools: ["list_items"]
runners:
  triage:
    command: "{triage}"
    secrets:
      RUNNER_SECRET: "file://{run_sec}"
    tool_packs: ["read_pack"]
  fail_cmd:
    command: /bin/sh
    args: ["-c", "exit 7"]
  hb_ok:
    command: /bin/sh
    args: ["-c", "echo ok >> '{hb_marker}'"]
  hb_fail:
    command: /bin/sh
    args: ["-c", "exit 9"]
routes:
  - channel: ch_a
    match_prefix: "/triage"
    runner: triage
    tool_packs: ["read_pack"]
  - channel: ch_a
    match_prefix: "/fail"
    runner: fail_cmd
  - channel: ch_a
    match_prefix: "/bridge"
    forward_channel: ch_b
    forward_chat_id: "chat-b"
schedules:
  ok_keepalive:
    runner: hb_ok
    every_secs: 1
    timeout_secs: 2
  bad_keepalive:
    runner: hb_fail
    every_secs: 1
    timeout_secs: 2
    on_failure:
      channel: ch_b
      chat_id: "alerts"
"#,
        ch_a = ch_a_script.display(),
        ch_b = ch_b_script.display(),
        triage = triage_script.display(),
        ch_sec = ch_secret.display(),
        run_sec = runner_secret.display(),
        hb_marker = hb_marker.display(),
    );

    let cfg = Arc::new(GwConfig::parse_yaml(&yaml).expect("valid e2e gw.yaml"));
    let broker = Arc::new(SecretBroker::new(None, None));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async move {
        let (tx, rx) = watch::channel(false);
        let (dispatcher, slot) = RouteDispatcher::new(
            Arc::clone(&cfg),
            Arc::clone(&broker),
            RoutePolicy {
                timeout: Duration::from_secs(5),
                max_concurrent: 4,
                max_text_bytes: 4096,
            },
            rx.clone(),
        );
        let sup = Arc::new(
            ChannelSupervisor::new(
                (*cfg).clone(),
                (*broker).clone(),
                Arc::new(dispatcher),
                BackoffPolicy {
                    base: Duration::from_millis(50),
                    max: Duration::from_millis(200),
                },
            )
            .expect("supervisor"),
        );
        drop(slot.set(Arc::downgrade(&sup)));
        let scheduler = Arc::new(HeartbeatScheduler::new(
            Arc::clone(&cfg),
            Arc::clone(&broker),
            Arc::clone(&sup),
        ));

        let sup_task = tokio::spawn({
            let (s, r) = (Arc::clone(&sup), rx.clone());
            async move { s.run(r).await }
        });
        let sched_task = tokio::spawn({
            let r = rx.clone();
            async move { scheduler.run(r).await }
        });

        let deadline = Instant::now() + Duration::from_secs(6);
        let (mut got_a, mut got_b) = (String::new(), String::new());
        while Instant::now() < deadline {
            got_a = fs::read_to_string(&ch_a_out).unwrap_or_default();
            got_b = fs::read_to_string(&ch_b_out).unwrap_or_default();
            let ok_ready = hb_marker.exists()
                && got_a.contains("m-wf")
                && got_a.contains("m-fail")
                && got_b.contains("/bridge hello signal")
                && got_b.contains("[schedule:bad_keepalive]");
            if ok_ready {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        tx.send_replace(true);
        sup_task.await.unwrap().expect("supervisor clean shutdown");
        sched_task.await.unwrap();

        assert!(
            got_a.contains("packs=read_pack secret=runner-ok leak=none payload_has_id=yes")
                && got_a.contains(r#""reply_to":"m-wf""#)
                && got_a.contains(r#""chat_id":"chat-a""#),
            "expected correlated workflow reply on ch_a, got:\n{got_a}"
        );
        assert!(
            got_a.contains("[error] runner exited with code 7")
                && got_a.contains(r#""reply_to":"m-fail""#),
            "expected bounded error reply on ch_a, got:\n{got_a}"
        );
        assert!(
            !got_a.contains("m-drop"),
            "unmatched frame must not trigger reply: {got_a}"
        );
        assert!(
            got_b.contains("[ch_a:alice] /bridge hello signal")
                && got_b.contains(r#""chat_id":"chat-b""#),
            "expected direct bridge frame on ch_b, got:\n{got_b}"
        );
        assert!(
            got_b.contains("[schedule:bad_keepalive] failed: exited with code 9")
                && got_b.contains(r#""chat_id":"alerts""#),
            "expected schedule failure alert on ch_b, got:\n{got_b}"
        );
        assert!(hb_marker.exists(), "expected ok_keepalive heartbeat to run");
    });
}
