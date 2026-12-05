use crate::db::reader::types as reader_types;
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
