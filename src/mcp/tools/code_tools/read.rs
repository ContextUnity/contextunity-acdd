//! `acdd_read` execution: index selection per read mode, node context, and response dedup.

use super::super::inputs::Snippet;
use crate::{
    format::OutputFormat,
    mcp::server::{ReadKey, Server},
    state_bridge,
};
use acdd_code::scanner;
use acdd_core::response::ResponsePolicy;
use acdd_core::subsystems::SubsystemId;
use serde_json::Value;

/// Strict read-only snapshot of the request worktree's code-map, resolved by the
/// `state_bridge` owner (worktree first, primary checkout fallback).
pub(super) fn readonly_snapshot(
    server: &Server,
) -> Option<acdd_code::reader::codemap::LockedCodeMapSession> {
    state_bridge::open_strict_readonly_code_snapshot(
        server.request_workspace_root().unwrap_or(&server.root),
        &server.root,
        Some(&server.db),
    )
}

pub(super) fn execute_acdd_read(
    server: &Server,
    adapter: &scanner::Adapter,
    policy: &ResponsePolicy,
    format: OutputFormat,
    mut p: Snippet,
) -> anyhow::Result<Value> {
    p.normalize(&server.root)?;
    let page = p.page.resolve(policy, None)?;
    let source = p
        .source_input
        .resolve_with(policy, p.page.generation.as_deref(), None)?;
    // allow-discard: read works without active node context
    let node_ctx = crate::state_bridge::active_node_context(
        &server.root,
        adapter,
        server.state_db(),
        Some(&server.db),
    )
    .ok()
    .flatten();
    let lint = server.lint(adapter)?;
    let read = |reader: Option<&acdd_code::reader::codemap::CodeMapReader>| {
        acdd_code::reader::acdd_read_tool_with_digest(
            &server.root,
            acdd_code::reader::ReadConfig {
                adapter,
                lint: &lint,
            },
            &p.read,
            &page,
            &source,
            reader,
            node_ctx.as_ref(),
        )
    };
    let mode = p.read.resolved_mode();
    let mut result = if mode == acdd_core::contracts::model::ReadMode::Delta {
        let locked = readonly_snapshot(server);
        read(locked.as_ref().map(|s| s.reader()))?
    } else {
        let structural = p.read.requires_index(adapter)?;
        if structural {
            server.read_with_adapter(adapter, |conn| read(Some(conn)))?
        } else if server.db.is_file()
            && (adapter.modules.is_subsystem_enabled(SubsystemId::Code)
                || adapter.modules.is_subsystem_enabled(SubsystemId::Docs))
        {
            server
                .read_with_adapter(adapter, |conn| read(Some(conn)))
                .or_else(|_| read(None))?
        } else {
            read(None)?
        }
    };
    let req_key = format!(
        "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
        mode,
        p.read.selector,
        p.read.pattern,
        p.read.regex,
        p.read.start_line,
        p.read.line_count,
        p.read.context,
        p.read.baseline,
        p.page.generation,
        source,
        page.detail,
        page.limit,
        page.offset,
        format,
        p.read.include_hints,
    );
    server.dedup_read(
        ReadKey {
            workspace_root: &server.root,
            req_key: &req_key,
            mode,
            start_line: p.read.start_line,
            line_count: p.read.line_count,
        },
        &mut result,
    );
    Ok(result)
}
