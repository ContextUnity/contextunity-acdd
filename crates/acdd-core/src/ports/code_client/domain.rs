//! Closed Value-free wire DTOs for domain checks, freshness, lint validation, budget facts, and context lenses.

use crate::config::schema::ScannerLimits;
use crate::config::{Adapter, LinkedWorkspace, SpecConfig};
use crate::contracts::ids::{RuleId, TreeOid};
use crate::file_roles::{FileRolePatterns, TestLineSpans};
use crate::path_policy::WorkspacePathPolicy;
use crate::subsystems::SubsystemId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// Closed wire projection of [`FileRolePatterns`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileRolePatternsWire {
    pub production: Vec<String>,
    pub test: Vec<String>,
    pub generated: Vec<String>,
}

/// Closed wire projection of [`ScannerLimits`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScannerLimitsWire {
    pub max_files: usize,
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
    pub max_metadata_bytes: usize,
    pub allow_broad_root: bool,
}

/// Closed wire projection of [`LinkedWorkspace`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkedWorkspaceWire {
    pub name: String,
    pub path: PathBuf,
    pub roots: Vec<PathBuf>,
    pub ignored_names: BTreeSet<String>,
    pub lint: bool,
}

/// Closed wire projection of the effective host [`Adapter`] fields consumed by `acdd-code`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EffectiveAdapterWire {
    pub sensitive: Vec<String>,
    pub adapter_path: Option<PathBuf>,
    pub limits: ScannerLimitsWire,
    pub roots: Vec<PathBuf>,
    pub file_roles: FileRolePatternsWire,
    pub docs: Vec<String>,
    pub ignored_names: BTreeSet<String>,
    pub digest: String,
    pub linked_workspaces: Vec<LinkedWorkspaceWire>,
    pub lint_dirs: Vec<String>,
    pub frameworks_dirs: Vec<String>,
    pub spec_paths: Vec<String>,
    pub index_zones: BTreeMap<String, Vec<String>>,
    pub docs_enabled: bool,
    pub lint_enabled: bool,
    pub code_enabled: bool,
}

impl EffectiveAdapterWire {
    /// Projects the host [`Adapter`] into its closed wire representation.
    #[must_use]
    pub fn from_adapter(adapter: &Adapter) -> Self {
        Self {
            sensitive: adapter.sensitive.clone(),
            adapter_path: adapter.adapter_path.clone(),
            limits: ScannerLimitsWire {
                max_files: adapter.limits.max_files,
                max_file_bytes: adapter.limits.max_file_bytes,
                max_total_bytes: adapter.limits.max_total_bytes,
                max_metadata_bytes: adapter.limits.max_metadata_bytes,
                allow_broad_root: adapter.limits.allow_broad_root,
            },
            roots: adapter.roots.clone(),
            file_roles: FileRolePatternsWire {
                production: adapter.file_roles.production.clone(),
                test: adapter.file_roles.test.clone(),
                generated: adapter.file_roles.generated.clone(),
            },
            docs: adapter.docs.clone(),
            ignored_names: adapter.ignored_names.clone(),
            digest: adapter.digest.clone(),
            linked_workspaces: adapter
                .linked_workspaces
                .iter()
                .map(|w| LinkedWorkspaceWire {
                    name: w.name.clone(),
                    path: w.path.clone(),
                    roots: w.roots.clone(),
                    ignored_names: w.ignored_names.clone(),
                    lint: w.lint,
                })
                .collect(),
            lint_dirs: adapter.lint_dirs.clone(),
            frameworks_dirs: adapter.frameworks_dirs.clone(),
            spec_paths: adapter.spec_paths(),
            index_zones: adapter.index_zones.clone(),
            docs_enabled: adapter.modules.is_subsystem_enabled(SubsystemId::Docs),
            lint_enabled: adapter.modules.is_subsystem_enabled(SubsystemId::Lint),
            code_enabled: adapter.modules.is_subsystem_enabled(SubsystemId::Code),
        }
    }

    /// Reconstructs an [`Adapter`] carrying all wire-projected effective settings.
    #[must_use]
    pub fn to_adapter(&self) -> Adapter {
        let mut adapter = Adapter {
            sensitive: self.sensitive.clone(),
            adapter_path: self.adapter_path.clone(),
            limits: ScannerLimits {
                max_files: self.limits.max_files,
                max_file_bytes: self.limits.max_file_bytes,
                max_total_bytes: self.limits.max_total_bytes,
                max_metadata_bytes: self.limits.max_metadata_bytes,
                allow_broad_root: self.limits.allow_broad_root,
                ..ScannerLimits::default()
            },
            roots: self.roots.clone(),
            file_roles: FileRolePatterns {
                production: self.file_roles.production.clone(),
                test: self.file_roles.test.clone(),
                generated: self.file_roles.generated.clone(),
            },
            docs: self.docs.clone(),
            ignored_names: self.ignored_names.clone(),
            digest: self.digest.clone(),
            linked_workspaces: self
                .linked_workspaces
                .iter()
                .map(|w| LinkedWorkspace {
                    name: w.name.clone(),
                    path: w.path.clone(),
                    roots: w.roots.clone(),
                    ignored_names: w.ignored_names.clone(),
                    lint: w.lint,
                })
                .collect(),
            lint_dirs: self.lint_dirs.clone(),
            frameworks_dirs: self.frameworks_dirs.clone(),
            index_zones: self.index_zones.clone(),
            ..Adapter::default()
        };
        if !self.spec_paths.is_empty() {
            let spec = SpecConfig {
                paths: self.spec_paths.clone(),
                ..SpecConfig::default()
            };
            adapter.specs.insert("_wire".to_owned(), spec);
        }
        for (id, enabled) in [
            (SubsystemId::Docs, self.docs_enabled),
            (SubsystemId::Lint, self.lint_enabled),
            (SubsystemId::Code, self.code_enabled),
        ] {
            let key = id.as_str().to_owned();
            if enabled {
                adapter.modules.disabled.remove(&key);
                adapter.modules.enabled.insert(key);
            } else {
                adapter.modules.enabled.remove(&key);
                adapter.modules.disabled.insert(key);
            }
        }
        adapter
    }
}

/// Core-owned lint category wire enum matching `acdd_code::lint_contract::LintCategory`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LintCategoryWire {
    Arch,
    Cycles,
    Duplicates,
    DeadTails,
    Syntax,
    Docs,
}

impl LintCategoryWire {
    pub const ALL: &'static [Self] = &[
        Self::Arch,
        Self::Cycles,
        Self::Duplicates,
        Self::DeadTails,
        Self::Syntax,
        Self::Docs,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Arch => "arch",
            Self::Cycles => "cycles",
            Self::Duplicates => "duplicates",
            Self::DeadTails => "dead_tails",
            Self::Syntax => "syntax",
            Self::Docs => "docs",
        }
    }
}

/// Core-owned lint severity wire enum matching `acdd_code::lint_contract::LintSeverity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LintSeverityWire {
    Warn,
    Error,
}

impl LintSeverityWire {
    pub const ALL: &'static [Self] = &[Self::Warn, Self::Error];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }
}

/// Typed `code.claims` symbol citation parsed at the host edge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SymbolClaimWire {
    pub path: Option<String>,
    pub symbol: String,
    pub raw: String,
}

/// Closed entry for `code.claims` preserving per-index valid and malformed citations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum SymbolClaimEntryWire {
    Valid(SymbolClaimWire),
    Malformed { reason: String },
}

/// Typed `lint.lint` gate check parameters parsed directly at the host edge.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LintCheckParamsWire {
    pub categories: Option<Vec<LintCategoryWire>>,
    pub severity: Option<LintSeverityWire>,
    pub rules: Option<Vec<String>>,
    pub target: Option<String>,
}

/// Single closed tagged check + parameter enum making mismatched check/params unrepresentable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "check", rename_all = "snake_case", deny_unknown_fields)]
pub enum DomainCheckSpecWire {
    CodeSeam { target_symbol: Option<String> },
    CodeSignatureScope {},
    CodeClaims { claims: Vec<SymbolClaimEntryWire> },
    LintLint(LintCheckParamsWire),
}

/// Closed wire equivalent of `acdd_core::ports::ConfigScope`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "scope_kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ValidateLintScopeWire {
    Workspace {},
    File { rel_path: String, content: String },
    DocsCheck {},
}

/// Closed wire equivalent of `acdd_core::ports::ConfigDiagnostic`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigDiagnosticWire {
    pub path: String,
    pub code: String,
    pub message: String,
    pub passed: bool,
}

/// Closed typed warning emitted by `collect_unmatched_rule_selector_warnings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LintConfigWarningWire {
    pub code: String,
    pub rule_id: RuleId,
    pub selectors: Vec<String>,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
}

/// Closed wire equivalent of `acdd_core::ports::ConfigValidation` (zero `Vec<Value>`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigValidationWire {
    pub diagnostics: Vec<ConfigDiagnosticWire>,
    pub warnings: Vec<LintConfigWarningWire>,
}

/// One `(baseline, candidate_tree)` round requested in a batched `CodeRequest::BudgetFacts` call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BudgetFactsRoundWire {
    pub baseline: String,
    pub candidate_tree: TreeOid,
}

/// Batched wire request equivalent of one or more `acdd_core::ports::BudgetFactsReq` rounds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BudgetFactsWireReq {
    pub worktree: PathBuf,
    pub rounds: Vec<BudgetFactsRoundWire>,
    pub scope: Vec<String>,
    pub path_policy: WorkspacePathPolicy,
    pub alt_object_dir: Option<PathBuf>,
    pub adapter: EffectiveAdapterWire,
}

/// Closed wire equivalent of `acdd_core::ports::BudgetTestFacts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BudgetFactsWireResp {
    pub candidate_tree: TreeOid,
    pub baseline_spans: TestLineSpans,
    pub candidate_spans: TestLineSpans,
    pub test_files: BTreeSet<String>,
}

/// Closed wire request for indexed context lenses (zero `serde_json::Value`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "lens", rename_all = "snake_case", deny_unknown_fields)]
pub enum ContextLensReqWire {
    CodeSymbols {
        workspace_root: PathBuf,
        worktree: PathBuf,
        admitted_scope: Vec<String>,
        baseline_ref: Option<String>,
        target: Option<String>,
        citation_text: Option<String>,
        reference_patterns: Vec<String>,
        max_bytes: usize,
        path_policy: WorkspacePathPolicy,
        adapter: EffectiveAdapterWire,
    },
    CodeTests {
        workspace_root: PathBuf,
        worktree: PathBuf,
        admitted_scope: Vec<String>,
        baseline_ref: Option<String>,
        target: Option<String>,
        max_bytes: usize,
        path_policy: WorkspacePathPolicy,
        adapter: EffectiveAdapterWire,
    },
    CodeExternalCallers {
        workspace_root: PathBuf,
        worktree: PathBuf,
        admitted_scope: Vec<String>,
        baseline_ref: Option<String>,
        target: Option<String>,
        max_bytes: usize,
        path_policy: WorkspacePathPolicy,
        adapter: EffectiveAdapterWire,
    },
    DocsInvariantsEnrich {
        workspace_root: PathBuf,
        worktree: PathBuf,
        admitted_scope: Vec<String>,
        fallback_limit: usize,
        adapter: EffectiveAdapterWire,
    },
    DocsRankingEnrich {
        workspace_root: PathBuf,
        worktree: PathBuf,
        candidate_paths: Vec<String>,
        admitted_scope: Vec<String>,
        diff_paths: Vec<String>,
        baseline_ref: Option<String>,
        path_policy: WorkspacePathPolicy,
        adapter: EffectiveAdapterWire,
    },
}

/// Discovery source tag for `code.symbols` orientation items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SymbolDiscoveryWire {
    RepoRrf,
}

/// Typed `reference_outlines` entry returned for `code.symbols`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReferenceOutlineWire {
    Resolved {
        selector: String,
        qualname: String,
        line: usize,
        end_line: usize,
        signature: String,
    },
    Unresolved {
        selector: String,
    },
}

/// Typed `canonical_owners` entry returned for `code.symbols`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CanonicalOwnerWire {
    pub rule: String,
    pub owners: Vec<String>,
    pub concern: Option<String>,
}

/// Typed symbol entry returned for `code.symbols`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CodeSymbolItemWire {
    pub qualname: String,
    pub path: Option<String>,
    pub line: usize,
    pub end_line: usize,
    pub signature: String,
    pub callers: Option<u64>,
    pub discovery: Option<SymbolDiscoveryWire>,
    pub score: u64,
}

/// Discovery source tag for `code.tests`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TestDiscoveryWire {
    Graph,
    LiveAst,
}

/// Typed entry returned for `code.tests`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CodeTestItemWire {
    pub path: String,
    pub name: String,
    pub qualname: String,
    pub line: usize,
    pub discovery: TestDiscoveryWire,
    pub score: u64,
}

/// Grouped typed entry returned for `code.external_callers`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExternalCallerItemWire {
    pub path: String,
    pub symbol: String,
    pub signature_changed: bool,
    pub external_callers: Vec<String>,
    pub external_callers_total: Option<usize>,
    pub score: u64,
}

/// Compact typed invariant row returned for `docs.invariants` DB enrichment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndexedInvariantWire {
    pub id: String,
    pub path: String,
    pub line: Option<u64>,
    pub rule: String,
    pub scope_match: bool,
}

/// Raw fallback doc-section invariant row returned from code-map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FallbackInvariantSectionWire {
    pub path: String,
    pub section_title: String,
    pub invariants: Option<String>,
}

/// Closed wire response for indexed context lenses (zero `serde_json::Value`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "lens", rename_all = "snake_case", deny_unknown_fields)]
pub enum ContextLensRespWire {
    CodeSymbols {
        reference_outlines: Vec<ReferenceOutlineWire>,
        canonical_owners: Vec<CanonicalOwnerWire>,
        items: Vec<CodeSymbolItemWire>,
    },
    CodeTests {
        items: Vec<CodeTestItemWire>,
    },
    CodeExternalCallers {
        items: Vec<ExternalCallerItemWire>,
        total: usize,
        truncated: bool,
    },
    DocsInvariantsEnrich {
        has_index: bool,
        direct: Vec<IndexedInvariantWire>,
        fallback: Vec<FallbackInvariantSectionWire>,
        enforced_ids: BTreeSet<String>,
    },
    DocsRankingEnrich {
        scope_linked_paths: BTreeSet<String>,
        diff_linked_paths: BTreeSet<String>,
        diff_symbol_sections: Vec<(String, String)>,
        diff_symbols: BTreeSet<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_struct_variants_reject_unknown_fields_on_wire() {
        let bad_spec = r#"{"check":"code_signature_scope","claims":[]}"#;
        let err = serde_json::from_str::<DomainCheckSpecWire>(bad_spec).unwrap_err();
        assert!(err.to_string().contains("unknown field"), "{err}");

        let ok_spec = r#"{"check":"code_signature_scope"}"#;
        assert_eq!(
            serde_json::from_str::<DomainCheckSpecWire>(ok_spec).unwrap(),
            DomainCheckSpecWire::CodeSignatureScope {}
        );

        let bad_scope = r#"{"scope_kind":"workspace","extra":1}"#;
        let scope_err = serde_json::from_str::<ValidateLintScopeWire>(bad_scope).unwrap_err();
        assert!(
            scope_err.to_string().contains("unknown field"),
            "{scope_err}"
        );
    }
}
