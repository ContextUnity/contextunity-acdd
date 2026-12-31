//! Shared leaf wire DTOs reused across graph, navigation, and analyze RPC payloads.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Canonical paged envelope matching `store/paging.rs::value()`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CodePageView<T> {
    pub total: u64,
    pub offset: u64,
    pub limit: u64,
    pub has_more: bool,
    pub next_offset: Option<u64>,
    pub items: Vec<T>,
    pub generation: String,
}

/// Extended typed fields of `nodes.details` (boxed inside [`NodeDetailsView`] to keep wire enums compact).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct NodeDetailsExtendedView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_public: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub param_types: Option<std::collections::BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receiver_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impl_trait: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias_target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vals_key_count: Option<u64>,
}

/// Typed subset of `nodes.details` projected on `inspect` / `explain` / `search` nodes.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct NodeDetailsView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entrypoint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_test: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_async: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(flatten, default)]
    pub extended: Box<NodeDetailsExtendedView>,
}

/// Canonical compact node projection matching `store/reader/projection.rs::nodes_with_path`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CodeNodeRefView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<i64>,
    pub id: String,
    pub kind: String,
    pub name: String,
    pub qualname: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_id: Option<i64>,
    pub path: String,
    pub line: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_test: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generated: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<NodeDetailsView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_hash: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_path_id: Option<i64>,
}

/// Alias for [`CodeNodeRefView`] used by `read_search` DTOs.
pub type NodeRefView = CodeNodeRefView;

/// Bounded source-window metadata attached to symbol `acdd_read` / `inspect` / `explain` payloads.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourcePreviewView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_body_lines: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_offset: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_lines: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leading_lines: Option<usize>,
    #[serde(default)]
    pub next_source_offset: Option<usize>,
    #[serde(default)]
    pub has_more: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub omitted_leading_lines: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub omitted_body_lines: Option<usize>,
    #[serde(default)]
    pub truncated_line: bool,
    #[serde(default)]
    pub continuation_hint: Option<String>,
}

/// Canonical compact edge projection matching `store/reader/projection.rs::edges`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphEdgeView {
    #[serde(rename = "src_public_id")]
    pub src_symbol: Option<String>,
    #[serde(rename = "dst_public_id")]
    pub dst_symbol: Option<String>,
    pub kind: String,
    pub path: Option<String>,
    pub line: Option<i64>,
    pub confidence: Option<String>,
    pub occurrence_count: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
}

/// Canonical `explain` edge row carrying direction-projected endpoints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DirectedEdgeView {
    #[serde(
        default,
        rename = "src_public_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub src_symbol: Option<String>,
    #[serde(
        default,
        rename = "dst_public_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub dst_symbol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dst_name: Option<String>,
    pub kind: String,
    pub path: Option<String>,
    pub line: Option<i64>,
    pub confidence: Option<String>,
    pub occurrence_count: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
}

/// Predecessor hop linking a reached node back to the traversal seed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ViaPredecessorView {
    pub id: String,
    pub name: String,
    pub kind: String,
}

/// Flat reached-node item inside traversal / impact / diff-impact responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReachedNodeView {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub qualname: String,
    pub path: String,
    pub line: i64,
    pub end_line: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_seed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<DirectedEdgeView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<ViaPredecessorView>,
}

/// Strongly connected component entry inside `CyclesSummaryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CycleComponentView {
    pub node_count: u64,
    pub representative: String,
    pub path: String,
    pub line: i64,
}

/// Canonical computed cycles summary from `spectrum/traversal/cycles.rs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CyclesSummaryView {
    pub total: u64,
    pub total_nodes: u64,
    pub largest: Vec<CycleComponentView>,
    pub omitted_cycles: u64,
    pub continuation_hint: Option<String>,
}

/// Source pointer on a governing invariant entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InvariantSourceView {
    pub path: String,
    pub line: i64,
}

/// Direct governing invariant entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GoverningInvariantItemView {
    pub id: String,
    pub rule: Option<String>,
    pub source: InvariantSourceView,
}

/// Omitted governing invariant source entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OmittedInvariantSourceView {
    pub id: String,
    pub source: InvariantSourceView,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
}

/// Canonical `governing_invariants` summary attached to inspect / impact payloads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GoverningInvariantsView {
    pub direct: Vec<GoverningInvariantItemView>,
    pub omitted_direct: u64,
    pub transitive_ids: Vec<String>,
    pub omitted_transitive: u64,
    pub omitted_sources: Vec<OmittedInvariantSourceView>,
}

/// Analysis gap entry surfaced on inspect / explain payloads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnalysisGapView {
    pub path: String,
    pub line: i64,
    pub reason: String,
    pub evidence: String,
    pub scope_symbol: String,
}

/// Inclusive line range for a Git diff hunk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LineRangeView {
    pub start: u64,
    pub end: u64,
}

/// Per-file Git diff record inside `DiffChangesView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangedFileView {
    pub path: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub ranges: Vec<LineRangeView>,
}

/// Canonical `changes` block returned by `diff_impact` (always emits `base`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiffChangesView {
    pub mode: String,
    pub base: Option<String>,
    pub files: Vec<ChangedFileView>,
}

/// Canonical `changes` block returned by `impact(changes=...)` (omits `base`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImpactChangesView {
    pub mode: String,
    pub files: Vec<ChangedFileView>,
}

/// Flat changed-symbol entry inside `diff_impact` and `impact(changes=...)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangedSymbolView {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub qualname: String,
    pub path: String,
    pub line: i64,
    pub end_line: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    pub signature_touched: bool,
}

/// One node along a verified test-to-target call path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerifiedCallPathNodeView {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub path: String,
    pub line: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_role: Option<String>,
}

/// Connection evidence tying a test case to a target symbol.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReachingTestConnectionView {
    pub relation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_path: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_call_path_nodes: Option<Vec<VerifiedCallPathNodeView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// Test symbol reaching a queried symbol via `tests` query (`test_discovery.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReachingTestView {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub qualname: String,
    pub path: String,
    pub line: i64,
    pub end_line: Option<i64>,
    pub language: Option<String>,
    pub test_role: Option<String>,
    pub connection: ReachingTestConnectionView,
}

/// Connection evidence on `diff_impact` / `impact(changes=...)` test rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiffReachingTestConnectionView {
    pub kind: String,
    pub call_path: Vec<String>,
    pub verified_call_path_nodes: Vec<VerifiedCallPathNodeView>,
}

/// Test symbol reaching a changed symbol via `diff_impact` / `impact(changes=...)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiffReachingTestView {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub qualname: String,
    pub path: String,
    pub line: i64,
    pub end_line: Option<i64>,
    pub language: Option<String>,
    pub test_role: Option<String>,
    pub hops: u64,
    pub connection: DiffReachingTestConnectionView,
}

/// Diff hunk that could not be mapped to an indexed symbol.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnmappedChangeView {
    pub path: String,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
}

/// Affected documentation section returned by symbol-seed `impact`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AffectedDocView {
    #[serde(rename = "doc_id")]
    pub doc_key: String,
    pub path: String,
    pub section_title: String,
    pub doc_type: String,
    pub line: Option<i64>,
}

/// Governed documentation section returned by `diff_impact.affected_docs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GovernedAffectedDocView {
    #[serde(rename = "doc_id")]
    pub doc_key: String,
    pub path: String,
    pub section_title: String,
    pub doc_type: String,
    #[serde(rename = "invariant_id")]
    pub invariant_key: String,
    pub rule: Option<String>,
    pub line: Option<i64>,
    pub target_symbol: String,
}

/// Traversal direction for `CodeRequest::Impact`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CodeImpactDirection {
    #[default]
    Inbound,
    Outbound,
}

/// Canonical symbol-seed traversal payload shared by `Impact::Symbol` and `Slice::Traversal`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SymbolImpactView {
    pub selector: CodeNodeRefView,
    pub direction: CodeImpactDirection,
    pub depth: u32,
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_types: Option<Vec<String>>,
    pub nodes: CodePageView<ReachedNodeView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub governing_invariants: Option<GoverningInvariantsView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub affected_docs: Option<CodePageView<AffectedDocView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_errors: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_gaps: Option<u64>,
}
