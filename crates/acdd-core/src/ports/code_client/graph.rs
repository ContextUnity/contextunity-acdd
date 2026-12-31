//! Lossless closed typed wire DTOs for all 10 `CodeGraphOp` queries.

use super::common::{
    CodeNodeRefView, CodePageView, GraphEdgeView, ReachingTestView, SymbolImpactView,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Closed set of W4c-2 graph query operations over `CodeMapReader::query_with_path_options` / `syntax_paged`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CodeGraphOp {
    Sql,
    Untested,
    Implementations,
    Slice,
    Unwired,
    Duplicates,
    DeadTails,
    Tests,
    ProveRemoval,
    Syntax,
}

impl CodeGraphOp {
    /// Canonical operation name passed to `CodeMapReader::query_with_path_options`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sql => "sql",
            Self::Untested => "untested",
            Self::Implementations => "implementations",
            Self::Slice => "slice",
            Self::Unwired => "unwired",
            Self::Duplicates => "duplicates",
            Self::DeadTails => "dead_tails",
            Self::Tests => "tests",
            Self::ProveRemoval => "prove_removal",
            Self::Syntax => "syntax",
        }
    }
}

/// Closed SQL cell scalar preserving type distinction (`1` vs `'1'`, `NULL` vs `'null'`, `1.5`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SqlCellView {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
}

/// Canonical `sql` query payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SqlQueryView {
    pub rows: CodePageView<BTreeMap<String, SqlCellView>>,
    pub ordering: String,
}

/// Node row inside `untested` response (compact node + optional signature).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UntestedNodeView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<i64>,
    pub id: String,
    pub kind: String,
    pub name: String,
    pub qualname: String,
    pub path: String,
    pub line: i64,
    pub end_line: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_test: Option<i64>,
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generated: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<super::common::NodeDetailsView>,
    pub signature: Option<String>,
}

/// Canonical `untested` query payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UntestedQueryView {
    pub nodes: CodePageView<UntestedNodeView>,
    pub meaning: String,
}

/// Canonical `implementations` query payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImplementationsQueryView {
    pub selector: String,
    pub nodes: CodePageView<CodeNodeRefView>,
}

/// Directory slice selector descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DirectorySelectorView {
    pub kind: String,
    pub path: String,
}

/// Representative edge pair inside inbound boundary module summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoundarySymbolPairView {
    #[serde(rename = "source_id")]
    pub source_symbol: String,
    #[serde(rename = "target_id")]
    pub target_symbol: String,
    pub kind: String,
}

/// Representative target inside outbound boundary module summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoundaryTargetView {
    #[serde(rename = "target_id")]
    pub target_symbol: String,
    pub name: String,
    pub signature: Option<String>,
    #[serde(rename = "source_id")]
    pub source_symbol: String,
    pub kind: String,
}

/// Inbound module summary entry inside `DirectoryBoundaryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoundaryInboundModuleView {
    pub module: String,
    pub edge_count: u64,
    pub symbol_pairs: Vec<BoundarySymbolPairView>,
}

/// Outbound module summary entry inside `DirectoryBoundaryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoundaryOutboundModuleView {
    pub module: String,
    pub edge_count: u64,
    pub targets: Vec<BoundaryTargetView>,
}

/// Exported symbol entry inside `DirectoryBoundaryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportedSymbolView {
    pub id: String,
    pub name: String,
    pub signature: Option<String>,
    pub external_caller_count: u64,
}

/// Boundary contract block inside `DirectorySliceView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DirectoryBoundaryView {
    pub exported_symbols: CodePageView<ExportedSymbolView>,
    pub inbound_modules: CodePageView<BoundaryInboundModuleView>,
    pub outbound_modules: CodePageView<BoundaryOutboundModuleView>,
}

/// Canonical directory `slice` payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DirectorySliceView {
    pub selector: DirectorySelectorView,
    pub scope: String,
    pub direction: String,
    pub requested_depth: u32,
    pub graph_depth_applied: u32,
    pub nodes: CodePageView<CodeNodeRefView>,
    pub edges: CodePageView<GraphEdgeView>,
    pub boundary_contract: DirectoryBoundaryView,
    pub hint: String,
}

/// Closed `slice` payload distinguishing directory slices from symbol traversals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SliceQueryView {
    Directory(DirectorySliceView),
    Traversal(SymbolImpactView),
}

/// Summary inside `unwired` query payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnwiredSummaryView {
    pub excluded_entrypoints_count: u64,
}

/// Canonical `unwired` query payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnwiredQueryView {
    pub nodes: CodePageView<CodeNodeRefView>,
    pub summary: UnwiredSummaryView,
    pub meaning: String,
}

/// Location entry inside a symbol duplicate group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SymbolDupLocationView {
    pub path: String,
    pub line: i64,
    pub end_line: i64,
}

/// Symbol duplicate group matching `spectrum/traversal/duplicates/mod.rs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SymbolDuplicateGroupView {
    pub name: String,
    pub kind: String,
    pub line_count: u64,
    pub match_type: String,
    pub locations: Vec<SymbolDupLocationView>,
    pub duplicate_count: u64,
    pub duplicated_lines: u64,
    pub suggestion: String,
}

/// Reuse hint entry emitted on symbol duplicates queries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DuplicateReuseHintView {
    pub probe_name: String,
    pub probe_path: String,
    pub probe_line: i64,
    pub owner_name: String,
    pub owner_path: String,
    pub owner_line: i64,
    pub owner_signature: Option<String>,
    pub inbound_callers: u64,
    pub similarity: f64,
}

/// File duplicate group matching `spectrum/traversal/duplicates/mod.rs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileDuplicateGroupView {
    pub digest: String,
    pub size_bytes: u64,
    pub duplicate_count: u64,
    pub locations: Vec<String>,
    pub suggestion: String,
}

/// Closed `duplicates` payload distinguishing `symbol` and `file` levels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "level", rename_all = "snake_case", deny_unknown_fields)]
pub enum DuplicatesQueryView {
    Symbol {
        operation: String,
        scope: Option<String>,
        min_lines: u64,
        total_duplicate_groups: u64,
        total_duplicated_lines: u64,
        items: Vec<SymbolDuplicateGroupView>,
        total: u64,
        offset: u64,
        limit: u64,
        has_more: bool,
        next_offset: Option<u64>,
        generation: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        reuse_hints: Vec<DuplicateReuseHintView>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        stale_files: Vec<String>,
    },
    File {
        operation: String,
        scope: Option<String>,
        total_duplicate_groups: u64,
        total_duplicated_bytes: u64,
        items: Vec<FileDuplicateGroupView>,
        total: u64,
        offset: u64,
        limit: u64,
        has_more: bool,
        next_offset: Option<u64>,
        generation: String,
    },
}

/// Test caller preview entry inside `PhantomTestedItemView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TestCallerPreviewView {
    pub id: String,
    pub name: String,
    pub qualname: String,
    pub path: String,
    pub line: i64,
}

/// Phantom-tested item inside `DeadTailsQueryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PhantomTestedItemView {
    pub id: String,
    pub name: String,
    pub qualname: String,
    pub kind: String,
    pub path: String,
    pub line: i64,
    pub end_line: i64,
    pub lines: i64,
    pub test_caller_count: u64,
    pub test_callers: Vec<TestCallerPreviewView>,
}

/// Dead-tail item inside `DeadTailsQueryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeadTailItemView {
    pub id: String,
    pub name: String,
    pub qualname: String,
    pub kind: String,
    pub path: String,
    pub line: i64,
    pub end_line: i64,
    pub lines: i64,
    pub dead_callees_count: u64,
}

/// Dangling call entry inside `DeadTailsQueryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DanglingCallView {
    pub path: String,
    pub symbol: String,
    pub kind: String,
    pub resolution: String,
}

/// Summary block inside `DeadTailsQueryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeadTailsSummaryView {
    pub phantom_tested_count: u64,
    pub dead_tails_count: u64,
    pub dangling_calls_count: u64,
}

/// Canonical `dead_tails` query payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeadTailsQueryView {
    pub operation: String,
    pub scope: Option<String>,
    pub generation: String,
    pub summary: DeadTailsSummaryView,
    pub phantom_tested: CodePageView<PhantomTestedItemView>,
    pub dead_tails: CodePageView<DeadTailItemView>,
    pub dangling_calls: CodePageView<DanglingCallView>,
}

/// Canonical `tests` query payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TestsQueryView {
    pub selector: CodeNodeRefView,
    pub direction: String,
    pub nodes: CodePageView<ReachingTestView>,
    pub discovery_method: String,
    pub unresolved_references: u64,
    pub scope: String,
}

/// Blocking reason inside `RemovalAssessmentView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemovalBlockingReasonView {
    pub kind: String,
    pub scope: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_least: Option<u64>,
}

/// Assessment block inside `ProveRemovalQueryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemovalAssessmentView {
    pub verdict: String,
    pub blocking_reasons: Vec<RemovalBlockingReasonView>,
}

/// Selected ID wrapper inside `ProveRemovalQueryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SelectedIdView {
    pub id: String,
}

/// Canonical `prove_removal` query payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProveRemovalQueryView {
    pub assessment: RemovalAssessmentView,
    pub selector: String,
    pub selected_ids: CodePageView<SelectedIdView>,
    pub incoming_dependencies: CodePageView<GraphEdgeView>,
    pub safe_to_remove: bool,
    pub unresolved_references: u64,
    pub parse_errors: u64,
    pub parse_gaps: u64,
    pub proof_scope: String,
    pub generation: String,
}

/// Syntax diagnostic row inside `SyntaxQueryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyntaxDiagnosticView {
    #[serde(rename = "rule_id")]
    pub rule_key: String,
    pub severity: String,
    pub language: String,
    pub path: String,
    pub line: i64,
    pub end_line: i64,
    pub message: String,
    pub message_truncated: i64,
}

/// Per-language coverage row inside `SyntaxQueryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyntaxLanguageCoverageView {
    pub language: String,
    pub files: u64,
    pub diagnostic_scope: String,
}

/// Coverage block inside `SyntaxQueryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyntaxCoverageView {
    pub scope: String,
    pub indexed_source_files: u64,
    pub other_indexed_files: u64,
    pub languages: Vec<SyntaxLanguageCoverageView>,
    pub unindexed_files: String,
    pub checks: Vec<String>,
    pub limitations: String,
}

/// Canonical `syntax` query payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyntaxQueryView {
    pub target: String,
    pub mode: String,
    pub status: String,
    pub diagnostics: CodePageView<SyntaxDiagnosticView>,
    pub coverage: SyntaxCoverageView,
    pub generation: String,
}

/// Closed adjacently tagged payload covering all 10 `CodeGraphOp` canonical producers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "op",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum GraphQueryPayload {
    Sql(SqlQueryView),
    Untested(UntestedQueryView),
    Implementations(ImplementationsQueryView),
    Slice(Box<SliceQueryView>),
    Unwired(UnwiredQueryView),
    Duplicates(DuplicatesQueryView),
    DeadTails(DeadTailsQueryView),
    Tests(TestsQueryView),
    ProveRemoval(ProveRemovalQueryView),
    Syntax(SyntaxQueryView),
}
