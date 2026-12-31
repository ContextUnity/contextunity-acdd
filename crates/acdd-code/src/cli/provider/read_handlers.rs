//! Typed `CodeRequest::Read` RPC handler delegating directly to `acdd_code::reader::acdd_read_tool`.

use super::codec::{
    decode_typed, index_err_to_response, open_snapshot_if_present, rpc_schema_err, storage_err,
};
use acdd_code::reader::codemap::CodeMapReader;
use acdd_code::reader::env::ActiveNodeContext;
use acdd_code::reader::{acdd_read_tool_with_digest, ReadConfig, ReadRequest};
use acdd_code::store::facade::codemap_handle::IndexError;
use acdd_code::store::reader::SelectorError;
use acdd_code::store::symbols::InspectOptions;
use acdd_core::contracts::ids::{NodeCursor, RunId};
use acdd_core::contracts::model::ReadMode;
use acdd_core::errors::AcddError;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::code_client::{CodeReadMode, CodeResponse, ReadContent};
use acdd_core::response::{CoverageOptions, Detail, QueryOptions, SourceOptions};
use std::path::Path;

/// Borrowed arguments unpacked from `CodeRequest::Read`.
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors CodeRequest::Read wire fields verbatim"
)]
pub(super) struct ReadArgs<'a> {
    pub path: Option<&'a str>,
    pub selector: Option<&'a str>,
    pub mode: CodeReadMode,
    pub start_line: Option<usize>,
    pub line_count: Option<usize>,
    pub pattern: Option<&'a str>,
    pub regex: bool,
    pub context: Option<usize>,
    pub baseline: Option<&'a str>,
    pub paths: &'a [String],
    pub include_hints: bool,
    pub leading_lines: Option<usize>,
    pub max_body_lines: Option<usize>,
    pub source_offset: Option<usize>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub generation: Option<&'a str>,
    pub detail: Option<&'a str>,
    pub active_node_run: Option<&'a str>,
    pub active_node_scope: Option<&'a str>,
    pub active_node_baseline: Option<&'a str>,
    pub active_node_claim_tree: Option<&'a str>,
    pub active_node_in_place: bool,
    pub active_node_has_command: bool,
    pub admitted_scope: &'a [String],
    pub protected_paths: &'a [String],
}

fn to_core_read_mode(mode: CodeReadMode) -> ReadMode {
    match mode {
        CodeReadMode::Auto => ReadMode::Auto,
        CodeReadMode::Lines => ReadMode::Lines,
        CodeReadMode::Raw => ReadMode::Raw,
        CodeReadMode::Search => ReadMode::Search,
        CodeReadMode::Delta => ReadMode::Delta,
        CodeReadMode::Snippet => ReadMode::Snippet,
        CodeReadMode::Outline => ReadMode::Outline,
    }
}

fn parse_detail(raw: Option<&str>) -> Result<Option<Detail>, AcddError> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(s) if s.eq_ignore_ascii_case("compact") => Ok(Some(Detail::Compact)),
        Some(s) if s.eq_ignore_ascii_case("full") => Ok(Some(Detail::Full)),
        Some(other) => Err(rpc_schema_err(format!(
            "unsupported detail '{other}'; expected 'compact' or 'full'"
        ))),
    }
}

fn build_active_node_context(args: &ReadArgs<'_>) -> Option<ActiveNodeContext> {
    if args.active_node_scope.is_none()
        && args.active_node_baseline.is_none()
        && args.active_node_claim_tree.is_none()
        && args.admitted_scope.is_empty()
        && args.protected_paths.is_empty()
    {
        return None;
    }
    let scope_raw = args.active_node_scope.unwrap_or("root:read");
    // allow-discard: invalid wire cursor falls back to synthetic root:read context
    let node_cursor = NodeCursor::from_node_id(scope_raw)
        .unwrap_or_else(|_| NodeCursor::from_node_id("root:read").expect("valid root cursor"));
    let is_root_gate = matches!(node_cursor, NodeCursor::Root(_));
    let run_id = args
        .active_node_run
        .and_then(|s| RunId::new(s).ok())
        .unwrap_or_else(|| RunId::new("read-ctx").expect("valid static run_id"));
    Some(ActiveNodeContext {
        run_id,
        node_cursor,
        is_root_gate,
        is_in_place: args.active_node_in_place,
        baseline_commit: args.active_node_baseline.map(str::to_owned),
        claim_tree: args.active_node_claim_tree.map(str::to_owned),
        admitted_scope: args.admitted_scope.to_vec(),
        protected_paths: args.protected_paths.to_vec(),
        path_policy: WorkspacePathPolicy::default(),
        has_command: args.active_node_has_command,
    })
}

fn map_read_error(
    err: anyhow::Error,
    root: &Path,
    rreq: &ReadRequest,
    page: &QueryOptions,
    source: &SourceOptions,
    reader: Option<&CodeMapReader>,
) -> Result<CodeResponse, AcddError> {
    let is_selector_index = err.downcast_ref::<IndexError>().is_some_and(|index_err| {
        matches!(index_err, IndexError::Storage(inner) if inner.downcast_ref::<SelectorError>().is_some())
    });
    if is_selector_index {
        if let Ok(owned) = err.downcast::<IndexError>() {
            return index_err_to_response(owned);
        }
        return Err(storage_err("selector error downcast failed"));
    }
    if err.downcast_ref::<SelectorError>().is_some() {
        return index_err_to_response(IndexError::Storage(err));
    }
    // Single-snippet reads go through `snippets_batch`, which returns `Result<Value, String>` and
    // erases the typed `SelectorError`. On failure, resolve the exact selector through the typed
    // reader seam so `SelectorError::Ambiguous` / `NotFound` / `InvalidSyntax` stay structured.
    if rreq.resolved_mode() == ReadMode::Snippet && rreq.paths.as_ref().is_none_or(Vec::is_empty) {
        if let (Some(db), Some(sel)) = (reader, rreq.selector.as_deref().or(rreq.path.as_deref())) {
            let path_filter = rreq.path.as_deref().filter(|_| rreq.selector.is_some());
            if let Err(index_err) = db.inspect_with_path_options(
                root,
                sel,
                path_filter,
                &InspectOptions {
                    show_doc: false,
                    source,
                    coverage: CoverageOptions {
                        include_coverage: false,
                    },
                    page,
                },
            ) {
                if matches!(
                    &index_err,
                    IndexError::Storage(inner) if inner.downcast_ref::<SelectorError>().is_some()
                ) {
                    return index_err_to_response(index_err);
                }
            }
        }
    }
    Err(storage_err(err))
}

pub(super) fn handle_read(
    root: &Path,
    db: &Path,
    args: ReadArgs<'_>,
) -> Result<CodeResponse, AcddError> {
    let (adapter, lint_cfg) = acdd_code::scanner::load_workspace(root, None)?;
    let reader = open_snapshot_if_present(db, root)?.reader;
    let detail = parse_detail(args.detail)?;
    let page = QueryOptions::resolve(
        &adapter.response,
        args.limit,
        args.offset.unwrap_or(0),
        detail,
        args.generation.map(str::to_owned),
    )?;
    let rreq = ReadRequest {
        path: args.path.map(str::to_owned),
        paths: (!args.paths.is_empty()).then(|| args.paths.to_vec()),
        selector: args.selector.map(str::to_owned),
        mode: to_core_read_mode(args.mode),
        start_line: args.start_line,
        line_count: args.line_count,
        pattern: args.pattern.map(str::to_owned),
        regex: args.regex,
        context: args.context,
        baseline: args.baseline.map(str::to_owned),
        include_hints: args.include_hints,
    };
    let source = if matches!(rreq.resolved_mode(), ReadMode::Snippet) {
        SourceOptions::resolve_full_symbol(
            &adapter.response,
            args.leading_lines,
            args.max_body_lines,
            args.source_offset.unwrap_or(0),
        )?
    } else {
        SourceOptions::resolve(
            &adapter.response,
            None,
            args.leading_lines,
            args.max_body_lines,
            args.source_offset.unwrap_or(0),
        )?
    };
    let node_ctx = build_active_node_context(&args);
    let fallback_path = rreq.path.clone().unwrap_or_default();
    let raw = match acdd_read_tool_with_digest(
        root,
        ReadConfig {
            adapter: &adapter,
            lint: &lint_cfg,
        },
        &rreq,
        &page,
        &source,
        reader.as_ref(),
        node_ctx.as_ref(),
    ) {
        Ok(val) => val,
        Err(err) => return map_read_error(err, root, &rreq, &page, &source, reader.as_ref()),
    };
    let mut content: ReadContent = decode_typed(raw, "read")?;
    if content.path.is_empty() && content.batches.is_empty() {
        content.path = content
            .node
            .as_ref()
            .map(|n| n.path.clone())
            .unwrap_or(fallback_path);
    }
    Ok(CodeResponse::Read(content))
}
