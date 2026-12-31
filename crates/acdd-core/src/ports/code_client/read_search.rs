//! Closed typed wire DTOs for `CodeRequest::Read` and `CodeRequest::Search` (zero `serde_json::Value`).

use super::common::{NodeDetailsView, NodeRefView, SourcePreviewView};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Graph pulse summary returned alongside `acdd_read` payloads (`reader/shields.rs::graph_signals`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadGraphPulseView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edges: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub callers: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub covering_tests: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub implementations: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invariants: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trait_siblings: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arch_rules: Vec<String>,
}

/// Compact invariant summary attached to outline `governance` payloads.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadGovernanceInvariantView {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
}

/// Current usage against a configured structural lint limit in outline `governance` payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadHeadroomView {
    pub used: usize,
    pub limit: usize,
}

/// Persisted full-workspace lint counts attached to outline `governance` payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadLintCountsView {
    pub errors: usize,
    pub warnings: usize,
}

/// Pre-edit governance summary emitted on `acdd_read --mode outline` (`FileGovernanceSummary`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadGovernanceView {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arch_rules: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invariants: Vec<ReadGovernanceInvariantView>,
    #[serde(default)]
    pub protected: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub covering_tests: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prod_lines: Option<ReadHeadroomView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir_entries: Option<ReadHeadroomView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lint: Option<ReadLintCountsView>,
}

/// Compact delta edit-pulse summary emitted on `acdd_read --mode delta` (`attach_delta_edit_pulse`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadDeltaPulseView {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
    #[serde(default)]
    pub findings: usize,
}

/// One item in a batch `acdd_read` response (`paths: [...]`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadBatchItemView {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_start_line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeRefView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_preview: Option<SourcePreviewView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_edit_shield: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit_pulse: Option<ReadDeltaPulseView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph_pulse: Option<ReadGraphPulseView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub governance: Option<ReadGovernanceView>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "in_write_scope"
    )]
    pub active_node_scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim_tree: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "Hints")]
    pub hints_text: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "_file_digest"
    )]
    pub file_digest: Option<String>,
}

/// Wire payload for `read` responses (1:1 schema with `acdd_code::reader::acdd_read_tool_with_digest`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadContent {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_start_line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_path_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_paths: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remaining_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeRefView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_preview: Option<SourcePreviewView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_edit_shield: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit_pulse: Option<ReadDeltaPulseView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph_pulse: Option<ReadGraphPulseView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub governance: Option<ReadGovernanceView>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "in_write_scope"
    )]
    pub active_node_scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim_tree: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "Hints")]
    pub hints_text: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty", rename = "batch")]
    pub batches: Vec<ReadBatchItemView>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "_file_digest"
    )]
    pub file_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty", rename = "_sections")]
    pub sections: Vec<String>,
}

/// Wire hit for flat `search` responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchHitView {
    pub path: String,
    pub line: usize,
    pub kind: String,
    pub name: String,
    pub snippet: String,
}

/// Typed `inspect_selector` hint attached to search node hits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchInspectSelectorView {
    pub selector: String,
    pub show_source: bool,
}

/// Direct caller summary attached to `SearchGraphPulseView`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchPulseCallersView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub availability: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occurrences: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preview: Vec<super::common::CodeNodeRefView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<super::common::CodeNodeRefView>,
}

/// Implementation count summary attached to `SearchGraphPulseView`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchPulseImplView {
    pub availability: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
}

/// Covering-tests summary attached to `SearchGraphPulseView`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchPulseCoveringTestsView {
    pub availability: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discovery_method: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<super::common::ReachingTestView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unresolved_references: Option<u64>,
}

/// Graph pulse evidence attached to a ranked search hit (`include_pulse=true`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchGraphPulseView {
    pub availability: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub callers: Option<SearchPulseCallersView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub implementations: Option<SearchPulseImplView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub covering_tests: Option<SearchPulseCoveringTestsView>,
}

/// One typed hit inside a federated search bucket (`nodes`, `docs`, `rules`, `config`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchBucketHitView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qualname: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_test: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub classification: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docstring_first_sentence: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspect_selector: Option<SearchInspectSelectorView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<NodeDetailsView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_preview: Option<SourcePreviewView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_snippet: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbound_callers: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph_pulse: Option<SearchGraphPulseView>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "doc_id")]
    pub doc_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excerpt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "rule_id")]
    pub rule_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Paginated federated search bucket (`nodes`, `docs`, `rules`, `config`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchBucketPageView {
    pub total: u64,
    #[serde(default)]
    pub offset: usize,
    #[serde(default)]
    pub limit: usize,
    #[serde(default)]
    pub has_more: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_offset: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<String>,
    #[serde(default)]
    pub items: Vec<SearchBucketHitView>,
}

/// Wire payload for `search` responses (supports both flat `matches` and federated buckets).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchResultView {
    pub generation: String,
    pub total: u64,
    pub matches: Vec<SearchHitView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<SearchBucketPageView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs: Option<SearchBucketPageView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sections: Option<SearchBucketPageView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<SearchBucketPageView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<SearchBucketPageView>,
}

/// Typed document section row returned by `get_doc`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocSectionItemView {
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "doc_id")]
    pub doc_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excerpt: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub referenced_symbols: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invariants: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtime: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_invariant: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

/// Typed document citation edge row returned by `get_doc`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocEdgeItemView {
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "doc_id")]
    pub doc_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
}

/// Typed referenced symbol row returned by `get_doc`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocRefSymbolView {
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "doc_id")]
    pub doc_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub citation_line: Option<usize>,
}

/// Paginated list inside `DocResultView`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocPageView<T> {
    pub total: u64,
    #[serde(default)]
    pub offset: usize,
    #[serde(default)]
    pub limit: usize,
    #[serde(default)]
    pub has_more: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_offset: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<String>,
    #[serde(default)]
    pub items: Vec<T>,
}

/// Source claim descriptor inside a documentary reference candidate.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocRefCandidateSourceView {
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "doc_id")]
    pub doc_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<i64>,
}

/// Target symbol descriptor inside a documentary reference candidate.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocRefCandidateTargetView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qualname: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<i64>,
}

/// Single documentary reference candidate entry.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocRefCandidateView {
    pub source: DocRefCandidateSourceView,
    pub target: DocRefCandidateTargetView,
}

/// Documentary reference candidates payload: either omitted notice or paged candidate list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum DocRefCandidatesView {
    Omitted { omitted: bool, hint: String },
    Page(DocPageView<DocRefCandidateView>),
}

/// Wire payload for `get_doc` responses.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocResultView {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub content: String,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sections: Option<DocPageView<DocSectionItemView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cites_doc: Option<DocPageView<DocEdgeItemView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cited_by_doc: Option<DocPageView<DocEdgeItemView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub referenced_symbols: Option<DocPageView<DocRefSymbolView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub referenced_symbol_candidates: Option<DocRefCandidatesView>,
}
