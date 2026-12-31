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
}

pub(super) fn handle_inspect(
    root: &Path,
    db: &Path,
    args: PagedSelectorArgs<'_>,
) -> Result<CodeResponse, AcddError> {
    let reader = open_reader(db, root)?;
    let page = paged_with_gen(args.limit, args.offset, args.generation)?;
    let source = SourceOptions::resolve(&ResponsePolicy::default(), None, None, None, 0)?;
    let raw = match reader.inspect_with_path_options(
        root,
        args.selector,
        args.path,
        &InspectOptions {
            show_doc: true,
            source: &source,
            coverage: CoverageOptions::default(),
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
    let page = paged_with_gen(args.limit, args.offset, args.generation)?;
    let source = SourceOptions::resolve(&ResponsePolicy::default(), None, None, None, 0)?;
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
                show_doc: false,
                page: &page,
            },
            source: &source,
            coverage: CoverageOptions::default(),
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
    let page = paged_with_gen(limit, offset, generation)?;
    let view = match path {
        Some(p) => {
            let raw = reader
                .overview_for_path(p, &page, None)
                .map_err(storage_err)?;
            FullOverviewView::Scoped(Box::new(decode_typed(raw, "scoped overview")?))
        }
        None => {
            let raw = reader
                .overview_with_options(&OverviewOptions {
                    aspects: (!aspects.is_empty()).then_some(aspects),
                    lint: None,
                    page: &page,
                })
                .map_err(storage_err)?;
            FullOverviewView::Workspace(Box::new(decode_typed(raw, "workspace overview")?))
        }
    };
    Ok(CodeResponse::FullOverview(view))
}
