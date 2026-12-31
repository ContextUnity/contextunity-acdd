//! Lossless adjacently tagged per-mode `AnalyzePayload` (all 10 `AnalyzeMode` canonical shapes).

use super::common::{
    ChangedSymbolView, CodeNodeRefView, CodePageView, CyclesSummaryView, DiffChangesView,
    DiffReachingTestView, GovernedAffectedDocView, ReachedNodeView, UnmappedChangeView,
};
use super::score::ScorecardView;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// PageRank metadata inside `HotspotsAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PageRankMetaView {
    pub damping: f64,
    pub iterations: u64,
    pub converged: bool,
    pub graph_nodes: u64,
    pub graph_edges: u64,
}

/// Summary inside `HotspotsAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HotspotsSummaryView {
    pub total_symbols: u64,
    pub tested_symbols: u64,
    pub untested_symbols: u64,
}

/// Flat hotspot item matching `spectrum/analyze/hotspots.rs`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HotspotEntryView {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub qualname: String,
    pub path: String,
    pub line: i64,
    pub end_line: Option<i64>,
    pub language: Option<String>,
    pub hotspot_score: f64,
    pub pagerank: f64,
    pub fan_in: u64,
    pub fan_out: u64,
    pub loc: u64,
    pub complexity_proxy: u64,
    pub test_covered: bool,
    pub test_gap: bool,
}

/// Canonical `Hotspots` analyze payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HotspotsAnalyzeView {
    pub mode: String,
    pub target: String,
    pub pagerank: PageRankMetaView,
    pub summary: HotspotsSummaryView,
    pub hotspots: CodePageView<HotspotEntryView>,
    pub generation: String,
}

/// Summary inside `BoundaryAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoundarySummaryView {
    pub scoped_symbols: u64,
    pub public_symbols: u64,
    pub inbound_external_callers: u64,
    pub outbound_internal_groups: u64,
    pub outbound_external_groups: u64,
    pub outbound_unresolved_groups: u64,
    pub internal_only_public_count: u64,
}

/// Inbound external caller row inside `BoundaryAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoundaryCallerView {
    pub caller: String,
    pub caller_path: String,
    pub caller_line: i64,
    pub edge_kind: String,
    pub target: String,
}

/// Outbound dependency group row matching `spectrum/analyze/boundary.rs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoundaryDepView {
    pub target: String,
    pub scope: String,
    pub edge_count: u64,
    pub kinds: Vec<String>,
    pub targets: Vec<String>,
}

/// Flat internal-only public symbol item inside `BoundaryAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoundaryInternalPublicView {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub qualname: String,
    pub path: String,
    pub line: i64,
    pub end_line: Option<i64>,
    pub language: Option<String>,
    pub external_caller_count: u64,
    pub internal_caller_count: u64,
}

/// Canonical `Boundary` analyze payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoundaryAnalyzeView {
    pub mode: String,
    pub target: String,
    pub summary: BoundarySummaryView,
    pub inbound_callers: CodePageView<BoundaryCallerView>,
    pub outbound_dependencies: CodePageView<BoundaryDepView>,
    pub internal_only_public: CodePageView<BoundaryInternalPublicView>,
    pub generation: String,
}

/// Summary inside `EntrypointsAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EntrypointsSummaryView {
    pub total_roots: u64,
    pub explicit_entrypoints: u64,
    pub uncalled_public_roots: u64,
}

/// Flat entrypoint item matching `spectrum/analyze/entrypoints.rs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EntrypointEntryView {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub qualname: String,
    pub path: String,
    pub line: i64,
    pub end_line: Option<i64>,
    pub language: Option<String>,
    pub root_kind: String,
    pub category: String,
    pub hops: u64,
    pub call_path: Vec<String>,
    pub edge_kinds: Vec<String>,
}

/// `target` inside `EntrypointsAnalyzeView`: empty string (global) or resolved symbol node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum EntrypointTargetView {
    Scope(String),
    Symbol(Box<CodeNodeRefView>),
}

/// Canonical `Entrypoints` analyze payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EntrypointsAnalyzeView {
    pub mode: String,
    pub target: EntrypointTargetView,
    pub summary: EntrypointsSummaryView,
    pub roots: CodePageView<EntrypointEntryView>,
    pub generation: String,
}

/// Domain cluster entry inside `FileDomainEntryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DomainClusterView {
    pub lines: u64,
    pub symbols: Vec<String>,
}

/// Complex callable entry inside `FileDomainEntryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ComplexCallableView {
    pub name: String,
    pub cognitive_complexity: u64,
}

/// Summary inside `FileDomainsAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileDomainsSummaryView {
    pub files_analyzed: u64,
    pub multi_domain: u64,
    pub oversized_callables: u64,
    pub cohesive: u64,
}

/// Per-file domain report matching `spectrum/analyze/file_domains.rs::FileDomainReport`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileDomainEntryView {
    pub path: String,
    pub classification: String,
    pub prod_lines: u64,
    pub clusters: Vec<DomainClusterView>,
    pub hubs: Vec<String>,
    pub top_callables: Vec<ComplexCallableView>,
    pub split_plan: Vec<String>,
}

/// Canonical `FileDomains` analyze payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileDomainsAnalyzeView {
    pub mode: String,
    pub target: String,
    pub summary: FileDomainsSummaryView,
    pub files: CodePageView<FileDomainEntryView>,
    pub generation: String,
}

/// Summary inside `CochangeAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CochangeSummaryView {
    pub commits_scanned: u64,
    pub commits_skipped_large: u64,
    pub max_commits: u64,
    pub max_files_per_commit: u64,
    pub unlinked_pairs: u64,
}

/// Co-change pair row matching `spectrum/analyze/cochange.rs`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CochangePairView {
    pub file_a: String,
    pub file_b: String,
    pub cochange_count: u64,
    pub commits_a: u64,
    pub commits_b: u64,
    pub confidence: f64,
    pub static_edge: bool,
}

/// Canonical `Cochange` analyze payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CochangeAnalyzeView {
    pub mode: String,
    pub target: String,
    pub base: Option<String>,
    pub summary: CochangeSummaryView,
    pub pairs: CodePageView<CochangePairView>,
    pub generation: String,
    pub graph_generation: String,
}

/// Top diagnostic file row inside `SummaryAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SummaryTopFileView {
    pub path: String,
    pub parse_errors: u64,
    pub parse_gaps: u64,
    pub unresolved: u64,
}

/// Resolution status count row inside `SummaryAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolutionStatusCountView {
    pub status: String,
    pub total: u64,
}

/// Resolution cause count row inside `SummaryAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolutionCauseCountView {
    pub status: String,
    pub cause: String,
    pub total: u64,
    pub affected_files: u64,
}

/// Parse-error language count row inside `SummaryAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ParseErrorLanguageView {
    pub language: String,
    pub errors: u64,
    pub affected_files: u64,
}

/// Resolution language count row inside `SummaryAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolutionLanguageView {
    pub resolved: u64,
    pub ambiguous: u64,
    pub unresolved: u64,
    pub external_imports: u64,
}

/// Exact-file parse error row inside `SummaryAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SummaryErrorRowView {
    pub path: String,
    pub line: i64,
    pub end_line: i64,
    pub message: String,
    pub message_truncated: i64,
}

/// Exact-file resolution / external-import row inside `SummaryAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SummaryResolutionRowView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub line: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<i64>,
    pub expression: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    pub reason: Option<String>,
    pub snippet: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
}

/// Symbol claim metadata inside doc diagnostic findings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocSymbolClaimView {
    pub name: String,
    pub target_path: String,
    pub start_line: Option<i64>,
    pub end_line: Option<i64>,
}

/// Suggested replacement symbol inside `SummaryDocDiagnosticView::DeadDocSymbol`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocSuggestedSymbolView {
    pub name: String,
    pub path: String,
    pub line: i64,
}

/// Target symbol location inside `SummaryDocDiagnosticView::StaleDocSections`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocClaimTargetView {
    pub id: String,
    pub path: String,
    pub line: i64,
    pub end_line: i64,
}

/// Closed doc diagnostic union matching `spectrum/lint/docs/{invariants,claims}.rs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SummaryDocDiagnosticView {
    BrokenDocLink {
        path: String,
        line: i64,
        target: String,
    },
    DeadDocSymbol {
        path: String,
        line: i64,
        claim: DocSymbolClaimView,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        suggested_symbol: Option<DocSuggestedSymbolView>,
    },
    StaleDocSections {
        reason: String,
        path: String,
        line: i64,
        claim: DocSymbolClaimView,
        target: DocClaimTargetView,
        generation: String,
    },
}

/// Omitted cycles placeholder inside `SummaryAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OmittedCyclesView {
    pub omitted: bool,
    pub hint: String,
}

/// Closed cycles block inside `SummaryAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum AnalyzeCyclesView {
    Omitted(OmittedCyclesView),
    Computed(CyclesSummaryView),
}

/// Canonical `Summary` analyze payload matching `reader/diagnostics.rs::analyze_summary_paged`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SummaryAnalyzeView {
    pub target: String,
    pub scope: String,
    pub total_errors: u64,
    pub total_parse_gaps: u64,
    pub total_unresolved: u64,
    pub total_external_imports: u64,
    pub untested_public_surface: CodePageView<CodeNodeRefView>,
    pub resolution_languages: BTreeMap<String, ResolutionLanguageView>,
    pub cycles: AnalyzeCyclesView,
    pub generation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_files: Option<Vec<SummaryTopFileView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution_statuses: Option<Vec<ResolutionStatusCountView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution_causes: Option<Vec<ResolutionCauseCountView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_error_languages: Option<Vec<ParseErrorLanguageView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_gap_languages: Option<Vec<ParseErrorLanguageView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuation_hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub errors: Option<CodePageView<SummaryErrorRowView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_gaps: Option<CodePageView<SummaryErrorRowView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<CodePageView<SummaryResolutionRowView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_imports: Option<CodePageView<SummaryResolutionRowView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc_diagnostics: Option<CodePageView<SummaryDocDiagnosticView>>,
}

/// Canonical `DiffImpact` analyze payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiffImpactAnalyzeView {
    pub mode: String,
    pub target: String,
    pub base: Option<String>,
    pub generation: String,
    pub graph_generation: String,
    pub changes: DiffChangesView,
    pub changed_symbols: CodePageView<ChangedSymbolView>,
    pub nodes: CodePageView<ReachedNodeView>,
    pub tests: CodePageView<DiffReachingTestView>,
    pub uncovered_symbols: CodePageView<ChangedSymbolView>,
    pub affected_docs: CodePageView<GovernedAffectedDocView>,
    pub unmapped_changes: CodePageView<UnmappedChangeView>,
    pub complete: bool,
}

/// Summary inside `WorktreeDiffAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorktreeDiffSummaryView {
    pub active_worktrees: u64,
    pub overlays_scanned: u64,
    pub stale_overlays: u64,
    pub changed_files: u64,
    pub modified_symbols: u64,
    pub overlapping_files: u64,
    pub overlapping_symbols: u64,
    pub impacted_callers: u64,
    pub diagnostics: u64,
}

/// Per-file status inside a `WorktreeSliceView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorktreeChangedFileView {
    pub path: String,
    pub status: String,
}

/// Per-symbol change inside a `WorktreeSliceView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorktreeModifiedSymbolView {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub path: String,
    pub change: String,
}

/// Per-worktree slice inside `WorktreeDiffAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorktreeSliceView {
    pub path: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub overlay_status: String,
    #[serde(rename = "base_tree_oid")]
    pub base_tree_anchor: Option<String>,
    pub changed_files: Vec<WorktreeChangedFileView>,
    pub affected_owners: Vec<String>,
    pub modified_symbols: Vec<WorktreeModifiedSymbolView>,
}

/// Overlapping file row inside `WorktreeDiffAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorktreeOverlapFileView {
    pub path: String,
    pub worktrees: Vec<String>,
    pub statuses: BTreeMap<String, String>,
}

/// Overlapping symbol row inside `WorktreeDiffAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorktreeOverlapSymbolView {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub path: String,
    pub worktrees: Vec<String>,
}

/// Diagnostic item inside `WorktreeDiffAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorktreeDiagnosticView {
    pub code: String,
    pub worktree: String,
    pub message: String,
}

/// Impacted caller row inside `WorktreeDiffAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorktreeImpactedCallerView {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub qualname: String,
    pub path: String,
    pub line: i64,
    pub end_line: i64,
    pub language: String,
    pub target_symbols: Vec<String>,
    pub worktrees: Vec<String>,
}

/// Canonical `WorktreeDiff` analyze payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorktreeDiffAnalyzeView {
    pub mode: String,
    pub target: String,
    pub read_only: bool,
    pub primary_root: Option<String>,
    #[serde(rename = "base_tree_oid")]
    pub base_tree_anchor: Option<String>,
    pub summary: WorktreeDiffSummaryView,
    pub worktrees: Vec<WorktreeSliceView>,
    pub overlapping_files: Vec<WorktreeOverlapFileView>,
    pub overlapping_symbols: Vec<WorktreeOverlapSymbolView>,
    pub impacted_callers: Vec<WorktreeImpactedCallerView>,
    pub diagnostics: Vec<WorktreeDiagnosticView>,
}

/// Edge entry inside a shortest-path chain for `PathAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PathEdgeView {
    pub src: String,
    pub dst: String,
    pub kind: String,
    pub path: String,
    pub line: i64,
    pub occurrence_count: u64,
}

/// Shortest-path chain inside `PathAnalyzeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PathChainView {
    pub hops: u64,
    pub nodes: Vec<CodeNodeRefView>,
    pub edges: Vec<PathEdgeView>,
}

/// Canonical `Path` analyze payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PathAnalyzeView {
    pub mode: String,
    pub from: CodeNodeRefView,
    pub to: CodeNodeRefView,
    pub reachable: bool,
    pub shortest_hops: Option<u64>,
    pub max_depth: u64,
    pub total_paths: u64,
    pub paths: Vec<PathChainView>,
    pub generation: String,
}

/// Closed adjacently tagged payload covering all 10 `AnalyzeMode` variants.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "analyze_mode",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum AnalyzePayload {
    Hotspots(HotspotsAnalyzeView),
    Boundary(BoundaryAnalyzeView),
    Entrypoints(EntrypointsAnalyzeView),
    FileDomains(FileDomainsAnalyzeView),
    Cochange(CochangeAnalyzeView),
    Summary(SummaryAnalyzeView),
    DiffImpact(DiffImpactAnalyzeView),
    WorktreeDiff(WorktreeDiffAnalyzeView),
    Score(ScorecardView),
    Path(PathAnalyzeView),
}

/// Typed response envelope for `CodeRequest::AnalyzeDetail`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnalyzeResultView {
    pub generation: String,
    pub payload: AnalyzePayload,
}
