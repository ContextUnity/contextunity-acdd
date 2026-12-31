//! Direct-decode typed handlers for `inspect`, `explain`, `impact`, `export_map`, and `full_overview`.

use super::codec::{decode_typed, index_err_to_response, open_reader, paged_with_gen, storage_err};
use acdd_code::spectrum::map::{ExportFormat, MapOptions};
use acdd_code::spectrum::traversal::{ImpactDirection, TraversalMode, TraversalOptions};
use acdd_code::store::reader::{ExplainDirection, ExplainOptions, OverviewOptions};
use acdd_code::store::symbols::{InspectOptions, SymbolExplainOptions};
use acdd_core::errors::AcddError;
use acdd_core::ports::code_client::{
    CodeExplainDirection, CodeExportFormat, CodeImpactDirection, CodeResponse, ExportMapResultView,
    FullOverviewView, ImpactResultView,
};
use acdd_core::response::{CoverageOptions, ResponsePolicy, SourceOptions};
use std::path::Path;

pub(super) struct PagedSelectorArgs<'a> {
    pub selector: &'a str,
    pub path: Option<&'a str>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub generation: Option<&'a str>,
    pub show_source: Option<bool>,
    pub leading_lines: Option<usize>,
    pub max_body_lines: Option<usize>,
    pub source_offset: Option<usize>,
    pub detail: Option<&'a str>,
    pub show_doc: Option<bool>,
    pub include_coverage: bool,
}

fn resolve_nav_page(
    policy: &ResponsePolicy,
    args: &PagedSelectorArgs<'_>,
) -> Result<acdd_core::response::QueryOptions, AcddError> {
    let detail = match args.detail.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) if s.eq_ignore_ascii_case("full") => Some(acdd_core::response::Detail::Full),
        Some(s) if s.eq_ignore_ascii_case("compact") => Some(acdd_core::response::Detail::Compact),
        _ => None,
    };
    acdd_core::response::QueryOptions::resolve(
        policy,
        args.limit,
        args.offset.unwrap_or(0),
        detail,
        args.generation.map(str::to_owned),
    )
}

fn resolve_nav_source(
    policy: &ResponsePolicy,
    args: &PagedSelectorArgs<'_>,
) -> Result<SourceOptions, AcddError> {
    SourceOptions::resolve(
        policy,
        args.show_source,
        args.leading_lines,
        args.max_body_lines,
        args.source_offset.unwrap_or(0),
    )
}

pub(super) fn handle_inspect(
    root: &Path,
    db: &Path,
    args: PagedSelectorArgs<'_>,
) -> Result<CodeResponse, AcddError> {
    let reader = open_reader(db, root)?;
    let (adapter, _) = acdd_code::scanner::load_workspace(root, None)?;
    let page = resolve_nav_page(&adapter.response, &args)?;
    let source = resolve_nav_source(&adapter.response, &args)?;
    let raw = match reader.inspect_with_path_options(
        root,
        args.selector,
        args.path,
        &InspectOptions {
            show_doc: args.show_doc.unwrap_or(true),
            source: &source,
            coverage: CoverageOptions {
                include_coverage: args.include_coverage,
            },
            page: &page,
        },
    ) {
        Ok(v) => v,
        Err(err) => return index_err_to_response(err),
    };
    Ok(CodeResponse::Inspect(decode_typed(raw, "inspect")?))
}

pub(super) fn handle_explain(
    root: &Path,
    db: &Path,
    args: PagedSelectorArgs<'_>,
    direction: CodeExplainDirection,
) -> Result<CodeResponse, AcddError> {
    let reader = open_reader(db, root)?;
    let (adapter, _) = acdd_code::scanner::load_workspace(root, None)?;
    let page = resolve_nav_page(&adapter.response, &args)?;
    let source = resolve_nav_source(&adapter.response, &args)?;
    let explain_dir = match direction {
        CodeExplainDirection::Both => ExplainDirection::Both,
        CodeExplainDirection::Incoming => ExplainDirection::Incoming,
        CodeExplainDirection::Outgoing => ExplainDirection::Outgoing,
    };
    let raw = match reader.explain_with_path_options(
        root,
        args.selector,
        args.path,
        &SymbolExplainOptions {
            explain: ExplainOptions {
                direction: explain_dir,
                show_doc: args.show_doc.unwrap_or(false),
                page: &page,
            },
            source: &source,
            coverage: CoverageOptions {
                include_coverage: args.include_coverage,
            },
        },
    ) {
        Ok(v) => v,
        Err(err) => return index_err_to_response(err),
    };
    Ok(CodeResponse::Explain(decode_typed(raw, "explain")?))
}

pub(super) struct ImpactArgs<'a> {
    pub selector: Option<&'a str>,
    pub changes: Option<&'a str>,
    pub path: Option<&'a str>,
    pub direction: CodeImpactDirection,
    pub depth: Option<u32>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub generation: Option<&'a str>,
}

pub(super) fn handle_impact(
    root: &Path,
    db: &Path,
    args: ImpactArgs<'_>,
) -> Result<CodeResponse, AcddError> {
    let reader = open_reader(db, root)?;
    let page = paged_with_gen(args.limit, args.offset, args.generation)?;
    let dir = match args.direction {
        CodeImpactDirection::Inbound => ImpactDirection::Inbound,
        CodeImpactDirection::Outbound => ImpactDirection::Outbound,
    };
    let raw = match reader.impact_with_path_options(
        root,
        args.selector,
        args.changes,
        args.path,
        &TraversalOptions {
            depth: args.depth.unwrap_or(2),
            direction: dir,
            mode: TraversalMode::Calls,
            edge_types: None,
            page: &page,
        },
    ) {
        Ok(v) => v,
        Err(err) => return index_err_to_response(err),
    };
    let view = if args.changes.is_some() {
        ImpactResultView::GitChanges(decode_typed(raw, "impact git_changes")?)
    } else {
        ImpactResultView::Symbol(decode_typed(raw, "impact symbol")?)
    };
    Ok(CodeResponse::Impact(view))
}

pub(super) fn handle_export_map(
    root: &Path,
    db: &Path,
    format: CodeExportFormat,
    scope: Option<&str>,
    seed: Option<&str>,
    max_depth: usize,
) -> Result<CodeResponse, AcddError> {
    let reader = open_reader(db, root)?;
    let fmt = match format {
        CodeExportFormat::Json => ExportFormat::Json,
        CodeExportFormat::GraphMl => ExportFormat::GraphMl,
    };
    match reader.export_architecture_map(
        fmt,
        &MapOptions {
            scope,
            seed,
            max_depth,
        },
    ) {
        Ok(output) => Ok(CodeResponse::ExportMap(ExportMapResultView {
            format,
            output,
        })),
        Err(err) => index_err_to_response(err),
    }
}

fn includes_discovery(aspects: Option<&[String]>) -> bool {
    match aspects {
        None | Some([]) => true,
        Some(list) => list.iter().any(|aspect| {
            aspect
                .parse::<acdd_code::store::reader::OverviewAspect>()
                .is_ok_and(|a| {
                    a.is_discovery() || a == acdd_code::store::reader::OverviewAspect::Components
                })
        }),
    }
}

pub(super) fn handle_full_overview(
    root: &Path,
    db: &Path,
    path: Option<&str>,
    aspects: &[String],
    limit: Option<usize>,
    offset: Option<usize>,
    generation: Option<&str>,
) -> Result<CodeResponse, AcddError> {
    let reader = open_reader(db, root)?;
    let (adapter, lint_cfg) = acdd_code::scanner::load_workspace(root, None)?;
    let lint_opt = adapter.modules.is_enabled("lint").then_some(&lint_cfg);
    let page = paged_with_gen(limit, offset, generation)?;
    let view = match path {
        Some(p) => {
            let raw = reader
                .overview_for_path(p, &page, lint_opt)
                .map_err(storage_err)?;
            FullOverviewView::Scoped(Box::new(decode_typed(raw, "scoped overview")?))
        }
        None => {
            let raw = reader
                .overview_with_options(&OverviewOptions {
                    aspects: (!aspects.is_empty()).then_some(aspects),
                    lint: lint_opt,
                    page: &page,
                })
                .map_err(storage_err)?;
            let mut ws: acdd_core::ports::code_client::nav::WorkspaceOverviewView =
                decode_typed(raw, "workspace overview")?;
            if let Some(names) = adapter.modules.compiled_out_names() {
                ws.compiled_out = Some(names.into_iter().map(str::to_owned).collect());
            }
            let include_discovery = includes_discovery(if aspects.is_empty() {
                None
            } else {
                Some(aspects)
            });
            if include_discovery {
                let manifests = match acdd_code::scanner::discovery::manifest_components(
                    root,
                    &adapter,
                    &page,
                    &ws.generation,
                ) {
                    Ok(v) => decode_typed(v, "manifest components")?,
                    Err(err) => acdd_core::ports::code_client::ManifestComponentsView {
                        availability: "unavailable".to_owned(),
                        cause: Some(err.to_string()),
                        field: Some("manifest_components".to_owned()),
                        ..Default::default()
                    },
                };
                let hubs_raw = reader.documentation_hubs(&page).map_err(storage_err)?;
                let hubs = decode_typed(hubs_raw, "documentation hubs")?;
                ws.workspace_root = Some(root.display().to_string());
                ws.discovery = Some(acdd_core::ports::code_client::OverviewDiscoveryView {
                    workspace_root: root.display().to_string(),
                    manifest_components: Some(manifests),
                    documentation_hubs: Some(hubs),
                });
            }
            FullOverviewView::Workspace(Box::new(ws))
        }
    };
    Ok(CodeResponse::FullOverview(view))
}

#[cfg(test)]
mod tests {
    use super::includes_discovery;

    #[test]
    fn overview_includes_discovery_aspect_matrix() {
        assert!(includes_discovery(None));
        assert!(includes_discovery(Some(&["COMPONENTS".into()])));
        assert!(includes_discovery(Some(&["milestones".into()])));
        assert!(!includes_discovery(Some(&[
            "counts".into(),
            "cycles".into()
        ])));
    }
}
