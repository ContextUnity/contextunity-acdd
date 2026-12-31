//! CLI code/docs/query/ast/build/delta dispatch delegating to `acdd-code` over [`CodeProviderClient`].

use super::commands::{AstCommand, Command, DocsCommand, QueryCommand, SearchArgs};
use super::ctx::{parse_cli_detail, require_subsystem, CliCodeCtx};
use super::paths;
use crate::format::OutputFormat;
use crate::state_bridge::code_domain::command::{
    request_needs_fresh_index, strip_internal_read_metadata, unpack_active_node_ctx,
};
use crate::state_bridge::code_domain::read_surface::{
    resolve_read_mode, selector_failure_err, PureFsReadRequest,
};
use acdd_core::contracts::facts::AnalyzeMode;
use acdd_core::contracts::model::ReadMode;
use acdd_core::ports::code_client::{
    CodeDocDetail, CodeExplainDirection, CodeGraphOp, CodeImpactDirection, CodeProviderClient,
    CodeReadMode, CodeRequest, CodeResponse, CodeSearchScope, EffectiveAdapterWire,
};
use acdd_core::response::Detail;
use acdd_core::subsystems::SubsystemId;
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub(super) fn resolve_cli_adapter_path(
    root: &Path,
    adapter_arg: Option<&Path>,
    has_explicit_config: bool,
    resolved_config: Option<&Path>,
    fallback_to_resolved_config: bool,
) -> Result<Option<PathBuf>> {
    match adapter_arg {
        Some(arg) => {
            let confined = paths::confined_file(root, arg)?;
            if has_explicit_config {
                anyhow::ensure!(
                    resolved_config == Some(confined.as_path()),
                    "CLI_CONFIG_CONFLICT: --adapter and --config select different files"
                );
            }
            Ok(Some(confined))
        }
        None if fallback_to_resolved_config || has_explicit_config => {
            Ok(resolved_config.map(Path::to_path_buf))
        }
        None => Ok(None),
    }
}

fn call_code(ctx: &CliCodeCtx<'_>, req: &CodeRequest) -> Result<CodeResponse> {
    let provider = ctx.services.code_provider();
    let skip_sql_refresh = matches!(
        req,
        CodeRequest::GraphQuery {
            query_op: CodeGraphOp::Sql,
            ..
        }
    ) && acdd_core::config::resolve_code_db_path(ctx.root, None).is_file();
    if request_needs_fresh_index(req) && !skip_sql_refresh {
        let refresh = CodeRequest::RefreshWorktreeIndex {
            adapter: EffectiveAdapterWire::from_adapter(ctx.adapter),
            explicit_db: false,
        };
        if let CodeResponse::Error { code, message } = provider.call(&refresh)? {
            bail!("{code}: {message}");
        }
    }
    let resp = match provider.call(req) {
        Ok(resp) => resp,
        Err(err) => {
            let err = anyhow::Error::from(err);
            if let Some(hint) = crate::state_bridge::budget_exhaustion_hint(&err) {
                bail!("{hint}");
            }
            return Err(err);
        }
    };
    match resp {
        CodeResponse::Error { code, message } => {
            let err = anyhow::anyhow!("{code}: {message}");
            if let Some(hint) = crate::state_bridge::budget_exhaustion_hint(&err) {
                bail!("{hint}");
            }
            Err(err)
        }
        CodeResponse::SelectorError(err) => Err(selector_failure_err(err)),
        other => Ok(other),
    }
}

fn attach_md_scope(ctx: &CliCodeCtx<'_>, val: &mut Value, extra: Value) {
    if ctx.output_format == OutputFormat::Markdown {
        let mut obj = extra;
        if let Some(map) = obj.as_object_mut() {
            map.insert(
                "workspace_root".into(),
                json!(ctx.root.display().to_string()),
            );
        }
        val["request_scope"] = obj;
    }
}

fn call_json(ctx: &CliCodeCtx<'_>, req: &CodeRequest, label: &str) -> Result<Value> {
    let val = match call_code(ctx, req)? {
        CodeResponse::FullOverview(v) => {
            let val = serde_json::to_value(v)?;
            val.get("data").cloned().unwrap_or(val)
        }
        CodeResponse::Inspect(v) => serde_json::to_value(v)?,
        CodeResponse::Impact(v) => {
            let val = serde_json::to_value(v)?;
            val.get("data").cloned().unwrap_or(val)
        }
        CodeResponse::Explain(v) => serde_json::to_value(v)?,
        CodeResponse::AstGrep(v) => serde_json::to_value(v)?,
        CodeResponse::GetDoc(v) => serde_json::to_value(v)?,
        CodeResponse::Search(v) => serde_json::to_value(v)?,
        CodeResponse::Delta { report } => serde_json::to_value(report)?,
        CodeResponse::AnalyzeDetail(v) => {
            let v = serde_json::to_value(&v.payload)?;
            v.get("data").cloned().unwrap_or(v)
        }
        CodeResponse::GraphQuery(v) => {
            let v = serde_json::to_value(v)?;
            v.get("data").cloned().unwrap_or(v)
        }
        CodeResponse::Build {
            output_root,
            files,
            output,
            link_wait_ms,
            scan_ms,
            extract_wall_ms,
            components_ms,
            persist_ms,
            verify_ms,
            publish_ms,
            elapsed_ms,
            link_ms,
            extract_ms,
            staged_disk_bytes,
            verification_cache,
            pipeline,
            framework_rule_diagnostics,
            cleanup_error,
        } => {
            let mut out = json!({ "output_root": output_root, "files": files, "output": output });
            for (k, v) in [
                ("link_wait_ms", link_wait_ms),
                ("scan_ms", scan_ms),
                ("extract_wall_ms", extract_wall_ms),
                ("components_ms", components_ms),
                ("persist_ms", persist_ms),
                ("verify_ms", verify_ms),
                ("publish_ms", publish_ms),
                ("elapsed_ms", elapsed_ms),
                ("link_ms", link_ms),
                ("extract_ms", extract_ms),
            ] {
                if let Some(ms) = v {
                    out[k] = json!(ms);
                }
            }
            if let Some(bytes) = staged_disk_bytes {
                out["staged_disk_bytes"] = json!(bytes);
            }
            if let Some(vc) = verification_cache {
                out["verification_cache"] = json!(vc);
            }
            if let Some(p) = pipeline {
                out["pipeline"] = serde_json::to_value(p)?;
            }
            if !framework_rule_diagnostics.is_empty() {
                out["framework_rule_diagnostics"] =
                    serde_json::to_value(framework_rule_diagnostics)?;
            }
            if let Some(err) = cleanup_error {
                out["cleanup_error"] = json!(err);
            }
            out
        }
        other => bail!("unexpected {label} response from acdd-code: {other:?}"),
    };
    Ok(val)
}

fn map_read_mode(mode: ReadMode) -> CodeReadMode {
    match mode {
        ReadMode::Auto => CodeReadMode::Auto,
        ReadMode::Lines => CodeReadMode::Lines,
        ReadMode::Raw => CodeReadMode::Raw,
        ReadMode::Search => CodeReadMode::Search,
        ReadMode::Delta => CodeReadMode::Delta,
        ReadMode::Outline => CodeReadMode::Outline,
        ReadMode::Snippet => CodeReadMode::Snippet,
    }
}

fn parse_graph_op(op: &str) -> Result<CodeGraphOp> {
    match op.trim().to_ascii_lowercase().as_str() {
        "sql" => Ok(CodeGraphOp::Sql),
        "untested" => Ok(CodeGraphOp::Untested),
        "implementations" => Ok(CodeGraphOp::Implementations),
        "slice" => Ok(CodeGraphOp::Slice),
        "unwired" => Ok(CodeGraphOp::Unwired),
        "duplicates" => Ok(CodeGraphOp::Duplicates),
        "dead_tails" => Ok(CodeGraphOp::DeadTails),
        "tests" => Ok(CodeGraphOp::Tests),
        "prove_removal" | "remove" => Ok(CodeGraphOp::ProveRemoval),
        "syntax" => Ok(CodeGraphOp::Syntax),
        other => bail!("unknown query operation '{other}'"),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "maps directly onto CodeRequest::Search wire fields"
)]
fn build_search_request(
    query: String,
    scope: CodeSearchScope,
    path: Option<String>,
    kind: Option<String>,
    classification: Option<String>,
    limit: usize,
    exact: bool,
    scope_name: String,
) -> CodeRequest {
    CodeRequest::Search {
        query,
        scope,
        path,
        kind,
        limit: Some(limit),
        exact,
        offset: Some(0),
        generation: None,
        detail: None,
        scope_name: Some(scope_name),
        include_preview: false,
        classification,
        include_pulse: true,
        include_excerpt: false,
        doc_type: None,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "mirrors Command::Read CLI fields before constructing CodeRequest::Read"
)]
fn dispatch_read(
    ctx: &CliCodeCtx<'_>,
    path: Option<String>,
    path_flag: Option<String>,
    mode: String,
    selector: Option<String>,
    start_line: Option<usize>,
    line_count: Option<usize>,
    pattern: Option<String>,
    regex: bool,
    context: Option<usize>,
    baseline: Option<String>,
    include_hints: bool,
    source_offset: usize,
    generation: Option<String>,
    max_body_lines: Option<usize>,
    leading_lines: Option<usize>,
    detail: Option<String>,
) -> Result<Value> {
    let parsed_mode = serde_json::from_value::<ReadMode>(json!(mode))?;
    let resolved_path = path.or(path_flag);
    let resolved_mode = resolve_read_mode(
        parsed_mode,
        selector.as_deref(),
        pattern.as_deref(),
        baseline.as_deref(),
    );
    // allow-discard: read succeeds without active claim context when state DB is absent
    let active = ctx.services.active_node_context().unwrap_or_default();
    let (
        active_node_run,
        active_node_scope,
        active_node_baseline,
        active_node_claim_tree,
        active_node_in_place,
        active_node_has_command,
        admitted_scope,
        protected_paths,
    ) = unpack_active_node_ctx(active);
    let req = CodeRequest::Read {
        path: resolved_path.clone(),
        selector: selector.clone(),
        mode: map_read_mode(parsed_mode),
        start_line,
        line_count,
        pattern: pattern.clone(),
        regex,
        context,
        baseline: baseline.clone(),
        paths: Vec::new(),
        include_hints,
        leading_lines,
        max_body_lines,
        source_offset: Some(source_offset),
        limit: None,
        offset: None,
        generation,
        detail,
        active_node_run,
        active_node_scope,
        active_node_baseline,
        active_node_claim_tree,
        active_node_in_place,
        active_node_has_command,
        admitted_scope,
        protected_paths,
    };
    match ctx.services.code_provider().call(&req) {
        Ok(CodeResponse::Read(content)) => {
            let mut val = serde_json::to_value(content)?;
            strip_internal_read_metadata(&mut val);
            if val.get("content").is_none()
                && val.get("source").is_none()
                && val.get("batch").is_none()
            {
                val["content"] = json!("");
            }
            if val.get("mode").is_none() {
                val["mode"] = json!(resolved_mode);
            }
            Ok(val)
        }
        Ok(CodeResponse::SelectorError(err)) => Err(selector_failure_err(err)),
        Ok(CodeResponse::Error { code, message }) => bail!("{code}: {message}"),
        Ok(other) => bail!("unexpected read response from acdd-code: {other:?}"),
        Err(err) if err.code == acdd_core::errors::ErrorCode::SiblingBinaryMissing => {
            let fb_req = PureFsReadRequest {
                path: resolved_path.as_deref(),
                has_batch_paths: false,
                selector: selector.as_deref(),
                mode: parsed_mode,
                start_line,
                line_count,
                pattern: pattern.as_deref(),
                regex,
                context,
                baseline: baseline.as_deref(),
            };
            match fb_req.try_execute(ctx.root, &ctx.adapter.response) {
                Some(res) => res,
                None => Err(err.into()),
            }
        }
        Err(err) => Err(err.into()),
    }
}

pub(super) fn dispatch(ctx: &CliCodeCtx<'_>, command: Command) -> Result<(Value, Option<String>)> {
    let val = match command {
        Command::Read {
            path,
            path_flag,
            mode,
            selector,
            start_line,
            line_count,
            pattern,
            regex,
            context,
            baseline,
            include_hints,
            source_offset,
            generation,
            max_body_lines,
            leading_lines,
            detail,
        } => dispatch_read(
            ctx,
            path,
            path_flag,
            mode,
            selector,
            start_line,
            line_count,
            pattern,
            regex,
            context,
            baseline,
            include_hints,
            source_offset,
            generation,
            max_body_lines,
            leading_lines,
            detail,
        )?,
        Command::Build {
            output, adapter, ..
        } => {
            let adapter_path = resolve_cli_adapter_path(
                ctx.root,
                adapter.as_deref(),
                ctx.has_explicit_config,
                ctx.explicit_config,
                true,
            )?;
            let req = CodeRequest::Build {
                output: output.map(|p| p.to_string_lossy().into_owned()),
                adapter_path: adapter_path
                    .or_else(|| ctx.explicit_config.map(Path::to_path_buf))
                    .map(|p| p.to_string_lossy().into_owned()),
            };
            call_json(ctx, &req, "build")?
        }
        Command::Scan { adapter, .. } => dispatch_scan(ctx, adapter.as_deref())?,
        Command::Delta {
            mut modified_files,
            modified,
            ..
        } => {
            modified_files.extend(modified);
            anyhow::ensure!(
                !modified_files.is_empty(),
                "delta requires at least one modified file"
            );
            let adapter = resolve_cli_adapter_path(
                ctx.root,
                None,
                ctx.has_explicit_config,
                ctx.explicit_config,
                false,
            )?;
            let req = CodeRequest::Delta {
                modified: modified_files
                    .into_iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect(),
                adapter: adapter.map(|p| p.to_string_lossy().into_owned()),
            };
            call_json(ctx, &req, "delta")?
        }
        Command::Ast {
            command:
                AstCommand::Grep {
                    pattern,
                    language,
                    path,
                    limit,
                },
        } => {
            require_subsystem(ctx.adapter, cli_group_subsystem("ast"))?;
            let req = CodeRequest::AstGrep {
                pattern: pattern.clone(),
                language,
                path: path.clone(),
                limit: Some(limit.clamp(1, 100)),
                offset: Some(0),
                generation: None,
            };
            let mut result = call_json(ctx, &req, "ast_grep")?;
            if limit > 100 {
                if let Some(items) = result
                    .get_mut("matches")
                    .and_then(|m| m.get_mut("items"))
                    .map(Value::take)
                {
                    result["matches"] = items;
                }
            }
            attach_md_scope(
                ctx,
                &mut result,
                json!({ "pattern": pattern, "path": path }),
            );
            result
        }
        Command::Search(args) => dispatch_federated_search(ctx, args)?,
        Command::Query { command } => {
            require_subsystem(ctx.adapter, cli_group_subsystem("query"))?;
            dispatch_query(ctx, command)?
        }
        Command::Docs { command } => {
            require_subsystem(ctx.adapter, cli_group_subsystem("docs"))?;
            dispatch_docs(ctx, command)?
        }
        #[cfg(feature = "lint")]
        Command::Lint(args) => return super::lint::run(ctx, args),
        #[cfg(not(feature = "lint"))]
        Command::Lint(_) => return Err(crate::state_bridge::lint_not_compiled().into()),
        Command::Score(args) => return super::score::run_score(ctx, args),
        _ => unreachable!("non-code command routed to dispatch_code"),
    };
    Ok((val, None))
}

fn dispatch_scan(ctx: &CliCodeCtx<'_>, adapter_arg: Option<&Path>) -> Result<Value> {
    let adapter_path = resolve_cli_adapter_path(
        ctx.root,
        adapter_arg,
        ctx.has_explicit_config,
        ctx.explicit_config,
        false,
    )?;
    let scan_adapter = match adapter_path.as_deref() {
        Some(path) if ctx.explicit_config == Some(path) => ctx.adapter.clone(),
        Some(path) => acdd_core::config::load_adapter_index_only(ctx.root, Some(path))?,
        None => acdd_core::config::Adapter::default(),
    };
    let (mut files, mut bytes) = (0u64, 0u64);
    let mut entries: Vec<Value> = Vec::new();
    let opts = acdd_core::fs::walk::WalkOptions {
        ignore_requires_git: true,
        ..acdd_core::fs::walk::WalkOptions::default()
    };
    let roots_storage = [std::path::PathBuf::from(".")];
    let scan_roots: &[std::path::PathBuf] = if scan_adapter.roots.is_empty() {
        &roots_storage
    } else {
        &scan_adapter.roots
    };
    for root_dir in scan_roots {
        let abs = if root_dir.is_absolute() {
            root_dir.clone()
        } else {
            ctx.root.join(root_dir)
        };
        for path in acdd_core::fs::walk::nested_files_ignoring(
            ctx.root,
            &abs,
            opts,
            scan_adapter.ignored_names.clone(),
        ) {
            if let Ok(meta) = std::fs::metadata(&path) {
                files = files.saturating_add(1);
                bytes = bytes.saturating_add(meta.len());
                let rel = path
                    .strip_prefix(ctx.root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                entries.push(json!({ "path": rel, "bytes": meta.len() }));
            }
        }
    }
    Ok(json!({ "root": ctx.root, "entries": entries, "files": files, "bytes": bytes }))
}

fn dispatch_docs(ctx: &CliCodeCtx<'_>, command: DocsCommand) -> Result<Value> {
    match command {
        DocsCommand::Check => unreachable!("handled prior to dispatch_code"),
        DocsCommand::Search {
            query,
            component,
            limit,
            ..
        } => {
            let req = build_search_request(
                query,
                CodeSearchScope::Docs,
                component,
                None,
                None,
                limit,
                false,
                "docs".to_owned(),
            );
            call_json(ctx, &req, "docs search")
        }
        DocsCommand::Get {
            path_or_id,
            section,
            detail,
            ..
        } => {
            let detail = match parse_cli_detail(detail.as_deref())?.unwrap_or(Detail::Full) {
                Detail::Compact => CodeDocDetail::Compact,
                Detail::Full => CodeDocDetail::Full,
            };
            let req = CodeRequest::GetDoc {
                target: path_or_id,
                section,
                detail,
                limit: None,
                offset: None,
                generation: None,
                include_candidates: detail == CodeDocDetail::Full,
            };
            call_json(ctx, &req, "get_doc")
        }
    }
}

fn looks_like_sql(raw: &str) -> bool {
    let t = raw.trim();
    let head = t
        .trim_start_matches(';')
        .trim_start()
        .strip_prefix("/*")
        .and_then(|r| r.split_once("*/").map(|(_, rest)| rest.trim_start()))
        .unwrap_or(t)
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect::<String>()
        .to_ascii_uppercase();
    matches!(
        head.as_str(),
        "SELECT"
            | "VALUES"
            | "WITH"
            | "INSERT"
            | "UPDATE"
            | "DELETE"
            | "DROP"
            | "ALTER"
            | "CREATE"
            | "PRAGMA"
            | "ATTACH"
            | "VACUUM"
            | "REINDEX"
            | "BEGIN"
    )
}

fn dispatch_query(ctx: &CliCodeCtx<'_>, command: QueryCommand) -> Result<Value> {
    match command {
        QueryCommand::Overview {
            aspects,
            limit,
            offset,
            generation,
        } => call_json(
            ctx,
            &CodeRequest::FullOverview {
                path: None,
                aspects: aspects.unwrap_or_default(),
                limit: Some(limit),
                offset: Some(offset),
                generation,
            },
            "overview",
        ),
        QueryCommand::Inspect {
            selector,
            path,
            show_source,
            source_offset,
            generation,
            ..
        } => {
            let req = CodeRequest::Inspect {
                selector: selector.clone(),
                path: path.clone(),
                limit: Some(100),
                offset: Some(0),
                generation,
                show_source: Some(show_source),
                leading_lines: None,
                max_body_lines: None,
                source_offset: Some(source_offset),
                detail: Some("full".to_owned()),
                show_doc: None,
                include_coverage: false,
            };
            let mut result = call_json(ctx, &req, "inspect")?;
            attach_md_scope(
                ctx,
                &mut result,
                json!({ "selector": selector, "path": path }),
            );
            Ok(result)
        }
        QueryCommand::Search {
            pattern,
            kind,
            classification,
            path,
            limit,
            ..
        } => {
            let req = build_search_request(
                pattern.clone(),
                CodeSearchScope::Code,
                path.clone(),
                kind.clone(),
                classification.clone(),
                limit,
                false,
                "code".to_owned(),
            );
            let mut result = call_json(ctx, &req, "search")?;
            if let Some(ref cls) = classification {
                if let Some(obj) = result.as_object_mut() {
                    obj.insert("classification".into(), json!(cls));
                }
            }
            attach_md_scope(
                ctx,
                &mut result,
                json!({ "pattern": pattern, "kind": kind, "path": path }),
            );
            Ok(result)
        }
        QueryCommand::Tests {
            selector,
            path,
            limit,
            ..
        } => dispatch_graph(
            ctx,
            CodeGraphOp::Tests,
            Some(selector),
            path,
            None,
            limit,
            0,
            None,
        ),
        QueryCommand::Impact {
            selector,
            changes,
            path,
            depth,
            limit,
            offset,
            generation,
        } => call_json(
            ctx,
            &CodeRequest::Impact {
                selector,
                changes,
                path,
                direction: CodeImpactDirection::Inbound,
                depth: Some(depth),
                limit: Some(limit),
                offset: Some(offset),
                generation,
            },
            "impact",
        ),
        QueryCommand::Explain { selector, path } => call_json(
            ctx,
            &CodeRequest::Explain {
                selector,
                path,
                direction: CodeExplainDirection::Both,
                limit: Some(100),
                offset: Some(0),
                generation: None,
                show_source: None,
                leading_lines: None,
                max_body_lines: None,
                source_offset: None,
                detail: None,
                show_doc: None,
                include_coverage: false,
            },
            "explain",
        ),
        QueryCommand::Remove { selector, path } => dispatch_graph(
            ctx,
            CodeGraphOp::ProveRemoval,
            Some(selector),
            path,
            None,
            100,
            0,
            None,
        ),
        QueryCommand::Analyze {
            target,
            mode,
            to,
            base,
            include_cycles,
            limit,
            offset,
            generation,
            ..
        } => dispatch_query_analyze(
            ctx,
            target,
            mode,
            to,
            base,
            include_cycles,
            limit,
            offset,
            generation,
        ),
        QueryCommand::Sql { sql, limit } => {
            dispatch_graph(ctx, CodeGraphOp::Sql, Some(sql), None, None, limit, 0, None)
        }
        QueryCommand::Run {
            operation,
            selector,
            path,
            depth,
            limit,
            offset,
            generation,
            ..
        } => dispatch_query_run(
            ctx, operation, selector, path, depth, limit, offset, generation,
        ),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "mirrors QueryCommand::Analyze CLI fields"
)]
fn dispatch_query_analyze(
    ctx: &CliCodeCtx<'_>,
    target: String,
    mode: Option<String>,
    to: Option<String>,
    base: Option<String>,
    include_cycles: Option<bool>,
    limit: usize,
    offset: usize,
    generation: Option<String>,
) -> Result<Value> {
    let parsed_mode = match mode.as_deref() {
        Some(raw) => raw.parse::<AnalyzeMode>()?,
        None if looks_like_sql(&target) => {
            anyhow::ensure!(to.is_none(), "'to' is only supported for mode='path'");
            anyhow::ensure!(
                base.is_none(),
                "'base' is only supported for mode='score', 'worktree_diff', or 'diff_impact'"
            );
            return dispatch_graph(
                ctx,
                CodeGraphOp::Sql,
                Some(target),
                None,
                None,
                limit,
                offset,
                generation,
            );
        }
        None => AnalyzeMode::Summary,
    };
    if matches!(parsed_mode, AnalyzeMode::DiffImpact | AnalyzeMode::Cochange) {
        // allow-discard: state DB is optional for analyze modes when no workflow run exists
        if let Ok(state_db) =
            acdd_state::usecases::deps::try_resolve_effective_state_db(ctx.root, None)
        {
            if state_db.is_file() {
                acdd_state::usecases::queries::list_active_runs_readonly(&state_db)?;
            }
        }
    }
    anyhow::ensure!(
        to.is_none() || parsed_mode == AnalyzeMode::Path,
        "'to' is only supported for mode='path'"
    );
    anyhow::ensure!(
        base.is_none()
            || matches!(
                parsed_mode,
                AnalyzeMode::Score | AnalyzeMode::WorktreeDiff | AnalyzeMode::DiffImpact
            ),
        "'base' is only supported for mode='score', 'worktree_diff', or 'diff_impact'"
    );
    call_json(
        ctx,
        &CodeRequest::AnalyzeDetail {
            mode: parsed_mode,
            target,
            to,
            include_cycles,
            base,
            limit: Some(limit),
            offset: Some(offset),
            generation,
            detail: None,
        },
        "analyze",
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "mirrors QueryCommand::Run CLI fields"
)]
fn dispatch_query_run(
    ctx: &CliCodeCtx<'_>,
    operation: String,
    selector: Option<String>,
    path: Option<String>,
    depth: u32,
    limit: usize,
    offset: usize,
    generation: Option<String>,
) -> Result<Value> {
    let op_trimmed = operation.trim();
    if looks_like_sql(op_trimmed) {
        anyhow::ensure!(
            selector.is_none(),
            "SQL operation text conflicts with selector"
        );
        return dispatch_graph(
            ctx,
            CodeGraphOp::Sql,
            Some(op_trimmed.to_owned()),
            path,
            Some(depth),
            limit,
            offset,
            generation,
        );
    }
    match op_trimmed.to_ascii_lowercase().as_str() {
        "overview" => call_json(
            ctx,
            &CodeRequest::FullOverview {
                path,
                aspects: Vec::new(),
                limit: Some(limit),
                offset: Some(offset),
                generation,
            },
            "overview",
        ),
        "inspect" => call_json(
            ctx,
            &CodeRequest::Inspect {
                selector: selector.unwrap_or_default(),
                path,
                limit: Some(limit),
                offset: Some(offset),
                generation,
                show_source: None,
                leading_lines: None,
                max_body_lines: None,
                source_offset: None,
                detail: None,
                show_doc: None,
                include_coverage: false,
            },
            "inspect",
        ),
        "explain" => call_json(
            ctx,
            &CodeRequest::Explain {
                selector: selector.unwrap_or_default(),
                path,
                direction: CodeExplainDirection::Both,
                limit: Some(limit),
                offset: Some(offset),
                generation,
                show_source: None,
                leading_lines: None,
                max_body_lines: None,
                source_offset: None,
                detail: None,
                show_doc: None,
                include_coverage: false,
            },
            "explain",
        ),
        "impact" => call_json(
            ctx,
            &CodeRequest::Impact {
                selector,
                changes: None,
                path,
                direction: CodeImpactDirection::Inbound,
                depth: Some(depth),
                limit: Some(limit),
                offset: Some(offset),
                generation,
            },
            "impact",
        ),
        _ => dispatch_graph(
            ctx,
            parse_graph_op(&operation)?,
            selector,
            path,
            Some(depth),
            limit,
            offset,
            generation,
        ),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "maps directly onto CodeRequest::GraphQuery"
)]
fn dispatch_graph(
    ctx: &CliCodeCtx<'_>,
    query_op: CodeGraphOp,
    selector: Option<String>,
    path: Option<String>,
    depth: Option<u32>,
    limit: usize,
    offset: usize,
    generation: Option<String>,
) -> Result<Value> {
    call_json(
        ctx,
        &CodeRequest::GraphQuery {
            query_op,
            selector,
            path,
            depth,
            limit: Some(limit),
            offset: Some(offset),
            generation,
            direction: None,
            include_coverage: false,
        },
        "graph_query",
    )
}

fn dispatch_federated_search(ctx: &CliCodeCtx<'_>, args: SearchArgs) -> Result<Value> {
    let SearchArgs {
        pattern,
        scope,
        kind,
        classification,
        path,
        limit,
        exact,
        ..
    } = args;
    let normalized_scope = scope.trim().to_ascii_lowercase();
    let parsed_scope = match normalized_scope.as_str() {
        "code" => CodeSearchScope::Code,
        "docs" => CodeSearchScope::Docs,
        "rules" | "config" | "all" => CodeSearchScope::All,
        other => bail!("unknown search scope '{other}'"),
    };
    let resolved = ctx.adapter.modules.resolve();
    let (code_ok, docs_ok) = (
        resolved.contains(SubsystemId::Code),
        resolved.contains(SubsystemId::Docs),
    );
    match parsed_scope {
        CodeSearchScope::Code if !code_ok => {
            bail!("FEATURE_DISABLED: acdd search scope 'code' requires enabled 'code' subsystem");
        }
        CodeSearchScope::Docs if !docs_ok => {
            bail!("FEATURE_DISABLED: acdd search scope 'docs' requires enabled 'docs' subsystem");
        }
        CodeSearchScope::All if !code_ok && !docs_ok => {
            bail!("FEATURE_DISABLED: acdd search requires enabled 'code' or 'docs' subsystem");
        }
        _ => {}
    }
    let req = build_search_request(
        pattern.clone(),
        parsed_scope,
        path.clone(),
        kind.clone(),
        classification.clone(),
        limit,
        exact,
        normalized_scope.clone(),
    );
    let mut result = call_json(ctx, &req, "search")?;
    if let Some(obj) = result.as_object_mut() {
        obj.insert("pattern".into(), json!(pattern));
        obj.insert("scope".into(), json!(normalized_scope));
        if let Some(ref cls) = classification {
            obj.insert("classification".into(), json!(cls));
        }
    }
    attach_md_scope(
        ctx,
        &mut result,
        json!({ "pattern": pattern, "scope": scope, "kind": kind, "path": path }),
    );
    Ok(result)
}

fn cli_group_subsystem(group: &str) -> SubsystemId {
    SubsystemId::for_cli_group(group)
        .unwrap_or_else(|| unreachable!("CLI command group '{group}' is declared in SUBSYSTEMS"))
}

#[cfg(test)]
mod tests {
    use super::resolve_cli_adapter_path;
    use std::path::Path;

    #[test]
    fn adapter_fallback_policy_selects_discovered_or_explicit_config() {
        let root = Path::new("/ws");
        let cfg = Path::new("/ws/acdd.yaml");
        for (explicit, fallback, expected) in [
            (false, false, None),
            (false, true, Some(cfg)),
            (true, false, Some(cfg)),
            (true, true, Some(cfg)),
        ] {
            let resolved =
                resolve_cli_adapter_path(root, None, explicit, Some(cfg), fallback).unwrap();
            assert_eq!(resolved.as_deref(), expected, "{explicit} {fallback}");
        }
    }
}
