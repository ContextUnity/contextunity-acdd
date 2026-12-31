//! Copy-ready follow-up tool calls rendered under read results.

use super::env::{ActiveNodeContext, ReadEnv};

use crate::reader::codemap::CodeMapReader;
use acdd_core::subsystems::{SubsystemId, ToolId};
use anyhow::Result;
use serde_json::{json, Value};

fn call(tool: ToolId, args: impl std::fmt::Display) -> (ToolId, String) {
    (tool, format!("{}({args})", tool.as_str()))
}

fn collect_codemap_hints(path: &str, value: &Value, calls: &mut Vec<(ToolId, String)>) {
    let sel = json!(value["node"]["id"].as_str().unwrap_or(path));
    let signals = &value["graph_pulse"];
    if signals["edges"].as_u64().unwrap_or(0) > 0 {
        calls.push(call(ToolId::CodeMapExplain, format!("selector: {sel}")));
        calls.push(call(ToolId::CodeMapImpact, format!("selector: {sel}")));
    }
    if signals["covering_tests"].as_u64().unwrap_or(0) > 0 {
        calls.push(call(
            ToolId::CodeMapQuery,
            format!("operation: \"tests\", selector: {sel}"),
        ));
    }
    if value["node"]["id"].is_string() && signals["implementations"].as_u64().unwrap_or(0) > 0 {
        calls.push(call(
            ToolId::CodeMapQuery,
            format!("operation: \"implementations\", selector: {sel}"),
        ));
    }
}

fn collect_doc_hints(
    conn: &CodeMapReader,
    preloaded: Option<&super::shields::PreloadedReadData>,
    path: &str,
    value: &Value,
    calls: &mut Vec<(ToolId, String)>,
) -> Result<()> {
    let id = value["node"]["id"].as_str().unwrap_or("");
    let section = match preloaded {
        Some(pre) if !id.is_empty() => pre.id_doc_hints.get(id).cloned().flatten(),
        Some(pre) => pre.doc_hints.get(path).cloned().flatten(),
        None => conn.doc_hint_for_path_or_id(path, id)?,
    };
    if let Some((doc_path, section)) = section {
        let (dp, sec) = (json!(doc_path), json!(section));
        calls.push(call(ToolId::GetDoc, format!("path: {dp}, section: {sec}")));
        calls.push(call(
            ToolId::AcddSearch,
            format!("query: {sec}, path: {dp}, scope: \"docs\""),
        ));
    }
    Ok(())
}

fn collect_node_context_hints(
    ctx: &ActiveNodeContext,
    path: &str,
    out_of_scope: bool,
    calls: &mut Vec<(ToolId, String)>,
) {
    let (run, node) = (
        json!(ctx.run_id.as_str()),
        json!(ctx.node_cursor.to_string()),
    );
    if out_of_scope {
        calls.push(call(
            ToolId::AcddState,
            format!(
                "action: \"extend_scope\", run: {run}, node: {node}, paths: [{}]",
                json!(path)
            ),
        ));
    }
    if ctx.has_command {
        calls.push(call(
            ToolId::AcddVerify,
            format!("run: {run}, node: {node}"),
        ));
    }
    calls.push(call(
        ToolId::AcddBlackboard,
        format!("action: \"read\", run: {run}, node: {node}"),
    ));
}

/// Produce at most three lines of copy-ready calls, only for confirmed signals.
pub(super) fn render_read_hints(
    env: &ReadEnv<'_>,
    path: &str,
    value: &Value,
    out_of_scope: bool,
) -> Result<String> {
    let mut calls: Vec<(ToolId, String)> = Vec::new();
    let resolved = env.adapter.modules.resolve();
    if let Some(conn) = env.conn {
        if resolved.contains(SubsystemId::Code) {
            collect_codemap_hints(path, value, &mut calls);
        }
        if resolved.contains(SubsystemId::Docs) {
            collect_doc_hints(conn, env.preloaded, path, value, &mut calls)?;
        }
    }
    if let Some(ctx) = env.node_ctx {
        collect_node_context_hints(ctx, path, out_of_scope, &mut calls);
    }
    let mut groups = [Vec::new(), Vec::new(), Vec::new()];
    let wt = json!(env.root.to_string_lossy());
    for (tool, call) in calls
        .into_iter()
        .filter(|(tool, _)| resolved.is_tool_enabled(tool.as_str()))
    {
        let group = if tool.as_str().starts_with("code_map_") {
            0
        } else if matches!(tool, ToolId::GetDoc | ToolId::AcddSearch) {
            1
        } else {
            2
        };
        groups[group].push(format!("{}, worktree: {wt})", call.trim_end_matches(')')));
    }
    Ok(groups
        .into_iter()
        .filter(|group| !group.is_empty())
        .map(|group| group.join("; "))
        .collect::<Vec<_>>()
        .join("\n"))
}
