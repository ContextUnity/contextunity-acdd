use crate::store::reader::types as reader_types;
use acdd_core::response::{CoverageOptions, QueryOptions, SourceOptions, SymbolClassification};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

/// Scope selector for federated search across indexed symbols, docs, rules, and config.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchScope {
    #[default]
    Code,
    Docs,
    Rules,
    Config,
    All,
}

impl SearchScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Docs => "docs",
            Self::Rules => "rules",
            Self::Config => "config",
            Self::All => "all",
        }
    }
}

impl FromStr for SearchScope {
    type Err = anyhow::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "code" => Ok(Self::Code),
            "docs" => Ok(Self::Docs),
            "rules" => Ok(Self::Rules),
            "config" => Ok(Self::Config),
            "all" => Ok(Self::All),
            other => bail!("unsupported search scope '{other}'; expected one of: all, code, docs, rules, config"),
        }
    }
}

/// Federated search selection: scope, output toggles, and the caller's lint configuration for rule/config buckets.
pub struct FederatedSearch<'a> {
    /// Search buckets to populate.
    pub scope: SearchScope,
    /// Whether code hits carry bounded source previews.
    pub include_preview: bool,
    /// Whether code hits carry live-edit pulse evidence.
    pub include_pulse: bool,
    /// Caller lint configuration; absent means governance-free rule/config buckets.
    pub lint: Option<&'a crate::lint_contract::ArchitectureConfig>,
}

/// Filters and paging for a symbol search.
pub struct SearchOptions<'a> {
    /// Optional symbol kind.
    pub kind: Option<&'a str>,
    /// Optional symbol classification (`production`, `test`, `documentation`).
    pub classification: Option<SymbolClassification>,
    /// Workspace-relative file or directory scope.
    pub path: Option<&'a str>,
    /// Whether Markdown document symbols are included.
    pub include_docs: bool,
    /// Whether the name or qualified name must match exactly.
    pub exact: bool,
    /// Bounded page and generation contract.
    pub page: &'a QueryOptions,
}

/// Output controls for symbol inspection.
pub struct InspectOptions<'a> {
    /// Whether linked documentation is included.
    pub show_doc: bool,
    /// Optional bounded source preview.
    pub source: &'a SourceOptions,
    /// Optional resolution coverage.
    pub coverage: CoverageOptions,
    /// Bounded page and generation contract.
    pub page: &'a QueryOptions,
}

/// Output controls for symbol explanation.
pub struct SymbolExplainOptions<'a> {
    /// Core explanation direction, documentation inclusion, and paging contract.
    pub explain: reader_types::ExplainOptions<'a>,
    /// Optional bounded source preview.
    pub source: &'a SourceOptions,
    /// Optional resolution coverage.
    pub coverage: CoverageOptions,
}

/// Typed symbol snippet payload returned by `snippet_paged_with_response_budget` and `load_snippets_batch`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolSnippet {
    pub node: acdd_core::ports::code_client::common::CodeNodeRefView,
    pub generation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_preview: Option<acdd_core::ports::code_client::common::SourcePreviewView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
}

/// Typed symbol search result envelope returned by `search_with_options` and `search_code_with_navigation`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchNodesResult {
    pub pattern: String,
    pub nodes: acdd_core::ports::code_client::read_search::SearchBucketPageView,
}
