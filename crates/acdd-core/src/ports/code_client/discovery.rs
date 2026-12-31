//! Closed typed wire DTOs for workspace discovery (`manifest_components`, `documentation_hubs`) and index freshness evidence.

use super::common::CodePageView;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Freshness admission evidence returned alongside `CodeResponse::RefreshWorktreeIndex`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FreshnessEvidenceView {
    pub status: String,
    pub output_root: String,
    pub corpus_hash: String,
    pub checked_at_unix_ms: u64,
    pub files_checked: usize,
    pub inventory_scan_ms: f64,
    pub refresh: String,
}

/// One manifest-backed component entry discovered under a workspace root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManifestComponentItemView {
    pub workspace: String,
    pub name: Option<String>,
    pub ecosystem: String,
    pub unit: String,
    pub root: String,
    pub manifest_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_members: Option<Vec<String>>,
}

/// One bounded diagnostic emitted while parsing workspace manifests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManifestDiagnosticView {
    pub workspace: String,
    pub manifest_path: String,
    pub code: String,
    pub reason: String,
}

/// Paginated or unavailable manifest-components discovery section.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManifestComponentsView {
    pub availability: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_more: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_offset: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<String>,
    #[serde(default)]
    pub items: Vec<ManifestComponentItemView>,
    #[serde(default)]
    pub diagnostics: Vec<ManifestDiagnosticView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic_total: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostics_truncated: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostics_available: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostics_cause: Option<String>,
}

/// One indexed documentation hub entry (first section of a Markdown document).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocHubItemView {
    #[serde(rename = "doc_id")]
    pub doc_key: String,
    pub path: String,
    pub section_title: String,
    pub doc_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
}

/// Workspace discovery block embedded inside `WorkspaceOverviewView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OverviewDiscoveryView {
    pub workspace_root: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_components: Option<ManifestComponentsView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub documentation_hubs: Option<CodePageView<DocHubItemView>>,
}
