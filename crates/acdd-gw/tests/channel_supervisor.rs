//! Seam and E2E contract tests for `acdd-gw serve` NDJSON channel supervisor (`GW-000` AC-1).

use acdd_gw::channels::protocol::{
    encode_in_frame, parse_out_frame, read_bounded_line, BoundedLine, ChannelInFrame,
    ChannelOutFrame, SenderAcl, MAX_NDJSON_FRAME_BYTES,
};
use acdd_gw::channels::{
    BackoffPolicy, ChannelSupervisor, InboundDispatchSink, InboundFrame, OutboundFrame,
};
use acdd_gw::config::{ChannelConfig, GwConfig};
use acdd_gw::secrets::{SecretBroker, SecretRef};
use std::collections::BTreeMap;
use std::io::Cursor;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[test]
fn channel_supervisor_protocol_acl_backoff_matrix() {
    // 1. Outbound/Inbound frame round-trip & strict validation
    let inbound_json =
        br#"{"type":"inbound","v":1,"id":"m1","sender":"alice","chat_id":"c1","text":"hi"}"#;
    let parsed = parse_out_frame(inbound_json).expect("valid inbound frame");
    assert_eq!(
        parsed,
        ChannelOutFrame::Inbound(InboundFrame {
            v: 1,
            id: "m1".into(),
            sender: "alice".into(),
            chat_id: "c1".into(),
            text: "hi".into(),
            ts: None,
        })
    );
    assert!(matches!(
        parse_out_frame(br#"{"type":"health","v":1,"status":"ok"}"#),
        Ok(ChannelOutFrame::Health { v: 1, .. })
    ));
    assert!(matches!(
        parse_out_frame(br#"{"type":"error","v":1,"code":"E","message":"bad"}"#),
        Ok(ChannelOutFrame::Error { v: 1, .. })
    ));

    // Reject wrong version, unknown field, missing required field, oversized frame
    for bad in [
        br#"{"type":"inbound","v":2,"id":"m1","sender":"a","chat_id":"c","text":"t"}"#.as_slice(),
        br#"{"type":"inbound","v":1,"id":"m1","sender":"a","chat_id":"c","text":"t","extra":1}"#,
        br#"{"type":"inbound","v":1,"id":"m1","sender":"a","chat_id":"c"}"#,
        br#"not-json"#,
    ] {
        assert!(
            parse_out_frame(bad).is_err(),
            "expected error for {:?}",
            bad
        );
    }
    let big_line = vec![b'a'; MAX_NDJSON_FRAME_BYTES + 1];
    assert!(parse_out_frame(&big_line).is_err());

    let out_bytes = encode_in_frame(&ChannelInFrame::Outbound(OutboundFrame {
        v: 1,
        chat_id: "c1".into(),
        text: "pong".into(),
        reply_to: Some("m1".into()),
    }))
    .expect("encode outbound");
    assert!(out_bytes.ends_with(b"\n"));
    let ping_bytes = encode_in_frame(&ChannelInFrame::Ping { v: 1, seq: 7 }).expect("encode ping");
    assert!(std::str::from_utf8(&ping_bytes)
        .unwrap()
        .contains(r#""type":"ping""#));
    assert!(encode_in_frame(&ChannelInFrame::Ping { v: 99, seq: 1 }).is_err());

    // 2. Bounded line reader: oversized record drained, subsequent valid line intact
    let mut stream = Cursor::new(b"0123456789\nok\r\n".as_slice());
    assert_eq!(
        read_bounded_line(&mut stream, 5).unwrap(),
        BoundedLine::Oversized
    );
    assert_eq!(
        read_bounded_line(&mut stream, 5).unwrap(),
        BoundedLine::Line(b"ok".to_vec())
    );
    assert_eq!(read_bounded_line(&mut stream, 5).unwrap(), BoundedLine::Eof);

    // 3. SenderAcl fail-closed matrix
    let make_acl = |senders: &[&str], chats: &[&str]| {
        SenderAcl::from_config(&ChannelConfig {
            command: "/bin/true".into(),
            args: vec![],
            secrets: BTreeMap::new(),
            allowed_senders: senders.iter().map(|s| (*s).into()).collect(),
            allowed_chats: chats.iter().map(|s| (*s).into()).collect(),
        })
    };
    let acl_cases = [
        (&[][..], &[][..], "alice", "c1", false),
        (&["alice"][..], &[][..], "bob", "c1", false),
        (&["alice"][..], &[][..], "alice", "c1", true),
        (&["alice"][..], &["c1"][..], "alice", "c2", false),
        (&["alice"][..], &["c1"][..], "alice", "c1", true),
    ];
    for (senders, chats, s, c, expect) in acl_cases {
        assert_eq!(
            make_acl(senders, chats).is_allowed(s, c),
            expect,
            "senders={senders:?} chats={chats:?} s={s} c={c}"
        );
    }

    // 4. Bounded exponential backoff
    let bp = BackoffPolicy {
        base: Duration::from_millis(20),
        max: Duration::from_millis(100),
    };
    assert_eq!(bp.delay_for_attempt(0), Duration::from_millis(20));
    assert_eq!(bp.delay_for_attempt(1), Duration::from_millis(40));
    assert_eq!(bp.delay_for_attempt(2), Duration::from_millis(80));
    assert_eq!(bp.delay_for_attempt(3), Duration::from_millis(100));
    assert_eq!(bp.delay_for_attempt(50), Duration::from_millis(100));

    // 5. Fail-closed zero channels + unknown channel outbound error
    struct NoopSink;
    impl InboundDispatchSink for NoopSink {
        fn on_inbound(&self, _: &str, _: InboundFrame) -> Option<OutboundFrame> {
            None
        }
    }
    let broker = SecretBroker::new(None, None);
    assert!(
        ChannelSupervisor::new(GwConfig::default(), broker.clone(), Arc::new(NoopSink), bp)
            .is_err()
    );

    let mut cfg = GwConfig::default();
    cfg.channels.insert(
        "ch1".into(),
        ChannelConfig {
            command: "/bin/true".into(),
            args: vec![],
            secrets: BTreeMap::new(),
            allowed_senders: vec!["alice".into()],
            allowed_chats: vec![],
        },
    );
    let sup = ChannelSupervisor::new(cfg, broker, Arc::new(NoopSink), bp).unwrap();
    let err = sup
        .send_outbound(
            "nonexistent",
            OutboundFrame {
                v: 1,
                chat_id: "c1".into(),
                text: "hello".into(),
                reply_to: None,
            },
        )
        .expect_err("unknown channel must error");
    assert!(err.message.contains("nonexistent"));
}

#[cfg(unix)]
#[tokio::test]
async fn channel_supervisor_e2e_acl_secret_isolation_restart_outbound_and_zero_leaks() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().expect("tempdir");

    // Create 0600 secret files for two isolated channels.
    let sec_a = tmp.path().join("alpha.secret");
    let sec_b = tmp.path().join("beta.secret");
    fs::write(&sec_a, "alpha-only-tok\n").unwrap();
    fs::write(&sec_b, "beta-only-tok\n").unwrap();
    fs::set_permissions(&sec_a, fs::Permissions::from_mode(0o600)).unwrap();
    fs::set_permissions(&sec_b, fs::Permissions::from_mode(0o600)).unwrap();

    let count_a = tmp.path().join("alpha.starts");
    let outbound_a = tmp.path().join("alpha.outbound");
    let grandchild_pid_file = tmp.path().join("alpha.grandchild.pid");

    // Mock channel A:
    // - Attempt 1: emits malformed line, oversized (>256KiB) line, health, error,
    //   unauthorized inbound, and crashes with exit 1 to prove bounded backoff restart.
    // - Attempt 2: spawns a sleep grandchild (to prove process-tree kill), emits an
    //   authorized inbound containing its env visibility, reads 1 outbound reply from stdin,
    //   writes it to `outbound_a`, then waits until killed.
    let script_a = tmp.path().join("mock_alpha.sh");
    fs::write(
        &script_a,
        format!(
            r#"#!/bin/sh
COUNT_FILE="{count_a}"
OUT_FILE="{outbound_a}"
GPID_FILE="{gpid}"
N=0
[ -f "$COUNT_FILE" ] && N=$(cat "$COUNT_FILE")
N=$((N + 1))
echo "$N" > "$COUNT_FILE"

if [ "$N" -eq 1 ]; then
  printf 'not-valid-json\n'
  awk 'BEGIN {{ for (i=0; i<270000; i++) printf "x"; printf "\n" }}'
  printf '{{"type":"health","v":1,"status":"starting"}}\n'
  printf '{{"type":"error","v":1,"code":"TRANSIENT","message":"warming"}}\n'
  printf '{{"type":"inbound","v":1,"id":"bad1","sender":"intruder","chat_id":"c1","text":"drop-me"}}\n'
  exit 1
fi

sleep 60 &
echo $! > "$GPID_FILE"
printf '{{"type":"inbound","v":1,"id":"ok1","sender":"alice","chat_id":"c1","text":"a=%s,b=%s,n=%s"}}\n' "${{ALPHA_TOK:-none}}" "${{BETA_TOK:-none}}" "$N"
IFS= read -r reply_line
printf '%s\n' "$reply_line" > "$OUT_FILE"
while IFS= read -r _; do :; done
"#,
            count_a = count_a.display(),
            outbound_a = outbound_a.display(),
            gpid = grandchild_pid_file.display(),
        ),
    )
    .unwrap();
    fs::set_permissions(&script_a, fs::Permissions::from_mode(0o755)).unwrap();

    // Mock channel B: proves per-child secret isolation (sees BETA_TOK, never ALPHA_TOK).
    let script_b = tmp.path().join("mock_beta.sh");
    fs::write(
        &script_b,
        r#"#!/bin/sh
printf '{"type":"inbound","v":1,"id":"b1","sender":"bob","chat_id":"c2","text":"a=%s,b=%s"}\n' "${ALPHA_TOK:-none}" "${BETA_TOK:-none}"
while IFS= read -r _; do :; done
"#,
    )
    .unwrap();
    fs::set_permissions(&script_b, fs::Permissions::from_mode(0o755)).unwrap();

    let mut cfg = GwConfig::default();
    cfg.channels.insert(
        "alpha".into(),
        ChannelConfig {
            command: script_a.to_string_lossy().into_owned(),
            args: vec![],
            secrets: BTreeMap::from([("ALPHA_TOK".into(), SecretRef::File { path: sec_a })]),
            allowed_senders: vec!["alice".into()],
            allowed_chats: vec!["c1".into()],
        },
    );
    cfg.channels.insert(
        "beta".into(),
        ChannelConfig {
            command: script_b.to_string_lossy().into_owned(),
            args: vec![],
            secrets: BTreeMap::from([("BETA_TOK".into(), SecretRef::File { path: sec_b })]),
            allowed_senders: vec!["bob".into()],
            allowed_chats: vec!["c2".into()],
        },
    );

    struct RecordingSink {
        seen: Mutex<Vec<(String, InboundFrame)>>,
    }
    impl InboundDispatchSink for RecordingSink {
        fn on_inbound(&self, channel_id: &str, frame: InboundFrame) -> Option<OutboundFrame> {
            let reply = if channel_id == "alpha" {
                Some(OutboundFrame {
                    v: 1,
                    chat_id: frame.chat_id.clone(),
                    text: format!("ack:{}", frame.id),
                    reply_to: Some(frame.id.clone()),
                })
            } else {
                None
            };
            self.seen.lock().unwrap().push((channel_id.into(), frame));
            reply
        }
    }

    let sink = Arc::new(RecordingSink {
        seen: Mutex::new(Vec::new()),
    });
    let sup = Arc::new(
        ChannelSupervisor::new(
            cfg,
            SecretBroker::new(None, None),
            Arc::clone(&sink) as Arc<dyn InboundDispatchSink>,
            BackoffPolicy {
                base: Duration::from_millis(25),
                max: Duration::from_millis(100),
            },
        )
        .expect("supervisor init"),
    );

    let (tx, rx) = tokio::sync::watch::channel(false);
    let sup_task = {
        let sup = Arc::clone(&sup);
        tokio::spawn(async move { sup.run(rx).await })
    };

    // Wait until both alpha (after restart + outbound write) and beta have reported.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let ready = {
            let seen = sink.seen.lock().unwrap();
            seen.len() >= 2
                && outbound_a.exists()
                && fs::read_to_string(&outbound_a)
                    .map(|s| !s.is_empty())
                    .unwrap_or(false)
        };
        if ready {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for mock channels; seen={:?}",
            sink.seen.lock().unwrap()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Verify grandchild PID was recorded, then trigger graceful shutdown.
    let gpid: i32 = fs::read_to_string(&grandchild_pid_file)
        .expect("grandchild pid file")
        .trim()
        .parse()
        .expect("valid grandchild pid");

    tx.send(true).unwrap();
    let run_res = tokio::time::timeout(Duration::from_secs(5), sup_task)
        .await
        .expect("supervisor shutdown timely")
        .expect("supervisor task join");
    assert!(run_res.is_ok());

    // 1. Verify ACL dropped intruder and both authorized messages were received with isolated secrets.
    let seen = sink.seen.lock().unwrap();
    assert_eq!(seen.len(), 2, "unauthorized sender must never reach sink");
    let alpha_msg = seen
        .iter()
        .find(|(ch, _)| ch == "alpha")
        .map(|(_, f)| f)
        .expect("alpha frame");
    assert_eq!(alpha_msg.text, "a=alpha-only-tok,b=none,n=2");
    let beta_msg = seen
        .iter()
        .find(|(ch, _)| ch == "beta")
        .map(|(_, f)| f)
        .expect("beta frame");
    assert_eq!(beta_msg.text, "a=none,b=beta-only-tok");

    // 2. Verify outbound reply frame reached alpha's stdin with exact protocol fields.
    let raw_reply = fs::read_to_string(&outbound_a).expect("outbound reply");
    let decoded: ChannelInFrame =
        serde_json::from_str(raw_reply.trim()).expect("valid ChannelInFrame JSON");
    assert_eq!(
        decoded,
        ChannelInFrame::Outbound(OutboundFrame {
            v: 1,
            chat_id: "c1".into(),
            text: "ack:ok1".into(),
            reply_to: Some("ok1".into()),
        })
    );

    // 3. Verify zero child/grandchild process leaks after shutdown.
    let ps_out = std::process::Command::new("/bin/ps")
        .args(["-p", &gpid.to_string(), "-o", "pid="])
        .output()
        .expect("ps check");
    let alive = !String::from_utf8_lossy(&ps_out.stdout).trim().is_empty();
    assert!(!alive, "grandchild PID {gpid} leaked after shutdown");

    // 4. Verify CLI `acdd-gw serve` fails closed on zero-channel gw.yaml.
    let empty_cfg = tmp.path().join("empty.yaml");
    fs::write(&empty_cfg, "channels: {}\n").unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_acdd-gw"))
        .args(["serve", "--config"])
        .arg(&empty_cfg)
        .output()
        .expect("run acdd-gw serve");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("zero channels"));
}
