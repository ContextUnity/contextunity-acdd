//! Shared host code-command helpers (zero `acdd_code` coupling).

use acdd_core::ports::code_client::CodeRequest;
use serde_json::Value;

/// Unpacked active node claim fields forwarded to `CodeRequest::Read`.
pub(crate) type UnpackedActiveNode = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    bool,
    bool,
    Vec<String>,
    Vec<String>,
);

/// Returns `true` when `req` reads from the code/docs index and requires a fresh index.
pub(crate) fn request_needs_fresh_index(req: &CodeRequest) -> bool {
    matches!(
        req,
        CodeRequest::Overview { .. }
            | CodeRequest::FullOverview { .. }
            | CodeRequest::Analyze { .. }
            | CodeRequest::AnalyzeDetail { .. }
            | CodeRequest::Lint { .. }
            | CodeRequest::LintDetail { .. }
            | CodeRequest::Score { .. }
            | CodeRequest::Inspect { .. }
            | CodeRequest::Explain { .. }
            | CodeRequest::Impact { .. }
            | CodeRequest::Search { .. }
            | CodeRequest::Read { .. }
            | CodeRequest::GraphQuery { .. }
            | CodeRequest::AstGrep { .. }
            | CodeRequest::GetDoc { .. }
    )
}

/// Unpacks an optional [`crate::state_bridge::ActiveNodeContext`] into the flat fields
/// carried by `CodeRequest::Read`.
pub(crate) fn unpack_active_node_ctx(
    active: Option<crate::state_bridge::ActiveNodeContext>,
) -> UnpackedActiveNode {
    let Some(ctx) = active else {
        return (None, None, None, None, false, false, Vec::new(), Vec::new());
    };
    // allow-discard: non-task cursors have no node_id scope for read requests
    let scope = ctx.node_cursor.to_node_id().ok();
    (
        Some(ctx.run_id.as_str().to_owned()),
        scope,
        ctx.baseline_commit,
        ctx.claim_tree,
        ctx.is_in_place,
        ctx.has_command,
        ctx.admitted_scope,
        ctx.protected_paths,
    )
}

/// Strips internal cache metadata keys (`_file_digest`, `_sections`) from a `CodeResponse::Read` payload.
pub(crate) fn strip_internal_read_metadata(val: &mut Value) {
    if let Some(obj) = val.as_object_mut() {
        obj.remove("_file_digest");
        obj.remove("_sections");
    }
    val.get_mut("batch")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
        .for_each(|obj| {
            obj.remove("_file_digest");
        });
}

/// Budget-exhaustion hint when `error` reports a SQLite query budget interruption.
pub(crate) fn budget_exhaustion_hint(error: &anyhow::Error) -> Option<String> {
    let msg = format!("{error:#}");
    if !msg.contains("SQLite budget") && !msg.contains("query interrupted") {
        return None;
    }
    Some(
        "Graph query exceeded its 2s SQLite budget. Narrow the selector to an indexed symbol or path, reduce traversal depth, and retry; reducing the page limit alone may not reduce query work. For diagnostic totals, use code_map_analyze with target='' (cycles are omitted by default); for cycles, analyze a smaller path with include_cycles=true.".to_owned(),
    )
}

/// Parses an MCP/CLI impact direction string (`""`/`"inbound"` or `"outbound"`).
pub(crate) fn parse_impact_direction(
    raw: &str,
) -> anyhow::Result<acdd_core::ports::code_client::CodeImpactDirection> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "inbound" => Ok(acdd_core::ports::code_client::CodeImpactDirection::Inbound),
        "outbound" => Ok(acdd_core::ports::code_client::CodeImpactDirection::Outbound),
        other => anyhow::bail!("impact direction must be inbound or outbound (got '{other}')"),
    }
}

/// Parses an MCP/CLI explain direction string (`both`/`incoming`/`inbound`/`outgoing`/`outbound`).
pub(crate) fn parse_explain_direction(
    raw: Option<&str>,
) -> anyhow::Result<acdd_core::ports::code_client::CodeExplainDirection> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(acdd_core::ports::code_client::CodeExplainDirection::Both),
        Some(v) => match v.to_ascii_lowercase().as_str() {
            "both" => Ok(acdd_core::ports::code_client::CodeExplainDirection::Both),
            "incoming" | "inbound" => {
                Ok(acdd_core::ports::code_client::CodeExplainDirection::Incoming)
            }
            "outgoing" | "outbound" => {
                Ok(acdd_core::ports::code_client::CodeExplainDirection::Outgoing)
            }
            other => {
                anyhow::bail!(
                    "unsupported explain direction '{other}'; expected both|incoming|outgoing"
                )
            }
        },
    }
}
