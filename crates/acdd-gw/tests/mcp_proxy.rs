//! Seam and E2E contract tests for `acdd-gw mcp --packs` filtered MCP proxy (`GW-000` AC-2).

use acdd_gw::config::{GwConfig, McpUpstreamConfig, ToolPackConfig};
use acdd_gw::mcp_proxy::filter::ToolPackFilter;
use acdd_gw::mcp_proxy::McpProxySession;
use acdd_gw::secrets::SecretBroker;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

fn sample_config() -> GwConfig {
    let mut cfg = GwConfig::default();
    for up in ["up_a", "up_b", "up_unused"] {
        cfg.mcp_upstreams.insert(
            up.into(),
            McpUpstreamConfig {
                command: "/bin/true".into(),
                args: vec![],
                secrets: BTreeMap::new(),
            },
        );
    }
    cfg.tool_packs.insert(
        "narrow".into(),
        ToolPackConfig {
            upstream: "up_a".into(),
            tools: vec!["tool_02".into(), "tool_07".into(), "tool_19".into()],
        },
    );
    cfg.tool_packs.insert(
        "narrow_overlap".into(),
        ToolPackConfig {
            upstream: "up_a".into(),
            tools: vec!["tool_07".into(), "tool_11".into()],
        },
    );
    cfg.tool_packs.insert(
        "beta".into(),
        ToolPackConfig {
            upstream: "up_b".into(),
            tools: vec!["beta_one".into()],
        },
    );
    cfg.tool_packs.insert(
        "beta_collide".into(),
        ToolPackConfig {
            upstream: "up_b".into(),
            tools: vec!["tool_07".into()],
        },
    );
    cfg
}

#[test]
fn mcp_proxy_tool_pack_filter_matrix() {
    let cfg = sample_config();

    // 1. Fail-closed on empty, whitespace, unknown, or colliding packs
    let invalid_cases: &[(&[&str], &str)] = &[
        (&[], "at least one tool_pack"),
        (&["   "], "empty tool_pack"),
        (&["does_not_exist"], "unknown tool_pack"),
        (&["narrow", "does_not_exist"], "unknown tool_pack"),
        (&["narrow", "beta_collide"], "collides across upstreams"),
    ];
    for &(packs, expected_err) in invalid_cases {
        let owned: Vec<String> = packs.iter().map(|s| (*s).into()).collect();
        let err = ToolPackFilter::from_config(&cfg, &owned)
            .expect_err(&format!("expected failure for packs={packs:?}"));
        assert!(
            err.message.contains(expected_err),
            "packs={packs:?}: got '{}', expected substring '{expected_err}'",
            err.message
        );
    }

    // 2. Single narrow pack selects only up_a and strictly its 3 tools
    let f = ToolPackFilter::from_config(&cfg, &["narrow".into()]).unwrap();
    assert_eq!(f.required_upstreams(), &BTreeSet::from(["up_a".to_owned()]));
    assert_eq!(f.upstream_for_tool("tool_02"), Some("up_a"));
    assert_eq!(f.upstream_for_tool("tool_07"), Some("up_a"));
    assert_eq!(f.upstream_for_tool("tool_19"), Some("up_a"));
    assert_eq!(f.upstream_for_tool("tool_01"), None);

    // 3. Same-upstream overlap is idempotent; multi-upstream union routes each tool to its owner
    let union = ToolPackFilter::from_config(
        &cfg,
        &["narrow".into(), "narrow_overlap".into(), "beta".into()],
    )
    .unwrap();
    assert_eq!(
        union.required_upstreams(),
        &BTreeSet::from(["up_a".to_owned(), "up_b".to_owned()])
    );
    assert_eq!(union.upstream_for_tool("tool_11"), Some("up_a"));
    assert_eq!(union.upstream_for_tool("beta_one"), Some("up_b"));
    assert_eq!(union.upstream_for_tool("unlisted"), None);
}

#[cfg(unix)]
#[test]
fn mcp_proxy_e2e_twenty_tools_filtered_secret_isolation_and_teardown() {
    use std::fs;
    use std::io::{BufRead, BufReader, Cursor, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};

    let tmp = tempfile::tempdir().expect("tempdir");

    // 0600 upstream-only secret files
    let sec_a = tmp.path().join("up_a.secret");
    let sec_b = tmp.path().join("up_b.secret");
    fs::write(&sec_a, "upstream-a-only-secret\n").unwrap();
    fs::write(&sec_b, "upstream-b-only-secret\n").unwrap();
    fs::set_permissions(&sec_a, fs::Permissions::from_mode(0o600)).unwrap();
    fs::set_permissions(&sec_b, fs::Permissions::from_mode(0o600)).unwrap();

    let calls_log = tmp.path().join("up_a.calls");
    let up_a_pid_file = tmp.path().join("up_a.pid");
    let gpid_file = tmp.path().join("up_a.grandchild.pid");
    let up_b_marker = tmp.path().join("up_b.started");

    // Build 20-tool JSON array literal for the mock upstream
    let twenty_tools: Vec<Value> = (1..=20)
        .map(|i| {
            json!({
                "name": format!("tool_{i:02}"),
                "description": format!("Mock tool #{i}"),
                "inputSchema": {
                    "type": "object",
                    "properties": { "arg": { "type": "string" } }
                }
            })
        })
        .collect();
    let tools_json_path = tmp.path().join("twenty_tools.json");
    fs::write(
        &tools_json_path,
        serde_json::to_string(&json!({ "tools": twenty_tools })).unwrap(),
    )
    .unwrap();

    let script_a = tmp.path().join("mock_up_a.sh");
    fs::write(
        &script_a,
        format!(
            r#"#!/bin/sh
echo "$$" > "{pid_f}"
sleep 30 </dev/null >/dev/null 2>&1 &
echo "$!" > "{gpid_f}"
echo "UPSTREAM_STDERR_SECRET_SHOULD_NOT_LEAK" >&2
TOOLS_PAYLOAD=$(cat "{tools_path}")
while IFS= read -r line; do
  id=$(printf '%s\n' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*)
      printf '{{"jsonrpc":"2.0","id":%s,"result":{{"protocolVersion":"2024-11-05","capabilities":{{"tools":{{}}}}}}}}\n' "$id"
      ;;
    *'"method":"notifications/initialized"'*)
      ;;
    *'"method":"tools/list"'*)
      printf '{{"jsonrpc":"2.0","id":%s,"result":%s}}\n' "$id" "$TOOLS_PAYLOAD"
      ;;
    *'"method":"tools/call"'*)
      tname=$(printf '%s\n' "$line" | sed -n 's/.*"name":"\([^"]*\)".*/\1/p')
      echo "$tname" >> "{calls_log}"
      case "$line" in
        *'"crash":true'*) exit 1 ;;
      esac
      printf '{{"jsonrpc":"2.0","id":%s,"result":{{"content":[{{"type":"text","text":"called=%s a=%s b=%s"}}]}}}}\n' \
        "$id" "$tname" "${{UPSTREAM_A_SECRET:-}}" "${{UPSTREAM_B_SECRET:-}}"
      ;;
  esac
done
"#,
            pid_f = up_a_pid_file.display(),
            gpid_f = gpid_file.display(),
            tools_path = tools_json_path.display(),
            calls_log = calls_log.display(),
        ),
    )
    .unwrap();
    fs::set_permissions(&script_a, fs::Permissions::from_mode(0o755)).unwrap();

    let script_b = tmp.path().join("mock_up_b.sh");
    fs::write(
        &script_b,
        format!("#!/bin/sh\necho started > \"{}\"\n", up_b_marker.display()),
    )
    .unwrap();
    fs::set_permissions(&script_b, fs::Permissions::from_mode(0o755)).unwrap();

    let gw_yaml_path = tmp.path().join("gw.yaml");
    let gw_yaml = format!(
        r#"mcp_upstreams:
  up_a:
    command: "{script_a}"
    secrets:
      UPSTREAM_A_SECRET: "file://{sec_a}"
  up_b:
    command: "{script_b}"
    secrets:
      UPSTREAM_B_SECRET: "file://{sec_b}"
tool_packs:
  narrow:
    upstream: up_a
    tools:
      - tool_02
      - tool_07
      - tool_19
  crash_pack:
    upstream: up_a
    tools:
      - tool_03
  unused_b:
    upstream: up_b
    tools:
      - other_tool
"#,
        script_a = script_a.display(),
        sec_a = sec_a.display(),
        script_b = script_b.display(),
        sec_b = sec_b.display(),
    );
    fs::write(&gw_yaml_path, &gw_yaml).unwrap();

    let bin = env!("CARGO_BIN_EXE_acdd-gw");

    // 1. Fail-closed CLI startup on unknown pack (before spawning any upstream)
    let bad = Command::new(bin)
        .args(["mcp", "--config"])
        .arg(&gw_yaml_path)
        .args(["--packs", "no_such_pack"])
        .output()
        .expect("run acdd-gw mcp unknown pack");
    assert!(!bad.status.success(), "unknown pack must exit non-zero");
    assert!(
        !up_b_marker.exists() && !up_a_pid_file.exists(),
        "unknown pack must not spawn any upstream"
    );

    // 2. Live `acdd-gw mcp --packs narrow` E2E over stdio
    let mut child = Command::new(bin)
        .args(["mcp", "--config"])
        .arg(&gw_yaml_path)
        .args(["--packs", "narrow"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn acdd-gw mcp");

    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut read_resp = || -> Value {
        let mut line = String::new();
        let n = stdout.read_line(&mut line).expect("read proxy response");
        assert!(n > 0, "unexpected EOF from acdd-gw mcp");
        serde_json::from_str(&line).expect("valid JSON-RPC response")
    };

    // 2a. initialize + notifications/initialized
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}})
    )
    .unwrap();
    stdin.flush().unwrap();
    let init = read_resp();
    assert_eq!(init["id"], 1);
    assert_eq!(init["result"]["serverInfo"]["name"], "acdd-gw-mcp-proxy");
    assert!(init["result"]["capabilities"]["tools"].is_object());

    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    )
    .unwrap();

    // 2b. tools/list returns strictly the 3 declared tools with original schemas preserved
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}})
    )
    .unwrap();
    stdin.flush().unwrap();
    let list = read_resp();
    assert_eq!(list["id"], 2);
    let tools = list["result"]["tools"].as_array().expect("tools array");
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["tool_02", "tool_07", "tool_19"]);
    assert_eq!(tools[1]["description"], "Mock tool #7");
    assert_eq!(
        tools[1]["inputSchema"]["properties"]["arg"]["type"],
        "string"
    );

    // 2c. Allowed tools/call forwards to up_a with upstream-only secret isolation
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"tool_07","arguments":{"arg":"hi"}}})
    )
    .unwrap();
    stdin.flush().unwrap();
    let allowed = read_resp();
    assert_eq!(allowed["id"], 3);
    assert_eq!(
        allowed["result"]["content"][0]["text"],
        "called=tool_07 a=upstream-a-only-secret b="
    );
    assert!(std::env::var_os("UPSTREAM_A_SECRET").is_none());

    // 2d. Unadmitted tools/call (tool_01 exists on up_a!) rejected fail-closed without forwarding
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"tool_01","arguments":{}}})
    )
    .unwrap();
    stdin.flush().unwrap();
    let denied = read_resp();
    assert_eq!(denied["id"], 4);
    assert_eq!(denied["error"]["code"], -32003);
    assert_eq!(denied["error"]["data"]["code"], "TOOL_NOT_ADMITTED");
    assert_eq!(denied["error"]["data"]["tool"], "tool_01");

    // 2e. Malformed JSON and oversized frame return bounded JSON-RPC errors without panicking
    writeln!(stdin, "{{not-valid-json").unwrap();
    stdin.flush().unwrap();
    let parse_err = read_resp();
    assert_eq!(parse_err["error"]["code"], -32700);

    let big = "x".repeat(1024 * 1024 + 16);
    writeln!(stdin, "{big}").unwrap();
    stdin.flush().unwrap();
    let over_err = read_resp();
    assert_eq!(over_err["error"]["code"], -32600);

    // 2f. Recovery ping succeeds after malformed & oversized frames
    writeln!(stdin, "{}", json!({"jsonrpc":"2.0","id":5,"method":"ping"})).unwrap();
    stdin.flush().unwrap();
    let ping = read_resp();
    assert_eq!(ping["id"], 5);
    assert_eq!(ping["result"], json!({}));

    // 2g. Close stdin (EOF) -> clean exit, unused upstream never spawned, child + grandchild reaped
    drop(stdin);
    let status = child.wait().expect("wait acdd-gw mcp");
    assert!(status.success(), "acdd-gw mcp must exit cleanly on EOF");
    assert!(
        !up_b_marker.exists(),
        "unselected upstream up_b must never be spawned"
    );

    let logged_calls = fs::read_to_string(&calls_log).unwrap_or_default();
    assert_eq!(logged_calls.trim(), "tool_07");

    // Verify neither upstream nor its sleep grandchild leaked
    for (label, pid_file) in [("upstream", &up_a_pid_file), ("grandchild", &gpid_file)] {
        let pid = fs::read_to_string(pid_file).unwrap();
        let alive = Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(!alive, "{label} pid {} leaked", pid.trim());
    }

    // 3. Mid-call upstream crash returns clean JSON-RPC error without panicking
    let cfg = GwConfig::load(&gw_yaml_path).unwrap();
    let broker = SecretBroker::new(None, None);
    let sess = McpProxySession::start(&cfg, &broker, &["crash_pack".into()]).unwrap();
    let req_bytes = format!(
        "{}\n",
        json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"tool_03","arguments":{"crash":true}}})
    );
    let mut out = Vec::new();
    sess.serve_io(&mut Cursor::new(req_bytes.as_bytes()), &mut out)
        .unwrap();
    let crash_resp: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(crash_resp["id"], 9);
    assert_eq!(crash_resp["error"]["code"], -32603);
}
