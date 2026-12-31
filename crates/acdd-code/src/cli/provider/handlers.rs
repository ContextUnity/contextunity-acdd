//! Core read/overview/analyze/build/delta/overlay RPC handlers and dispatch.

use super::codec::{open_reader, paged_with_gen, storage_err};
use super::{
    analyze_handlers, domain, graph_handlers, lint_handlers, nav_handlers, read_handlers,
    search_handlers,
};
use acdd_code::pipeline;
use acdd_code::spectrum::analyze::AnalyzeRequest;
use acdd_code::store::facade::overlay::{
    boundary_entry, overlay_path_for_worktree, read_validated_overlay_meta,
};
use acdd_code::store::reader::OverviewOptions;
use acdd_core::config::resolve_code_db_path;
use acdd_core::contracts::facts::AnalyzeMode;
use acdd_core::errors::AcddError;
use acdd_core::ports::code_client::{
    AnalyzeSummary, CodeHandshake, CodeRequest, CodeResponse, OverlayMetaView, OverviewSummary,
};
use std::path::{Path, PathBuf};

fn analyze_payload_items(payload: &acdd_core::ports::code_client::AnalyzePayload) -> u64 {
    use acdd_core::ports::code_client::AnalyzePayload;
    match payload {
        AnalyzePayload::Hotspots(v) => v.hotspots.total,
        AnalyzePayload::Boundary(v) => v.summary.scoped_symbols,
        AnalyzePayload::Entrypoints(v) => v.roots.total,
        AnalyzePayload::FileDomains(v) => v.files.total,
        AnalyzePayload::Cochange(v) => v.pairs.total,
        AnalyzePayload::Summary(v) => v.total_unresolved,
        AnalyzePayload::DiffImpact(v) => v.nodes.total,
        AnalyzePayload::WorktreeDiff(v) => v.summary.changed_files,
        AnalyzePayload::Score(v) => v.axes.len() as u64,
        AnalyzePayload::Path(v) => v.total_paths,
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
        CodeRequest::Build {
            output,
            adapter_path,
        } => {
            let target = output
                .as_deref()
                .map(Path::new)
                .map_or_else(|| db.to_path_buf(), |p| resolve_code_db_path(root, Some(p)));
            let report = pipeline::build(root, &target, adapter_path.as_deref().map(Path::new))
                .map_err(storage_err)?;
            Ok(CodeResponse::Build {
                output_root: report.output_root,
                files: report.files,
                output: target.display().to_string(),
                link_wait_ms: report.link_wait_ms,
                scan_ms: report.scan_ms,
                extract_wall_ms: report.extract_wall_ms,
                components_ms: report.components_ms,
                persist_ms: report.persist_ms,
                verify_ms: report.verify_ms,
                publish_ms: report.publish_ms,
                elapsed_ms: report.elapsed_ms,
                link_ms: report.link_ms,
                extract_ms: report.extract_ms,
                staged_disk_bytes: report.staged_disk_bytes,
                verification_cache: report.verification_cache,
                pipeline: report.pipeline,
                framework_rule_diagnostics: report.framework_rule_diagnostics,
                cleanup_error: report.cleanup_error,
            })
        }
        CodeRequest::HookProbe { paths, searches } => {
            let reader = open_reader(db, root)?;
            let paths = reader.hook_path_facts(paths).map_err(storage_err)?;
            let symbols = reader.hook_symbol_matches(searches).map_err(storage_err)?;
            Ok(CodeResponse::HookProbe { paths, symbols })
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
            rule_ids,
            minimum_severity,
            diff_paths,
            baseline_ref,
            staged,
            no_baseline,
            no_cache,
            limit,
            offset,
            generation,
        } => lint_handlers::handle_lint_detail(
            root,
            db,
            lint_handlers::LintDetailArgs {
                op: *lint_op,
                categories,
                path: path.as_deref(),
                rule_id: rule_id.as_ref(),
                allow_path: allow_path.as_deref(),
                rule_ids,
                minimum_severity: *minimum_severity,
                diff_paths: diff_paths.as_deref(),
                baseline_ref: baseline_ref.as_deref(),
                staged: *staged,
                no_baseline: *no_baseline,
                no_cache: *no_cache,
                limit: *limit,
                offset: *offset,
                generation: generation.as_deref(),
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
            paths,
            include_hints,
            leading_lines,
            max_body_lines,
            source_offset,
            limit,
            offset,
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
        } => read_handlers::handle_read(
            root,
            db,
            read_handlers::ReadArgs {
                path: path.as_deref(),
                selector: selector.as_deref(),
                mode: *mode,
                start_line: *start_line,
                line_count: *line_count,
                pattern: pattern.as_deref(),
                regex: *regex,
                context: *context,
                baseline: baseline.as_deref(),
                paths,
                include_hints: *include_hints,
                leading_lines: *leading_lines,
                max_body_lines: *max_body_lines,
                source_offset: *source_offset,
                limit: *limit,
                offset: *offset,
                generation: generation.as_deref(),
                detail: detail.as_deref(),
                active_node_run: active_node_run.as_deref(),
                active_node_scope: active_node_scope.as_deref(),
                active_node_baseline: active_node_baseline.as_deref(),
                active_node_claim_tree: active_node_claim_tree.as_deref(),
                active_node_in_place: *active_node_in_place,
                active_node_has_command: *active_node_has_command,
                admitted_scope,
                protected_paths,
            },
        ),
        CodeRequest::Search {
            query,
            scope,
            path,
            kind,
            limit,
            exact,
            offset,
            generation,
            detail,
            scope_name,
            include_preview,
            classification,
            include_pulse,
            include_excerpt,
            doc_type,
        } => search_handlers::handle_search(
            root,
            db,
            search_handlers::SearchArgs {
                query,
                scope: *scope,
                path: path.as_deref(),
                kind: kind.as_deref(),
                limit: *limit,
                exact: *exact,
                offset: *offset,
                generation: generation.as_deref(),
                detail: detail.as_deref(),
                scope_name: scope_name.as_deref(),
                include_preview: *include_preview,
                classification: classification.as_deref(),
                include_pulse: *include_pulse,
                include_excerpt: *include_excerpt,
                doc_type: doc_type.as_deref(),
            },
        ),
        CodeRequest::AstGrep {
            pattern,
            language,
            path,
            limit,
            offset,
            generation,
        } => search_handlers::handle_ast_grep(
            root,
            db,
            pattern,
            language.as_deref(),
            path.as_deref(),
            *limit,
            *offset,
            generation.as_deref(),
        ),
        CodeRequest::GetDoc {
            target,
            section,
            detail,
            limit,
            offset,
            generation,
            include_candidates,
        } => search_handlers::handle_get_doc(
            root,
            db,
            search_handlers::GetDocArgs {
                target,
                section: section.as_deref(),
                detail: *detail,
                limit: *limit,
                offset: *offset,
                generation: generation.as_deref(),
                include_candidates: *include_candidates,
            },
        ),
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
            let report =
                pipeline::delta_with_selection(root, db, &paths, adapter.as_deref().map(Path::new))
                    .map_err(storage_err)?;
            Ok(CodeResponse::Delta { report })
        }
        CodeRequest::GraphQuery {
            query_op,
            selector,
            path,
            depth,
            limit,
            offset,
            generation,
            direction,
            include_coverage,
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
                direction: *direction,
                include_coverage: *include_coverage,
            },
        ),
        CodeRequest::Inspect {
            selector,
            path,
            limit,
            offset,
            generation,
            show_source,
            leading_lines,
            max_body_lines,
            source_offset,
            detail,
            show_doc,
            include_coverage,
        } => nav_handlers::handle_inspect(
            root,
            db,
            nav_handlers::PagedSelectorArgs {
                selector,
                path: path.as_deref(),
                limit: *limit,
                offset: *offset,
                generation: generation.as_deref(),
                show_source: *show_source,
                leading_lines: *leading_lines,
                max_body_lines: *max_body_lines,
                source_offset: *source_offset,
                detail: detail.as_deref(),
                show_doc: *show_doc,
                include_coverage: *include_coverage,
            },
        ),
        CodeRequest::Explain {
            selector,
            path,
            direction,
            limit,
            offset,
            generation,
            show_source,
            leading_lines,
            max_body_lines,
            source_offset,
            detail,
            show_doc,
            include_coverage,
        } => nav_handlers::handle_explain(
            root,
            db,
            nav_handlers::PagedSelectorArgs {
                selector,
                path: path.as_deref(),
                limit: *limit,
                offset: *offset,
                generation: generation.as_deref(),
                show_source: *show_source,
                leading_lines: *leading_lines,
                max_body_lines: *max_body_lines,
                source_offset: *source_offset,
                detail: detail.as_deref(),
                show_doc: *show_doc,
                include_coverage: *include_coverage,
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
            detail,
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
                detail: detail.as_deref(),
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
    let summary = match path {
        Some(p) => {
            let o = reader
                .overview_for_path(p, &page, None)
                .map_err(storage_err)?;
            OverviewSummary {
                generation: o.generation,
                files: o.counts.files,
                nodes: o.counts.nodes,
                edges: o.counts.edges,
                doc_sections: o.counts.doc_sections,
            }
        }
        None => {
            let o = reader
                .overview_with_options(&OverviewOptions {
                    aspects: None,
                    lint: None,
                    page: &page,
                })
                .map_err(storage_err)?;
            let (files, nodes, edges, doc_sections) = o
                .counts
                .map(|c| (c.files, c.nodes, c.edges, c.doc_sections))
                .unwrap_or_default();
            OverviewSummary {
                generation: o.generation,
                files,
                nodes,
                edges,
                doc_sections,
            }
        }
    };
    Ok(CodeResponse::Overview(summary))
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
    let result = reader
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
    let items = analyze_payload_items(&result.payload);
    Ok(CodeResponse::Analyze(AnalyzeSummary {
        mode,
        target: target.to_owned(),
        generation: result.generation,
        items,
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
