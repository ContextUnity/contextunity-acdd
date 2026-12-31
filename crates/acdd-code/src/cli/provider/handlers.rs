//! Core read/overview/analyze/build/delta/overlay RPC handlers and dispatch.

use super::codec::{
    decode_typed, open_reader, open_snapshot_if_present, paged_with_gen, rpc_schema_err,
    storage_err,
};
use super::{
    analyze_handlers, domain, graph_handlers, lint_handlers, nav_handlers, search_handlers,
};
use acdd_code::pipeline;
use acdd_code::reader::{acdd_read_tool, ReadConfig, ReadRequest};
use acdd_code::spectrum::analyze::AnalyzeRequest;
use acdd_code::store::facade::overlay::{
    boundary_entry, overlay_path_for_worktree, read_validated_overlay_meta,
};
use acdd_code::store::reader::OverviewOptions;
use acdd_core::config::resolve_code_db_path;
use acdd_core::contracts::facts::AnalyzeMode;
use acdd_core::contracts::model::ReadMode;
use acdd_core::errors::AcddError;
use acdd_core::ports::code_client::{
    AnalyzeSummary, CodeHandshake, CodeReadMode, CodeRequest, CodeResponse, DeltaReport,
    HookPathSummary, OverlayMetaView, OverviewSummary, ReadContent,
};
use acdd_core::response::{ResponsePolicy, SourceOptions};
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
struct RawBuild {
    output_root: String,
    files: u64,
}

#[derive(Deserialize)]
struct RawOverviewCounts {
    files: u64,
    nodes: u64,
    edges: u64,
    doc_sections: u64,
}

#[derive(Deserialize)]
struct RawOverview {
    generation: String,
    counts: RawOverviewCounts,
}

#[derive(Deserialize)]
struct RawOverlayDelta {
    #[serde(rename = "base_tree_oid")]
    base_tree_anchor: String,
    modified_files: u64,
    affected_files: u64,
    rewritten_files: u64,
}

#[derive(Deserialize)]
struct RawStandaloneDelta {
    build_mode: String,
    output_root: String,
    files: u64,
    #[serde(default)]
    changed_files: Option<u64>,
    #[serde(default)]
    affected_owners: Option<u64>,
}

/// Strict zero-default discriminated decoder for `pipeline::delta_with_selection` outputs.
pub(super) fn decode_delta(raw: impl serde::Serialize) -> Result<DeltaReport, AcddError> {
    #[derive(Deserialize)]
    struct TagProbe {
        #[serde(default)]
        mode: Option<String>,
    }
    let tag: TagProbe = decode_typed(&raw, "delta tag")?;
    if tag.mode.as_deref() == Some("overlay") {
        let ov: RawOverlayDelta = decode_typed(raw, "delta overlay")?;
        return Ok(DeltaReport::Overlay {
            base_tree_anchor: ov.base_tree_anchor,
            modified_files: ov.modified_files,
            affected_files: ov.affected_files,
            rewritten_files: ov.rewritten_files,
        });
    }
    let st: RawStandaloneDelta = decode_typed(raw, "delta standalone")?;
    match st.build_mode.as_str() {
        "Cold" => Ok(DeltaReport::Cold {
            output_root: st.output_root,
            files: st.files,
        }),
        "IncrementalDelta" => Ok(DeltaReport::IncrementalDelta {
            output_root: st.output_root,
            changed_files: st
                .changed_files
                .ok_or_else(|| rpc_schema_err("delta missing changed_files"))?,
            affected_owners: st
                .affected_owners
                .ok_or_else(|| rpc_schema_err("delta missing affected_owners"))?,
        }),
        other => Err(rpc_schema_err(format!(
            "unexpected delta build_mode '{other}'"
        ))),
    }
}

#[derive(Deserialize)]
struct RawAnalyze {
    #[serde(default)]
    generation: String,
    hotspots: Option<RawTotal>,
    summary: Option<RawAnalyzeSummary>,
    roots: Option<RawTotal>,
    files: Option<RawTotal>,
    pairs: Option<RawTotal>,
    nodes: Option<RawTotal>,
    total_unresolved: Option<u64>,
    total_paths: Option<u64>,
    axes: Option<Vec<serde::de::IgnoredAny>>,
}

#[derive(Deserialize)]
struct RawTotal {
    total: u64,
}

#[derive(Deserialize)]
struct RawAnalyzeSummary {
    scoped_symbols: Option<u64>,
    changed_files: Option<u64>,
}

#[cfg(test)]
pub(super) fn extract_analyze_items(
    mode: AnalyzeMode,
    raw: impl serde::Serialize,
) -> Result<u64, AcddError> {
    let a: RawAnalyze = decode_typed(raw, "analyze summary")?;
    extract_analyze_items_from_raw(mode, &a)
}

fn extract_analyze_items_from_raw(mode: AnalyzeMode, a: &RawAnalyze) -> Result<u64, AcddError> {
    let found = match mode {
        AnalyzeMode::Hotspots => a.hotspots.as_ref().map(|t| t.total),
        AnalyzeMode::Boundary => a.summary.as_ref().and_then(|s| s.scoped_symbols),
        AnalyzeMode::Entrypoints => a.roots.as_ref().map(|t| t.total),
        AnalyzeMode::FileDomains => a.files.as_ref().map(|t| t.total),
        AnalyzeMode::Cochange => a.pairs.as_ref().map(|t| t.total),
        AnalyzeMode::Summary => a.total_unresolved,
        AnalyzeMode::DiffImpact => a.nodes.as_ref().map(|t| t.total),
        AnalyzeMode::WorktreeDiff => a.summary.as_ref().and_then(|s| s.changed_files),
        AnalyzeMode::Score => a.axes.as_ref().map(|x| x.len() as u64),
        AnalyzeMode::Path => a.total_paths,
    };
    found.ok_or_else(|| {
        rpc_schema_err(format!(
            "missing canonical count field for analyze mode '{mode}'"
        ))
    })
}

fn map_read_mode(mode: CodeReadMode) -> ReadMode {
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

pub(super) fn handle_request(
    root: &Path,
    db: &Path,
    req: &CodeRequest,
) -> Result<CodeResponse, AcddError> {
    match req {
        CodeRequest::Handshake { client } => {
            let server = CodeHandshake::current()?;
            client.check_compatibility(&server)?;
            Ok(CodeResponse::Handshake { server })
        }
        CodeRequest::Build { output } => {
            let target = output
                .as_deref()
                .map(Path::new)
                .map_or_else(|| db.to_path_buf(), |p| resolve_code_db_path(root, Some(p)));
            let report: RawBuild = decode_typed(
                pipeline::build(root, &target, None).map_err(storage_err)?,
                "build",
            )?;
            Ok(CodeResponse::Build {
                output_root: report.output_root,
                files: report.files,
                output: target.display().to_string(),
            })
        }
        CodeRequest::HookProbe { paths, searches } => {
            let reader = open_reader(db, root)?;
            let facts = reader.hook_facts(paths, searches).map_err(storage_err)?;
            let mapped = facts
                .paths
                .into_iter()
                .map(|(k, v)| {
                    (
                        k,
                        HookPathSummary {
                            is_file: v.is_file,
                            is_doc: v.is_doc,
                            lines: v.lines,
                            is_dir: v.is_dir,
                        },
                    )
                })
                .collect();
            Ok(CodeResponse::HookProbe {
                paths: mapped,
                symbols: facts.symbols.into_iter().collect(),
            })
        }
        CodeRequest::Overview { path } => handle_overview(root, db, path.as_deref()),
        CodeRequest::Analyze { mode, target, to } => {
            handle_analyze(root, db, *mode, target, to.as_deref())
        }
        CodeRequest::Lint {
            categories,
            path,
            live_edit,
        } => {
            lint_handlers::handle_lint(root, db, categories, path.as_deref(), live_edit.as_deref())
        }
        CodeRequest::LintDetail {
            lint_op,
            categories,
            path,
            rule_id,
            allow_path,
        } => lint_handlers::handle_lint_detail(
            root,
            db,
            lint_handlers::LintDetailArgs {
                op: *lint_op,
                categories,
                path: path.as_deref(),
                rule_id: rule_id.as_ref(),
                allow_path: allow_path.as_deref(),
            },
        ),
        CodeRequest::Read {
            path,
            selector,
            mode,
            start_line,
            line_count,
            pattern,
            regex,
            context,
            baseline,
        } => handle_read(
            root,
            db,
            ReadRequest {
                path: path.clone(),
                paths: None,
                selector: selector.clone(),
                mode: map_read_mode(*mode),
                start_line: *start_line,
                line_count: *line_count,
                pattern: pattern.clone(),
                regex: *regex,
                context: *context,
                baseline: baseline.clone(),
                include_hints: false,
            },
        ),
        CodeRequest::Search {
            query,
            scope,
            path,
            kind,
            limit,
        } => search_handlers::handle_search(
            root,
            db,
            query,
            *scope,
            path.as_deref(),
            kind.as_deref(),
            *limit,
        ),
        CodeRequest::AstGrep {
            pattern,
            language,
            path,
            limit,
        } => search_handlers::handle_ast_grep(
            root,
            db,
            pattern,
            language.as_deref(),
            path.as_deref(),
            *limit,
        ),
        CodeRequest::GetDoc {
            target,
            section,
            detail,
        } => search_handlers::handle_get_doc(root, db, target, section.as_deref(), *detail),
        CodeRequest::EditPulse {
            paths,
            git_baseline,
            adapter,
        } => lint_handlers::handle_edit_pulse(
            root,
            db,
            paths,
            git_baseline.as_deref(),
            adapter.as_ref(),
        ),
        CodeRequest::PreEditShields { paths, protected } => {
            lint_handlers::handle_pre_edit_shields(root, db, paths, protected)
        }
        CodeRequest::OverlayMeta {} => handle_overlay_meta(root, db),
        CodeRequest::Delta { modified, adapter } => {
            let paths: Vec<PathBuf> = modified.iter().map(PathBuf::from).collect();
            let raw =
                pipeline::delta_with_selection(root, db, &paths, adapter.as_deref().map(Path::new))
                    .map_err(storage_err)?;
            Ok(CodeResponse::Delta {
                report: decode_delta(raw)?,
            })
        }
        CodeRequest::GraphQuery {
            query_op,
            selector,
            path,
            depth,
            limit,
            offset,
            generation,
        } => graph_handlers::handle_graph_query(
            root,
            db,
            graph_handlers::GraphQueryArgs {
                op: *query_op,
                selector: selector.as_deref(),
                path: path.as_deref(),
                depth: *depth,
                limit: *limit,
                offset: *offset,
                generation: generation.as_deref(),
            },
        ),
        CodeRequest::Inspect {
            selector,
            path,
            limit,
            offset,
            generation,
        } => nav_handlers::handle_inspect(
            root,
            db,
            nav_handlers::PagedSelectorArgs {
                selector,
                path: path.as_deref(),
                limit: *limit,
                offset: *offset,
                generation: generation.as_deref(),
            },
        ),
        CodeRequest::Explain {
            selector,
            path,
            direction,
            limit,
            offset,
            generation,
        } => nav_handlers::handle_explain(
            root,
            db,
            nav_handlers::PagedSelectorArgs {
                selector,
                path: path.as_deref(),
                limit: *limit,
                offset: *offset,
                generation: generation.as_deref(),
            },
            *direction,
        ),
        CodeRequest::Impact {
            selector,
            changes,
            path,
            direction,
            depth,
            limit,
            offset,
            generation,
        } => nav_handlers::handle_impact(
            root,
            db,
            nav_handlers::ImpactArgs {
                selector: selector.as_deref(),
                changes: changes.as_deref(),
                path: path.as_deref(),
                direction: *direction,
                depth: *depth,
                limit: *limit,
                offset: *offset,
                generation: generation.as_deref(),
            },
        ),
        CodeRequest::ExportMap {
            format,
            scope,
            seed,
            max_depth,
        } => nav_handlers::handle_export_map(
            root,
            db,
            *format,
            scope.as_deref(),
            seed.as_deref(),
            *max_depth,
        ),
        CodeRequest::FullOverview {
            path,
            aspects,
            limit,
            offset,
            generation,
        } => nav_handlers::handle_full_overview(
            root,
            db,
            path.as_deref(),
            aspects,
            *limit,
            *offset,
            generation.as_deref(),
        ),
        CodeRequest::AnalyzeDetail {
            mode,
            target,
            to,
            include_cycles,
            base,
            limit,
            offset,
            generation,
        } => analyze_handlers::handle_analyze_detail(
            root,
            db,
            analyze_handlers::AnalyzeDetailArgs {
                mode: *mode,
                target,
                to: to.as_deref(),
                include_cycles: *include_cycles,
                base: base.as_deref(),
                limit: *limit,
                offset: *offset,
                generation: generation.as_deref(),
            },
        ),
        CodeRequest::Score {
            target,
            include_suggestions,
            limit,
        } => analyze_handlers::handle_score(root, db, target, *include_suggestions, *limit),
        CodeRequest::RunDomainCheck { spec, adapter, req } => {
            domain::handle_run_domain_check(root, db, spec, adapter, req)
        }
        CodeRequest::ObserveFreshness { spec, adapter, req } => {
            domain::handle_observe_freshness(root, db, spec, adapter, req)
        }
        CodeRequest::ValidateLintConfig { adapter, scope } => {
            domain::handle_validate_config(root, db, adapter, scope)
        }
        CodeRequest::RefreshWorktreeIndex {
            adapter,
            explicit_db,
        } => domain::handle_refresh_index(root, db, adapter, *explicit_db),
        CodeRequest::BudgetFacts { req } => Ok(CodeResponse::BudgetFacts {
            facts: domain::handle_budget_facts(root, req),
        }),
        CodeRequest::ContextLens { req } => domain::handle_lens(root, db, req),
    }
}

fn handle_overview(root: &Path, db: &Path, path: Option<&str>) -> Result<CodeResponse, AcddError> {
    let reader = open_reader(db, root)?;
    let page = paged_with_gen(None, None, None)?;
    let raw = match path {
        Some(p) => reader.overview_for_path(p, &page, None),
        None => reader.overview_with_options(&OverviewOptions {
            aspects: None,
            lint: None,
            page: &page,
        }),
    }
    .map_err(storage_err)?;
    let o: RawOverview = decode_typed(raw, "overview")?;
    Ok(CodeResponse::Overview(OverviewSummary {
        generation: o.generation,
        files: o.counts.files,
        nodes: o.counts.nodes,
        edges: o.counts.edges,
        doc_sections: o.counts.doc_sections,
    }))
}

fn handle_analyze(
    root: &Path,
    db: &Path,
    mode: AnalyzeMode,
    target: &str,
    to: Option<&str>,
) -> Result<CodeResponse, AcddError> {
    let reader = open_reader(db, root)?;
    let page = paged_with_gen(None, None, None)?;
    let raw = reader
        .analyze_with_mode(&AnalyzeRequest {
            mode,
            target,
            to,
            include_cycles: None,
            page: &page,
            root: Some(root),
            base: None,
            policy: None,
            lint: None,
        })
        .map_err(storage_err)?;
    let a: RawAnalyze = decode_typed(raw, "analyze")?;
    let items = extract_analyze_items_from_raw(mode, &a)?;
    Ok(CodeResponse::Analyze(AnalyzeSummary {
        mode,
        target: target.to_owned(),
        generation: a.generation,
        items,
    }))
}

fn handle_read(root: &Path, db: &Path, rreq: ReadRequest) -> Result<CodeResponse, AcddError> {
    let (adapter, lint_cfg) = acdd_code::scanner::load_workspace(root, None)?;
    let reader = open_snapshot_if_present(db, root)?.reader;
    let page = paged_with_gen(None, None, None)?;
    let source = SourceOptions::resolve(
        &ResponsePolicy::default(),
        matches!(rreq.mode, ReadMode::Snippet).then_some(true),
        None,
        None,
        0,
    )?;
    let fallback_path = rreq.path.clone().unwrap_or_default();
    let raw = acdd_read_tool(
        root,
        ReadConfig {
            adapter: &adapter,
            lint: &lint_cfg,
        },
        &rreq,
        &page,
        &source,
        reader.as_ref(),
        None,
    )
    .map_err(storage_err)?;
    #[derive(Deserialize)]
    struct RawNodeRef {
        path: String,
    }
    #[derive(Deserialize)]
    struct RawReadPayload {
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        node: Option<RawNodeRef>,
        #[serde(default)]
        content: Option<String>,
        #[serde(default)]
        source: Option<String>,
        #[serde(default)]
        diff: Option<String>,
        #[serde(default)]
        truncated: bool,
        #[serde(default)]
        generation: Option<String>,
    }
    let meta: RawReadPayload = decode_typed(raw, "read")?;
    let content = meta.content.or(meta.source).or(meta.diff).ok_or_else(|| {
        rpc_schema_err("read response missing canonical content/source/diff text")
    })?;
    let resolved_path = meta
        .path
        .or_else(|| meta.node.map(|n| n.path))
        .unwrap_or(fallback_path);
    Ok(CodeResponse::Read(ReadContent {
        path: resolved_path,
        content,
        truncated: meta.truncated,
        generation: meta.generation,
    }))
}

fn handle_overlay_meta(root: &Path, db: &Path) -> Result<CodeResponse, AcddError> {
    let Some(primary_root) = boundary_entry(root, Some(db)).map_err(storage_err)? else {
        return Ok(CodeResponse::OverlayMeta { meta: None });
    };
    let primary_db = resolve_code_db_path(&primary_root, None);
    let overlay_path = overlay_path_for_worktree(&primary_root, root).map_err(storage_err)?;
    let meta = read_validated_overlay_meta(&primary_db, &overlay_path).map_err(storage_err)?;
    Ok(CodeResponse::OverlayMeta {
        meta: meta.map(|m| OverlayMetaView {
            base_tree_anchor: m.base_tree_oid.as_str().to_owned(),
            overlay_generation: m.overlay_generation,
            worktree_path: m.worktree_path,
            schema_version: m.schema_version,
            manifest_digest: m.manifest_digest,
        }),
    })
}
