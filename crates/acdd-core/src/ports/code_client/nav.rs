//! Lossless wire DTOs for navigation (`inspect`, `explain`, `impact`), `export_map`, overview, and selector errors.

use super::common::{
    AnalysisGapView, ChangedSymbolView, CodeImpactDirection, CodeNodeRefView, CodePageView,
    CyclesSummaryView, DiffReachingTestView, DirectedEdgeView, GoverningInvariantsView,
    ImpactChangesView, ReachedNodeView, SourcePreviewView, SymbolImpactView, UnmappedChangeView,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Closed direction selector for `CodeRequest::Explain`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CodeExplainDirection {
    #[default]
    Both,
    Incoming,
    Outgoing,
}

/// Closed output format for `CodeRequest::ExportMap`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CodeExportFormat {
    #[default]
    Json,
    GraphMl,
}

/// Typed candidate metadata for `SelectorFailureView::Ambiguous`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AmbiguousCandidateView {
    pub id: String,
    pub path: String,
    pub line: i64,
    pub qualname: String,
    pub signature: String,
}

/// Structured selector failure returned instead of an untyped `StorageError`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "selector_error", rename_all = "snake_case", deny_unknown_fields)]
pub enum SelectorFailureView {
    NotFound {
        selector: String,
        suggestions: Vec<String>,
    },
    Ambiguous {
        selector: String,
        candidates: Vec<AmbiguousCandidateView>,
    },
    AmbiguousPaths {
        selector: String,
        candidates: Vec<String>,
    },
    InvalidSyntax {
        selector: String,
        reason: String,
    },
    DocLink {
        target: String,
    },
}

impl std::fmt::Display for SelectorFailureView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound {
                selector,
                suggestions,
            } => {
                write!(
                    f,
                    "selector not found: {selector}; use acdd_search (CLI `acdd search`) to find an indexed symbol id, code_map_overview to inspect indexed paths, or get_doc for Markdown files. File paths are passed without a file: prefix"
                )?;
                if !suggestions.is_empty() {
                    write!(f, "; suggestions: {}", suggestions.join(", "))?;
                }
                Ok(())
            }
            Self::Ambiguous {
                selector,
                candidates,
            } => {
                write!(f, "ambiguous selector {selector}; candidates: ")?;
                for (i, c) in candidates.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{} ({}:{})", c.id, c.path, c.line)?;
                }
                Ok(())
            }
            Self::AmbiguousPaths {
                selector,
                candidates,
            } => write!(
                f,
                "ambiguous path selector '{selector}'; candidates: {}",
                candidates.join(", ")
            ),
            Self::InvalidSyntax { selector, reason } => {
                if selector.trim().is_empty() {
                    write!(f, "selector is empty; {reason}")
                } else {
                    write!(f, "invalid selector '{selector}': {reason}")
                }
            }
            Self::DocLink { target } => {
                write!(
                    f,
                    "'{target}' is a Markdown document; use get_doc or search_docs (e.g. get_doc(path_or_id=\"{target}\"))"
                )
            }
        }
    }
}

/// Call count + preview list inside `SymbolCallsSummaryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CallDirectionSummaryView {
    pub count: u64,
    pub occurrences: u64,
    pub preview: Vec<CodeNodeRefView>,
}

/// Inbound/outbound direct call summary inside `SymbolSummaryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SymbolCallsSummaryView {
    pub inbound: CallDirectionSummaryView,
    pub outbound: CallDirectionSummaryView,
}

/// Container / receiver descriptor inside `SymbolSummaryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SymbolContainerView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub kind: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qualname: Option<String>,
    pub path: String,
    pub line: i64,
}

/// Method metadata inside `SymbolSummaryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SymbolMethodSummaryView {
    pub receiver: Option<String>,
    pub receiver_name: Option<String>,
    pub is_static: Option<bool>,
}

/// Canonical `summary` block emitted by `summarize_symbol` on `inspect` and `explain`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SymbolSummaryView {
    pub signature: Option<String>,
    pub docstring: Option<String>,
    pub container: Option<SymbolContainerView>,
    pub calls: SymbolCallsSummaryView,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<SymbolMethodSummaryView>,
}

/// Document item returned inside `inspect.documents` when `show_doc=true`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InspectDocumentView {
    #[serde(rename = "doc_id")]
    pub doc_key: String,
    pub path: String,
    pub section_title: String,
    pub doc_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invariants: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub referenced_symbols: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtime: Option<f64>,
    pub size: u64,
    pub is_invariant: i64,
}

/// Empty documents placeholder emitted when `show_doc=false`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EmptyDocumentsView {
    pub total: u64,
}

/// Closed `documents` block matching `store/reader/inspect.rs`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum InspectDocumentsView {
    Paged(CodePageView<InspectDocumentView>),
    Empty(EmptyDocumentsView),
}

/// Document reference row inside `inspect.documented_in`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocumentedInRowView {
    #[serde(rename = "doc_id")]
    pub doc_key: String,
    pub path: String,
    pub section_title: String,
    pub doc_type: String,
    pub doc_line: i64,
    pub line: i64,
}

/// Single resolution-coverage row inside `inspect` / `explain` `coverage.items`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct InspectCoverageRowView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
}

/// Per-status count inside `inspect` / `explain` `coverage.statuses`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InspectCoverageStatusView {
    pub status: String,
    pub total: u64,
}

/// Resolution coverage page attached to `inspect` / `explain` when `include_coverage=true`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InspectCoverageView {
    pub total: u64,
    pub offset: u64,
    pub limit: u64,
    pub has_more: bool,
    pub next_offset: Option<u64>,
    #[serde(default)]
    pub items: Vec<InspectCoverageRowView>,
    pub generation: String,
    #[serde(default)]
    pub statuses: Vec<InspectCoverageStatusView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail_hint: Option<String>,
}

/// Canonical `CodeRequest::Inspect` payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InspectResultView {
    pub generation: String,
    pub node: CodeNodeRefView,
    pub documents: InspectDocumentsView,
    pub documented_in: CodePageView<DocumentedInRowView>,
    pub governing_invariants: GoverningInvariantsView,
    pub analysis_gaps: CodePageView<AnalysisGapView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage: Option<InspectCoverageView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<SymbolSummaryView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_preview: Option<SourcePreviewView>,
}

/// Omitted directional relation emitted by `explain` when filtered by direction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OmittedRelationView {
    pub total: u64,
    pub omitted: bool,
    pub hint: String,
}

/// Closed directional relation inside `ExplainResultView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ExplainRelationView {
    Paged(CodePageView<DirectedEdgeView>),
    Omitted(OmittedRelationView),
}

/// Implementor row inside `ExplainResultView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExplainImplementorView {
    #[serde(rename = "src_public_id")]
    pub src_symbol: Option<String>,
    pub kind: String,
    pub path: Option<String>,
    pub line: Option<i64>,
    pub evidence: Option<String>,
    pub name: Option<String>,
    pub node_kind: Option<String>,
}

/// Implemented target row inside `ExplainResultView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExplainImplementedView {
    #[serde(rename = "dst_public_id")]
    pub dst_symbol: Option<String>,
    pub kind: String,
    pub path: Option<String>,
    pub line: Option<i64>,
    pub evidence: Option<String>,
    pub name: Option<String>,
    pub node_kind: Option<String>,
}

/// Canonical `CodeRequest::Explain` payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExplainResultView {
    pub generation: String,
    pub direction: CodeExplainDirection,
    pub node: CodeNodeRefView,
    pub documents: InspectDocumentsView,
    pub incoming: ExplainRelationView,
    pub outgoing: ExplainRelationView,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<SymbolSummaryView>,
    pub analysis_gaps: CodePageView<AnalysisGapView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage: Option<InspectCoverageView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub implementors: Vec<ExplainImplementorView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub implements: Vec<ExplainImplementedView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_preview: Option<SourcePreviewView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<String>,
}

/// Selector header inside `GitChangesImpactView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GitChangesSelectorView {
    pub kind: String,
    pub mode: String,
}

/// Canonical `impact(changes=...)` payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GitChangesImpactView {
    pub selector: GitChangesSelectorView,
    pub direction: CodeImpactDirection,
    pub depth: u32,
    pub mode: String,
    pub generation: String,
    pub graph_generation: String,
    pub changes: ImpactChangesView,
    pub changed_symbols: CodePageView<ChangedSymbolView>,
    pub nodes: CodePageView<ReachedNodeView>,
    pub tests: CodePageView<DiffReachingTestView>,
    pub unmapped_changes: CodePageView<UnmappedChangeView>,
    pub complete: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_errors: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_gaps: Option<u64>,
}

/// Closed `CodeRequest::Impact` payload distinguishing symbol seeds from Git changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "impact_kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ImpactResultView {
    Symbol(SymbolImpactView),
    GitChanges(GitChangesImpactView),
}

/// Typed response payload for `CodeRequest::ExportMap`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportMapResultView {
    pub format: CodeExportFormat,
    pub output: String,
}

/// Indexed counts block inside `WorkspaceOverviewView` / `ScopedOverviewView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OverviewCountsView {
    pub files: u64,
    pub nodes: u64,
    pub edges: u64,
    pub doc_sections: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_errors: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_gaps: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unresolved: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_imports: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<Box<OverviewCountsView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked: Option<Box<OverviewCountsView>>,
}

/// Per-language breakdown inside `WorkspaceOverviewView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OverviewLanguageView {
    pub language: String,
    pub files: u64,
    pub resolved: u64,
    pub ambiguous: u64,
    pub unresolved: u64,
    pub external_imports: u64,
    pub parse_errors: u64,
    pub parse_gaps: u64,
}

/// Component entry inside `WorkspaceOverviewView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OverviewComponentView {
    pub id: String,
    pub name: String,
    pub path: String,
}

/// Entrypoint row inside `WorkspaceOverviewView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OverviewEntrypointView {
    pub category: String,
    pub id: String,
    pub kind: String,
    pub name: String,
    pub qualname: String,
    pub path: String,
    pub start_line: i64,
    pub signature: Option<String>,
    pub outgoing_calls: u64,
}

/// Largest skipped-file entry inside `OverviewSkippedFilesView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OverviewSkippedFileEntryView {
    pub path: String,
    pub status: String,
    pub reason: String,
    pub bytes: i64,
    pub language: String,
}

/// Skipped-files summary attached to overview responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OverviewSkippedFilesView {
    pub total: u64,
    pub by_reason: BTreeMap<String, u64>,
    pub largest: Vec<OverviewSkippedFileEntryView>,
}

/// Per-directory coverage entry inside `WorkspaceOverviewView`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OverviewDirCoverageView {
    pub directory: String,
    pub indexed: u64,
    pub tracked: u64,
    pub share: f64,
}

/// Per-context resolution health entry (`prod` / `tests`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "availability", rename_all = "snake_case", deny_unknown_fields)]
pub enum ContextHealthView {
    Available {
        resolved: u64,
        denominator: u64,
        percent: f64,
        unresolved: u64,
        ambiguous: u64,
        external_imports: u64,
    },
    Unavailable {
        cause: String,
        resolved: u64,
        unresolved: u64,
        ambiguous: u64,
        external_imports: u64,
    },
}

/// Closed resolution health status inside `WorkspaceCoverageView`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "availability", rename_all = "snake_case", deny_unknown_fields)]
pub enum ResolutionHealthView {
    Available {
        resolved: u64,
        denominator: u64,
        percent: f64,
        prod: ContextHealthView,
        tests: ContextHealthView,
    },
    Unavailable {
        cause: String,
        prod: ContextHealthView,
        tests: ContextHealthView,
    },
}

/// Closed `diagnostic_reasons` block inside `WorkspaceCoverageView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "availability", rename_all = "snake_case", deny_unknown_fields)]
pub enum DiagnosticReasonsView {
    Available {
        counts: BTreeMap<String, BTreeMap<String, u64>>,
    },
    Unavailable {
        cause: String,
    },
}

/// Per-workspace coverage entry inside `WorkspaceOverviewView`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceCoverageView {
    pub name: String,
    pub root: String,
    pub path_prefix: String,
    pub resolved: u64,
    pub ambiguous: u64,
    pub unresolved: u64,
    pub external_imports: u64,
    pub resolution_health: ResolutionHealthView,
    pub diagnostic_reasons: DiagnosticReasonsView,
}

/// Module node row inside `OverviewTopologyView`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TopologyModuleView {
    pub module: String,
    pub role: String,
    pub symbol_count: u64,
    pub table_count: u64,
    pub internal_edges: u64,
    pub inbound_external_edges: u64,
    pub outbound_external_edges: u64,
    pub entrypoint_count: u64,
    pub table_query_count: u64,
    pub cohesion_ratio: f64,
}

/// Module edge row inside `OverviewTopologyView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TopologyEdgeView {
    pub source_module: String,
    pub target_module: String,
    pub edge_count: u64,
    pub dominant_kind: String,
}

/// Canonical `topology` block inside `WorkspaceOverviewView`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OverviewTopologyView {
    pub modules: CodePageView<TopologyModuleView>,
    pub module_edges: CodePageView<TopologyEdgeView>,
}

/// Metadata key/value row inside `WorkspaceOverviewView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OverviewMetadataRowView {
    pub key: String,
    pub value: String,
}

/// Canonical owner card inside `WorkspaceOverviewView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CanonicalOwnerCardView {
    pub rule: String,
    pub owners: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concern: Option<String>,
}

/// Scoped language row inside `ScopedOverviewView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScopedLanguageView {
    pub language: String,
    pub files: u64,
}

/// Scoped file row inside `ScopedOverviewView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScopedFileView {
    pub path: String,
    pub language: Option<String>,
    pub symbols: u64,
}

/// Canonical workspace overview payload (every aspect optional so subsets succeed cleanly).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceOverviewView {
    pub generation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topology: Option<OverviewTopologyView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entrypoints: Option<CodePageView<OverviewEntrypointView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub components: Option<CodePageView<OverviewComponentView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counts: Option<OverviewCountsView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped_files: Option<OverviewSkippedFilesView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory_coverage: Option<Vec<OverviewDirCoverageView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub languages: Option<CodePageView<OverviewLanguageView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage_by_workspace: Option<CodePageView<WorkspaceCoverageView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compiled_profiles: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycles: Option<CyclesSummaryView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Vec<OverviewMetadataRowView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lint_zones: Option<BTreeMap<String, Vec<String>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_rules: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canonical_owners: Option<Vec<CanonicalOwnerCardView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compiled_out: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_root: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discovery: Option<super::discovery::OverviewDiscoveryView>,
}

/// Canonical scoped-path overview payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScopedOverviewView {
    pub path: String,
    pub counts: OverviewCountsView,
    pub languages: CodePageView<ScopedLanguageView>,
    pub files: CodePageView<ScopedFileView>,
    pub lint_zones: Vec<String>,
    pub active_rules: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped_files: Option<OverviewSkippedFilesView>,
    pub generation: String,
}

/// Closed `CodeRequest::FullOverview` payload distinguishing workspace from scoped overviews.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "scope_kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum FullOverviewView {
    Workspace(Box<WorkspaceOverviewView>),
    Scoped(Box<ScopedOverviewView>),
}
