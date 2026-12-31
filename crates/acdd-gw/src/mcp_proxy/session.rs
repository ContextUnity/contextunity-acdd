//! Bounded stdio JSON-RPC 2.0 MCP proxy session and upstream subprocess lifecycle.

use super::filter::ToolPackFilter;
use crate::channels::protocol::{read_bounded_line, BoundedLine};
use crate::config::{GwConfig, McpUpstreamConfig};
use crate::exec::spawn::{spawn_with_secrets, StdioMode};
use crate::secrets::SecretBroker;
use acdd_core::errors::{AcddError, ErrorCode::GuardIsolationUnavailable as GwErr};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout};
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::Duration;

const MAX_MCP_FRAME_BYTES: usize = 1024 * 1024;
const KILL_GRACE: Duration = Duration::from_millis(250);
const PROTO_VER: &str = "2024-11-05";

fn proxy_err(msg: impl Into<String>) -> AcddError {
    AcddError::new(GwErr, msg)
}
fn ok_resp(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}
fn err_resp(id: Value, code: i64, msg: impl Into<String>) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": msg.into() } })
}
fn write_frame<W: Write>(w: &mut W, msg: &Value) -> io::Result<()> {
    serde_json::to_writer(&mut *w, msg)?;
    w.write_all(b"\n")?;
    w.flush()
}
fn kill_pid(pid: u32) {
    #[cfg(unix)]
    drop(crate::exec::process_tree::kill_process_tree(
        pid,
        Some(pid),
        KILL_GRACE,
        true,
    ));
    #[cfg(not(unix))]
    let _ = pid;
}

struct UpstreamClient {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    stderr_drain: Option<JoinHandle<()>>,
    next_id: u64,
}

impl UpstreamClient {
    fn spawn(
        name: &str,
        cfg: &McpUpstreamConfig,
        broker: &SecretBroker,
    ) -> Result<Self, AcddError> {
        let sec = broker.resolve_map(&cfg.secrets)?;
        let mut child = spawn_with_secrets(&cfg.command, &cfg.args, &sec, StdioMode::Piped)?;
        drop(sec);
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            kill_pid(child.id());
            drop(child.wait());
            return Err(proxy_err(format!("upstream '{name}' missing stdio")));
        };
        let stderr_drain = child
            .stderr
            .take()
            .map(|mut s| std::thread::spawn(move || drop(io::copy(&mut s, &mut io::sink()))));
        let mut c = Self {
            child,
            stdin: Some(stdin),
            stdout: BufReader::new(stdout),
            stderr_drain,
            next_id: 1,
        };
        let info = json!({ "name": "acdd-gw-mcp-proxy", "version": env!("CARGO_PKG_VERSION") });
        let init = json!({ "protocolVersion": PROTO_VER, "capabilities": {}, "clientInfo": info });
        let r = c
            .call("initialize", init)
            .map_err(|e| proxy_err(format!("'{name}': {e}")))?;
        if r.get("error").is_some() {
            return Err(proxy_err(format!("upstream '{name}' rejected initialize")));
        }
        let n = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        if let Some(s) = c.stdin.as_mut() {
            write_frame(s, &n).map_err(|e| proxy_err(format!("'{name}' notify: {e}")))?;
        }
        Ok(c)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let req = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let stdin = self.stdin.as_mut().ok_or("upstream stdin closed")?;
        write_frame(stdin, &req).map_err(|e| format!("write: {e}"))?;
        let expect = Value::from(id);
        loop {
            match read_bounded_line(&mut self.stdout, MAX_MCP_FRAME_BYTES) {
                Ok(BoundedLine::Eof) => return Err("upstream closed stdout".into()),
                Ok(BoundedLine::Oversized) => return Err("upstream response oversized".into()),
                Ok(BoundedLine::Line(b)) if b.iter().all(u8::is_ascii_whitespace) => {}
                Ok(BoundedLine::Line(b)) => {
                    let v: Value = serde_json::from_slice(&b).map_err(|_| "malformed upstream")?;
                    if v.get("id") == Some(&expect) {
                        return Ok(v);
                    }
                }
                Err(e) => return Err(format!("read: {e}")),
            }
        }
    }
}

impl Drop for UpstreamClient {
    fn drop(&mut self) {
        drop(self.stdin.take());
        kill_pid(self.child.id());
        #[cfg(not(unix))]
        drop(self.child.kill());
        drop(self.child.wait());
        if let Some(h) = self.stderr_drain.take() {
            drop(h.join());
        }
    }
}

pub struct McpProxySession {
    filter: ToolPackFilter,
    upstreams: Mutex<BTreeMap<String, UpstreamClient>>,
    child_pids: Mutex<Vec<u32>>,
}

impl McpProxySession {
    /// Validate `packs` fail-closed and spawn only the upstream MCP servers referenced by them.
    pub fn start(
        cfg: &GwConfig,
        broker: &SecretBroker,
        packs: &[String],
    ) -> Result<Self, AcddError> {
        let filter = ToolPackFilter::from_config(cfg, packs)?;
        #[cfg(target_os = "linux")]
        crate::exec::process_tree::enable_subreaper();
        let upstreams: BTreeMap<String, UpstreamClient> = filter
            .required_upstreams()
            .iter()
            .map(|u| {
                let ucfg = cfg.mcp_upstreams.get(u);
                let ucfg = ucfg.ok_or_else(|| proxy_err(format!("missing mcp_upstream '{u}'")))?;
                Ok((u.clone(), UpstreamClient::spawn(u, ucfg, broker)?))
            })
            .collect::<Result<_, AcddError>>()?;
        let pids = upstreams.values().map(|c| c.child.id()).collect();
        Ok(Self {
            filter,
            upstreams: Mutex::new(upstreams),
            child_pids: Mutex::new(pids),
        })
    }

    /// Serve bounded JSON-RPC 2.0 MCP frames from `reader` to `writer` until EOF, then shut down.
    pub fn serve_io<R: BufRead, W: Write>(&self, r: &mut R, w: &mut W) -> Result<(), AcddError> {
        let res = loop {
            let resp = match read_bounded_line(r, MAX_MCP_FRAME_BYTES) {
                Ok(BoundedLine::Eof) => break Ok(()),
                Ok(BoundedLine::Oversized) => Some(err_resp(Value::Null, -32600, "oversized")),
                Ok(BoundedLine::Line(b)) if b.iter().all(u8::is_ascii_whitespace) => None,
                Ok(BoundedLine::Line(b)) => self.handle_raw_frame(&b),
                Err(e) => break Err(proxy_err(format!("stdin read: {e}"))),
            };
            if let Some(msg) = resp {
                if let Err(e) = write_frame(w, &msg) {
                    break Err(proxy_err(e.to_string()));
                }
            }
        };
        self.shutdown();
        res
    }

    fn handle_raw_frame(&self, raw: &[u8]) -> Option<Value> {
        let Ok(val) = serde_json::from_slice::<Value>(raw) else {
            return Some(err_resp(Value::Null, -32700, "malformed JSON-RPC frame"));
        };
        let Some(obj) = val.as_object() else {
            return Some(err_resp(Value::Null, -32600, "request must be an object"));
        };
        let id = obj.get("id").cloned();
        let ok_ver = obj.get("jsonrpc").and_then(Value::as_str) == Some("2.0");
        let Some(method) = obj.get("method").and_then(Value::as_str).filter(|_| ok_ver) else {
            let req_id = id.unwrap_or(Value::Null);
            return Some(err_resp(req_id, -32600, "invalid JSON-RPC 2.0"));
        };
        let id = id?;
        let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));
        Some(match method {
            "initialize" => {
                let pv = params.get("protocolVersion").and_then(Value::as_str);
                let info =
                    json!({ "name": "acdd-gw-mcp-proxy", "version": env!("CARGO_PKG_VERSION") });
                ok_resp(
                    id,
                    json!({
                        "protocolVersion": pv.unwrap_or(PROTO_VER),
                        "capabilities": { "tools": {} },
                        "serverInfo": info
                    }),
                )
            }
            "ping" => ok_resp(id, json!({})),
            "tools/list" => self.handle_tools_list(id),
            "tools/call" => self.handle_tools_call(id, params),
            _ => err_resp(id, -32601, format!("unsupported method '{method}'")),
        })
    }

    fn handle_tools_list(&self, id: Value) -> Value {
        let Ok(mut map) = self.upstreams.lock() else {
            return err_resp(id, -32603, "upstream pool lock poisoned");
        };
        let mut tools = Vec::new();
        for (u, client) in map.iter_mut() {
            let resp = match client.call("tools/list", json!({})) {
                Ok(v) if v.get("error").is_none() => v,
                Ok(_) => return err_resp(id, -32603, format!("upstream '{u}' tools/list error")),
                Err(e) => return err_resp(id, -32603, format!("upstream '{u}': {e}")),
            };
            let list = resp.get("result").and_then(|r| r.get("tools"));
            let Some(list) = list.and_then(Value::as_array) else {
                return err_resp(id, -32603, format!("upstream '{u}' invalid tools/list"));
            };
            tools.extend(self.filter.filter_tools_for_upstream(u, list));
        }
        ok_resp(id, json!({ "tools": tools }))
    }

    fn handle_tools_call(&self, id: Value, params: Value) -> Value {
        let name = params.get("name").and_then(Value::as_str);
        let Some(name) = name.filter(|s| !s.is_empty()) else {
            return err_resp(id, -32602, "tools/call requires string params.name");
        };
        let Some(u) = self.filter.upstream_for_tool(name) else {
            let msg = format!("tool '{name}' is not admitted by active tool_packs");
            let data = json!({ "code": "TOOL_NOT_ADMITTED", "tool": name });
            return json!({
                "jsonrpc": "2.0", "id": id,
                "error": { "code": -32003, "message": msg, "data": data }
            });
        };
        let Ok(mut map) = self.upstreams.lock() else {
            return err_resp(id, -32603, "upstream pool lock poisoned");
        };
        let Some(client) = map.get_mut(u) else {
            return err_resp(id, -32603, format!("upstream '{u}' not connected"));
        };
        match client.call("tools/call", params) {
            Ok(v) if v.get("error").is_some() => {
                json!({ "jsonrpc": "2.0", "id": id, "error": v["error"] })
            }
            Ok(v) if v.get("result").is_some() => ok_resp(id, v["result"].clone()),
            Ok(_) => err_resp(id, -32603, format!("upstream '{u}' empty response")),
            Err(e) => err_resp(id, -32603, format!("upstream '{u}': {e}")),
        }
    }

    /// Terminate all upstream process groups and reap child handles cleanly.
    pub fn shutdown(&self) {
        if let Ok(mut pids) = self.child_pids.lock() {
            for pid in pids.drain(..) {
                kill_pid(pid);
            }
        }
        if let Ok(mut map) = self.upstreams.lock() {
            map.clear();
        }
    }
}
