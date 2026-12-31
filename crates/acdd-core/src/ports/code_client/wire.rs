//! Closed typed `CodeRequest`/`CodeResponse` wire enums and DTOs for `acdd-code`.

use super::super::domain::{DomainCheckOutcome, DomainCheckReq, FreshnessObservation};
use super::analyze::AnalyzeResultView;
use super::common::CodeImpactDirection;
use super::domain::{
    BudgetFactsWireReq, BudgetFactsWireResp, ConfigValidationWire, ContextLensReqWire,
    ContextLensRespWire, DomainCheckSpecWire, EffectiveAdapterWire, ValidateLintScopeWire,
};
use super::graph::{CodeGraphOp, GraphQueryPayload};
use super::nav::{
    CodeExplainDirection, CodeExportFormat, ExplainResultView, ExportMapResultView,
    FullOverviewView, ImpactResultView, InspectResultView, SelectorFailureView,
};
use super::read_search::{DocResultView, ReadContent, SearchResultView};
use super::score::ScoreResultView;
use crate::config::versions::SchemaVersionRegistry;
use crate::config::ENGINE_SCHEMA_VERSION;
use crate::contracts::facts::AnalyzeMode;
use crate::contracts::ids::RuleId;
use crate::errors::{AcddError, ErrorCode};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Version handshake exchanged over `acdd-code stdio-oneshot`, `stdio-serve`, and `hook-probe`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CodeHandshake {
    pub protocol_version: u32,
    pub engine_schema_version: u32,
}

impl CodeHandshake {
    /// Returns the handshake descriptor for the current build.
    pub fn current() -> Result<Self, AcddError> {
        let engine_schema_version =
            SchemaVersionRegistry::parse_engine_schema_version(ENGINE_SCHEMA_VERSION)
                .map_err(|skew| skew.into_acdd_error())?;
        Ok(Self {
            protocol_version: SchemaVersionRegistry::CODE_PROVIDER_PROTOCOL_VERSION,
            engine_schema_version,
        })
    }

    /// Fails closed with [`ErrorCode::CodeProviderVersionSkew`] on version mismatch.
    pub fn check_compatibility(&self, expected: &Self) -> Result<(), AcddError> {
        if self != expected {
            return Err(AcddError::new(
                ErrorCode::CodeProviderVersionSkew,
                format!(
                    "code provider version skew: expected protocol={} engine_schema={}, got protocol={} engine_schema={}",
                    expected.protocol_version,
                    expected.engine_schema_version,
                    self.protocol_version,
                    self.engine_schema_version
                ),
            ));
        }
        Ok(())
    }
}

/// Compact hook fact per workspace-relative path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HookPathSummary {
    pub is_file: bool,
    pub is_doc: bool,
    pub lines: u32,
    pub is_dir: bool,
}

/// Typed summary payload for `overview` responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OverviewSummary {
    pub generation: String,
    pub files: u64,
    pub nodes: u64,
    pub edges: u64,
    pub doc_sections: u64,
}

/// Typed summary payload for `analyze` responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnalyzeSummary {
    pub mode: AnalyzeMode,
    pub target: String,
    pub generation: String,
    pub items: u64,
}

/// Typed summary payload for `lint` responses.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LintSummary {
    pub generation: String,
    pub rules_evaluated: usize,
    pub errors: usize,
    pub warnings: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suppressed: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suppressed_by_dominance: Option<usize>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub by_category: std::collections::BTreeMap<String, u64>,
}

/// Typed paginated lint response produced directly by `spectrum::lint` without `serde_json::Value`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LintPageView {
    pub generation: String,
    pub summary: LintSummary,
    pub items: Vec<LintFindingView>,
    pub total: u64,
    pub offset: usize,
    pub limit: usize,
    pub has_more: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_offset: Option<usize>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_categories: Vec<LintSkippedCategoryView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_rules: Vec<LintSkippedRuleView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partial_rules: Vec<LintSkippedRuleView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diff_reuse_hints: Vec<String>,
}

/// Typed pipeline stage metrics carried by [`BuildReportView`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuildPipelineMetricsView {
    pub budget_bytes: u64,
    pub peak_in_flight_bytes: u64,
    pub max_item_bytes: u64,
    pub oversized_admissions: u64,
    pub extracted_files: u64,
    pub ingested_files: u64,
    pub linked_facts_hits: u64,
    pub local_facts_hits: u64,
}

/// Typed framework rule identity carried by [`FrameworkRuleDiagnosticView`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
pub enum FrameworkRuleIdentityView {
    ClassHierarchy { bases: Vec<String> },
    Route { callee: String, method: String },
    DependencyInjection { callee: String },
    Semantic { id: String },
    ExportedEntrypoint { name: String },
    TestDriver { pattern: String },
}

/// Typed framework rule coverage diagnostic carried by [`BuildReportView`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FrameworkRuleDiagnosticView {
    pub framework: String,
    pub workspace: String,
    pub language: String,
    pub rule_domain: String,
    pub code: String,
    pub removed_eligible_rule_identities: Vec<FrameworkRuleIdentityView>,
}

/// Typed cold-build report produced directly by `pipeline::build` without `serde_json::Value`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuildReportView {
    pub output_root: String,
    pub files: u64,
    pub output: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_row_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_row_insert_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_wait_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scan_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extract_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extract_wall_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extract_cpu_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub components_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sqlite_ingest_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persist_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publish_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staged_disk_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linking_facts_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preencoded_facts_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_budget_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scanned_files: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scanned_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification_cache: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pipeline: Option<BuildPipelineMetricsView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub framework_rule_diagnostics: Vec<FrameworkRuleDiagnosticView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup_error: Option<String>,
}

/// Closed read mode selector for `CodeRequest::Read`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CodeReadMode {
    #[default]
    Auto,
    Lines,
    Raw,
    Search,
    Delta,
    Snippet,
    Outline,
}

/// Closed search scope selector for `CodeRequest::Search`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CodeSearchScope {
    #[default]
    All,
    Code,
    Docs,
}

/// Closed lint operation selector for `CodeRequest::LintDetail`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CodeLintOp {
    #[default]
    Report,
    Ratchets,
    Rules,
    Allow,
}

/// Closed document detail selector for `CodeRequest::GetDoc`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CodeDocDetail {
    #[default]
    Compact,
    Full,
}

/// Wire view of `store::facade::overlay::OverlayMeta`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OverlayMetaView {
    pub base_tree_anchor: String,
    pub overlay_generation: String,
    pub worktree_path: String,
    pub schema_version: String,
    pub manifest_digest: String,
}

/// Source declaration site for a lint rule finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LintRuleSourceView {
    pub path: String,
    pub line: usize,
}

/// Wire view of a single lint violation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LintFindingView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub rule_id: RuleId,
    pub severity: String,
    pub path: String,
    pub line: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<usize>,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invariant: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_source: Option<LintRuleSourceView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duplicated_lines: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_status: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub suppressed_by_dominance: bool,
}

/// Wire entry for a skipped lint rule (e.g. diff-scoped rule without baseline).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LintSkippedRuleView {
    #[serde(rename = "rule_id")]
    pub rule_key: String,
    pub reason: String,
}

/// Typed value of one effective lint setting in `LintRuleView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum LintSettingValueView {
    Bool(bool),
    Count(usize),
    Str(String),
    Names(Vec<String>),
}

/// Wire view of one effective lint setting on a rule catalog entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LintRuleSettingView {
    pub name: String,
    pub value: LintSettingValueView,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Wire view of a skipped lint category (e.g. `docs` when disabled).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LintSkippedCategoryView {
    pub category: String,
    pub reason: String,
}

/// Wire view of a rule catalog entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LintRuleView {
    pub id: String,
    pub category: String,
    pub severity: String,
    pub summary: String,
    #[serde(default)]
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invariant: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<LintRuleSettingView>,
}

/// Wire view of a disabled rule entry in `rule_catalog`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DisabledRuleView {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Wire view of a lint allow-baseline entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LintAllowEntryView {
    pub rule_id: RuleId,
    pub path: String,
    pub symbol: Option<String>,
    pub target: Option<String>,
    pub reason: Option<String>,
}

/// Wire view of a single `edit_pulse` advisory finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditPulseFindingView {
    pub priority: u8,
    pub kind: String,
    pub path: String,
    pub line: usize,
    pub message: String,
    #[serde(default)]
    pub external_callers: Vec<String>,
    #[serde(default)]
    pub covering_tests: Vec<String>,
}

/// Wire view of a bounded post-edit pulse summary attached to `delta` reads.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditPulseReportView {
    #[serde(default)]
    pub lines: Vec<String>,
    #[serde(default)]
    pub findings: usize,
}

/// Closed tagged summary for a `delta` refresh.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "build_mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum DeltaReport {
    Cold {
        output_root: String,
        files: u64,
    },
    IncrementalDelta {
        output_root: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        files: Option<u64>,
        changed_files: u64,
        affected_owners: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reparsed_files: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        loaded_fact_files: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rewritten_files: Option<u64>,
    },
    Overlay {
        base_tree_anchor: String,
        modified_files: u64,
        affected_files: u64,
        rewritten_files: u64,
    },
}

/// Wire hit for `ast_grep` responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AstGrepHitView {
    pub path: String,
    pub line: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<usize>,
    pub text: String,
    #[serde(default)]
    pub captures: std::collections::BTreeMap<String, String>,
}

/// Paged `matches` envelope inside `ast_grep` responses.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AstGrepMatchesPageView {
    #[serde(default)]
    pub total: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_status: Option<String>,
    #[serde(default)]
    pub offset: usize,
    #[serde(default)]
    pub limit: usize,
    #[serde(default)]
    pub has_more: bool,
    #[serde(default)]
    pub next_offset: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computation_truncated: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuation_hint: Option<String>,
    #[serde(default)]
    pub generation: String,
    #[serde(default)]
    pub items: Vec<AstGrepHitView>,
}

/// Span coordinates inside an AST pattern diagnostic.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AstGrepSpanView {
    #[serde(default)]
    pub start_byte: usize,
    #[serde(default)]
    pub end_byte: usize,
    #[serde(default)]
    pub start_line: usize,
    #[serde(default)]
    pub start_column: usize,
    #[serde(default)]
    pub end_line: usize,
    #[serde(default)]
    pub end_column: usize,
}

/// Actionable diagnostic returned by `ast_grep` when a pattern cannot be parsed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AstGrepDiagnosticView {
    pub code: String,
    pub language: String,
    pub span: AstGrepSpanView,
    pub hint: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<String>,
}

/// Wire payload for `ast_grep` responses.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AstGrepResultView {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub language: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub generation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matches: Option<AstGrepMatchesPageView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<AstGrepDiagnosticView>,
}

/// Closed request enum sent to `acdd-code`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum CodeRequest {
    Handshake {
        client: CodeHandshake,
    },
    HookProbe {
        paths: Vec<String>,
        searches: Vec<(String, String)>,
    },
    Build {
        output: Option<String>,
        #[serde(default)]
        adapter_path: Option<String>,
    },
    Overview {
        path: Option<String>,
    },
    Analyze {
        mode: AnalyzeMode,
        target: String,
        to: Option<String>,
    },
    Lint {
        categories: Vec<String>,
        path: Option<String>,
        live_edit: Option<String>,
    },
    Read {
        path: Option<String>,
        selector: Option<String>,
        mode: CodeReadMode,
        start_line: Option<usize>,
        line_count: Option<usize>,
        pattern: Option<String>,
        regex: bool,
        context: Option<usize>,
        baseline: Option<String>,
        #[serde(default)]
        paths: Vec<String>,
        #[serde(default)]
        include_hints: bool,
        #[serde(default)]
        leading_lines: Option<usize>,
        #[serde(default)]
        max_body_lines: Option<usize>,
        #[serde(default)]
        source_offset: Option<usize>,
        #[serde(default)]
        limit: Option<usize>,
        #[serde(default)]
        offset: Option<usize>,
        #[serde(default)]
        generation: Option<String>,
        #[serde(default)]
        detail: Option<String>,
        #[serde(default, rename = "active_node_run_id")]
        active_node_run: Option<String>,
        #[serde(default)]
        active_node_scope: Option<String>,
        #[serde(default)]
        active_node_baseline: Option<String>,
        #[serde(default)]
        active_node_claim_tree: Option<String>,
        #[serde(default)]
        active_node_in_place: bool,
        #[serde(default)]
        active_node_has_command: bool,
        #[serde(default)]
        admitted_scope: Vec<String>,
        #[serde(default)]
        protected_paths: Vec<String>,
    },
    Search {
        query: String,
        scope: CodeSearchScope,
        path: Option<String>,
        kind: Option<String>,
        limit: Option<usize>,
        #[serde(default)]
        exact: bool,
        #[serde(default)]
        offset: Option<usize>,
        #[serde(default)]
        generation: Option<String>,
        #[serde(default)]
        detail: Option<String>,
        #[serde(default)]
        scope_name: Option<String>,
        #[serde(default)]
        include_preview: bool,
        #[serde(default)]
        classification: Option<String>,
        #[serde(default)]
        include_pulse: bool,
        #[serde(default)]
        include_excerpt: bool,
        #[serde(default)]
        doc_type: Option<String>,
    },
    AstGrep {
        pattern: String,
        language: Option<String>,
        path: Option<String>,
        limit: Option<usize>,
        #[serde(default)]
        offset: Option<usize>,
        #[serde(default)]
        generation: Option<String>,
    },
    GetDoc {
        target: String,
        section: Option<String>,
        detail: CodeDocDetail,
        #[serde(default)]
        limit: Option<usize>,
        #[serde(default)]
        offset: Option<usize>,
        #[serde(default)]
        generation: Option<String>,
        #[serde(default)]
        include_candidates: bool,
    },
    LintDetail {
        lint_op: CodeLintOp,
        categories: Vec<String>,
        path: Option<String>,
        rule_id: Option<RuleId>,
        allow_path: Option<String>,
        #[serde(default)]
        rule_ids: Vec<RuleId>,
        #[serde(default)]
        minimum_severity: Option<super::domain::LintSeverityWire>,
        #[serde(default)]
        diff_paths: Option<Vec<String>>,
        #[serde(default)]
        baseline_ref: Option<String>,
        #[serde(default)]
        staged: bool,
        #[serde(default)]
        no_baseline: bool,
        #[serde(default)]
        no_cache: bool,
        #[serde(default)]
        limit: Option<usize>,
        #[serde(default)]
        offset: Option<usize>,
        #[serde(default)]
        generation: Option<String>,
    },
    EditPulse {
        paths: Vec<String>,
        git_baseline: Option<String>,
        adapter: Option<EffectiveAdapterWire>,
    },
    PreEditShields {
        paths: Vec<String>,
        protected: Vec<String>,
    },
    OverlayMeta {},
    Delta {
        modified: Vec<String>,
        adapter: Option<String>,
    },
    GraphQuery {
        query_op: CodeGraphOp,
        selector: Option<String>,
        path: Option<String>,
        depth: Option<u32>,
        limit: Option<usize>,
        offset: Option<usize>,
        generation: Option<String>,
        #[serde(default)]
        direction: Option<CodeImpactDirection>,
        #[serde(default)]
        include_coverage: bool,
    },
    Inspect {
        selector: String,
        path: Option<String>,
        limit: Option<usize>,
        #[serde(default)]
        offset: Option<usize>,
        generation: Option<String>,
        #[serde(default)]
        show_source: Option<bool>,
        #[serde(default)]
        leading_lines: Option<usize>,
        #[serde(default)]
        max_body_lines: Option<usize>,
        #[serde(default)]
        source_offset: Option<usize>,
        #[serde(default)]
        detail: Option<String>,
        #[serde(default)]
        show_doc: Option<bool>,
        #[serde(default)]
        include_coverage: bool,
    },
    Explain {
        selector: String,
        path: Option<String>,
        direction: CodeExplainDirection,
        limit: Option<usize>,
        #[serde(default)]
        offset: Option<usize>,
        generation: Option<String>,
        #[serde(default)]
        show_source: Option<bool>,
        #[serde(default)]
        leading_lines: Option<usize>,
        #[serde(default)]
        max_body_lines: Option<usize>,
        #[serde(default)]
        source_offset: Option<usize>,
        #[serde(default)]
        detail: Option<String>,
        #[serde(default)]
        show_doc: Option<bool>,
        #[serde(default)]
        include_coverage: bool,
    },
    Impact {
        selector: Option<String>,
        changes: Option<String>,
        path: Option<String>,
        direction: CodeImpactDirection,
        depth: Option<u32>,
        limit: Option<usize>,
        #[serde(default)]
        offset: Option<usize>,
        generation: Option<String>,
    },
    ExportMap {
        format: CodeExportFormat,
        scope: Option<String>,
        seed: Option<String>,
        max_depth: usize,
    },
    FullOverview {
        path: Option<String>,
        aspects: Vec<String>,
        limit: Option<usize>,
        #[serde(default)]
        offset: Option<usize>,
        #[serde(default)]
        generation: Option<String>,
    },
    AnalyzeDetail {
        mode: AnalyzeMode,
        target: String,
        to: Option<String>,
        include_cycles: Option<bool>,
        base: Option<String>,
        limit: Option<usize>,
        offset: Option<usize>,
        generation: Option<String>,
        #[serde(default)]
        detail: Option<String>,
    },
    Score {
        target: String,
        include_suggestions: bool,
        limit: Option<usize>,
    },
    RunDomainCheck {
        spec: DomainCheckSpecWire,
        adapter: EffectiveAdapterWire,
        req: DomainCheckReq,
    },
    ObserveFreshness {
        spec: DomainCheckSpecWire,
        adapter: EffectiveAdapterWire,
        req: DomainCheckReq,
    },
    ValidateLintConfig {
        adapter: EffectiveAdapterWire,
        scope: ValidateLintScopeWire,
    },
    RefreshWorktreeIndex {
        adapter: EffectiveAdapterWire,
        explicit_db: bool,
    },
    BudgetFacts {
        req: BudgetFactsWireReq,
    },
    ContextLens {
        req: ContextLensReqWire,
    },
}

/// Closed response enum returned by `acdd-code`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CodeResponse {
    Handshake {
        server: CodeHandshake,
    },
    HookProbe {
        paths: BTreeMap<String, HookPathSummary>,
        symbols: Vec<(String, String)>,
    },
    Build {
        output_root: String,
        files: u64,
        output: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link_wait_ms: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scan_ms: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        extract_wall_ms: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        components_ms: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        persist_ms: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        verify_ms: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        publish_ms: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elapsed_ms: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link_ms: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        extract_ms: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        staged_disk_bytes: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        verification_cache: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pipeline: Option<BuildPipelineMetricsView>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        framework_rule_diagnostics: Vec<FrameworkRuleDiagnosticView>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cleanup_error: Option<String>,
    },
    Overview(OverviewSummary),
    Analyze(AnalyzeSummary),
    Lint(LintSummary),
    Read(ReadContent),
    Search(SearchResultView),
    AstGrep(AstGrepResultView),
    GetDoc(DocResultView),
    LintDetail {
        lint_op: CodeLintOp,
        generation: String,
        summary: LintSummary,
        findings: Vec<LintFindingView>,
        rules: Vec<LintRuleView>,
        allow_entries: Vec<LintAllowEntryView>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        total: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        has_more: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next_offset: Option<usize>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        categories: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        disabled_rules: Vec<DisabledRuleView>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        skipped_categories: Vec<LintSkippedCategoryView>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        skipped_rules: Vec<LintSkippedRuleView>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        partial_rules: Vec<LintSkippedRuleView>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        diff_reuse_hints: Vec<String>,
    },
    EditPulse {
        checked_paths: Vec<String>,
        skipped_paths: Vec<String>,
        lines: Vec<String>,
        findings: Vec<EditPulseFindingView>,
    },
    PreEditShields {
        shields: BTreeMap<String, String>,
    },
    OverlayMeta {
        meta: Option<OverlayMetaView>,
    },
    Delta {
        report: DeltaReport,
    },
    GraphQuery(GraphQueryPayload),
    Inspect(InspectResultView),
    Explain(ExplainResultView),
    Impact(ImpactResultView),
    ExportMap(ExportMapResultView),
    FullOverview(FullOverviewView),
    AnalyzeDetail(AnalyzeResultView),
    Score(ScoreResultView),
    DomainCheckOutcome(DomainCheckOutcome),
    FreshnessObservation(FreshnessObservation),
    ValidateLintConfig {
        validation: Option<ConfigValidationWire>,
    },
    BudgetFacts {
        facts: Vec<Option<BudgetFactsWireResp>>,
    },
    RefreshWorktreeIndex {
        refreshed: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refresh_kind: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        freshness: Option<super::discovery::FreshnessEvidenceView>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        diagnostics: Vec<String>,
    },
    ContextLens(ContextLensRespWire),
    SelectorError(SelectorFailureView),
    Error {
        code: String,
        message: String,
    },
}

impl CodeResponse {
    /// Converts a typed [`AcddError`] into the closed error response variant.
    #[must_use]
    pub fn from_error(err: &AcddError) -> Self {
        Self::Error {
            code: err.code.as_str().to_owned(),
            message: err.message.clone(),
        }
    }
}
