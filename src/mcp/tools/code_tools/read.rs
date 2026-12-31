//! `acdd_read` execution: delegates reads through `CodeRequest::Read` with the shared pure-FS
//! fallback for explicit-file `lines`/`raw`/`search` when the `acdd-code` binary is absent.

use super::super::inputs::{ReadRequest, Snippet};
use super::shared::{attach_admission_meta, detail_as_str, selector_failure_err};
use crate::{
    format::OutputFormat,
    mcp::server::{ReadKey, Server},
    state_bridge::code_domain::read_surface::{resolve_read_mode, PureFsReadRequest},
};
use acdd_core::config::Adapter;
use acdd_core::contracts::model::ReadMode;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::code_client::{CodeReadMode, CodeRequest, CodeResponse};
use acdd_core::response::ResponsePolicy;
use serde_json::{json, Value};

fn to_code_read_mode(mode: ReadMode) -> CodeReadMode {
    match mode {
        ReadMode::Auto => CodeReadMode::Auto,
        ReadMode::Lines => CodeReadMode::Lines,
        ReadMode::Raw => CodeReadMode::Raw,
        ReadMode::Search => CodeReadMode::Search,
        ReadMode::Delta => CodeReadMode::Delta,
        ReadMode::Snippet => CodeReadMode::Snippet,
        ReadMode::Outline => CodeReadMode::Outline,
    }
}

fn is_code_provider_absent(err: &anyhow::Error) -> bool {
    err.chain()
        .find_map(|cause| cause.downcast_ref::<AcddError>())
        .is_some_and(|e| e.code == ErrorCode::SiblingBinaryMissing)
}

fn is_markdown_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}

fn ensure_outline_enabled(adapter: &Adapter, read: &ReadRequest) -> anyhow::Result<()> {
    let code_on = adapter.modules.is_enabled("code");
    let docs_on = adapter.modules.is_enabled("docs");
    let targets: Vec<&str> = read
        .path
        .as_deref()
        .into_iter()
        .chain(read.paths.iter().flatten().map(String::as_str))
        .collect();
    let needs_code = targets.iter().any(|t| !is_markdown_path(t));
    let needs_docs = targets.iter().any(|t| is_markdown_path(t));
    if (needs_code && !code_on) || (needs_docs && !docs_on && !code_on) {
        return Err(AcddError::new(
            ErrorCode::FeatureDisabled,
            "outline mode requires enabled 'code' or 'docs' subsystem",
        )
        .into());
    }
    Ok(())
}

fn dispatch_read_request(
    server: &Server,
    policy: &ResponsePolicy,
    req: &CodeRequest,
    mode: ReadMode,
    read: &ReadRequest,
) -> anyhow::Result<Value> {
    match server.call_code_with_refresh(req) {
        Ok((CodeResponse::Read(content), admission)) => {
            let mut val = serde_json::to_value(content)?;
            if val.get("mode").is_none() {
                val["mode"] = json!(mode);
            }
            if val.get("content").is_none()
                && val.get("source").is_none()
                && val.get("batch").is_none()
            {
                val["content"] = json!("");
            }
            attach_admission_meta(&mut val, admission)?;
            Ok(val)
        }
        Ok((CodeResponse::SelectorError(err), _)) => Err(selector_failure_err(err)),
        Ok((CodeResponse::Error { code, message }, _)) => Err(anyhow::anyhow!("{code}: {message}")),
        Ok((other, _)) => Err(anyhow::anyhow!(
            "unexpected code provider response for read: {other:?}"
        )),
        Err(err) if is_code_provider_absent(&err) => {
            let fb_req = PureFsReadRequest {
                path: read.path.as_deref(),
                has_batch_paths: read.paths.as_ref().is_some_and(|p| !p.is_empty()),
                selector: read.selector.as_deref(),
                mode: read.mode,
                start_line: read.start_line,
                line_count: read.line_count,
                pattern: read.pattern.as_deref(),
                regex: read.regex,
                context: read.context,
                baseline: read.baseline.as_deref(),
            };
            match fb_req.try_execute(&server.root, policy) {
                Some(res) => res,
                None => Err(err),
            }
        }
        Err(err) => Err(err),
    }
}

pub(super) fn execute_acdd_read(
    server: &Server,
    adapter: &Adapter,
    policy: &ResponsePolicy,
    format: OutputFormat,
    mut p: Snippet,
) -> anyhow::Result<Value> {
    p.normalize(&server.root)?;
    let page = p.page.resolve(policy, None)?;
    let source = p
        .source_input
        .resolve_with(policy, p.page.generation.as_deref(), None)?;
    let mode = resolve_read_mode(
        p.read.mode,
        p.read.selector.as_deref(),
        p.read.pattern.as_deref(),
        p.read.baseline.as_deref(),
    );
    if mode == ReadMode::Outline {
        ensure_outline_enabled(adapter, &p.read)?;
    }
    let active_ctx = match crate::state_bridge::active_node_context(
        &server.root,
        adapter,
        server.state_db(),
        Some(&server.db),
    ) {
        Ok(ctx) => ctx,
        Err(err) => {
            eprintln!("acdd_read active_node_context unavailable: {err}");
            None
        }
    };
    let (
        active_node_run,
        active_node_scope,
        active_node_baseline,
        active_node_claim_tree,
        active_node_in_place,
        active_node_has_command,
        admitted_scope,
        protected_paths,
    ) = crate::state_bridge::code_domain::command::unpack_active_node_ctx(active_ctx);
    let req = CodeRequest::Read {
        path: p.read.path.clone(),
        selector: p.read.selector.clone(),
        mode: to_code_read_mode(mode),
        start_line: p.read.start_line,
        line_count: p.read.line_count,
        pattern: p.read.pattern.clone(),
        regex: p.read.regex,
        context: p.read.context,
        baseline: p.read.baseline.clone(),
        paths: p.read.paths.clone().unwrap_or_default(),
        include_hints: p.read.include_hints,
        leading_lines: p.source_input.leading_lines,
        max_body_lines: p.source_input.max_body_lines,
        source_offset: Some(p.source_input.source_offset),
        limit: Some(page.limit),
        offset: Some(page.offset),
        generation: page.generation.clone(),
        detail: Some(detail_as_str(page.detail).to_owned()),
        active_node_run,
        active_node_scope,
        active_node_baseline,
        active_node_claim_tree,
        active_node_in_place,
        active_node_has_command,
        admitted_scope,
        protected_paths,
    };
    let mut result = dispatch_read_request(server, policy, &req, mode, &p.read)?;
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
