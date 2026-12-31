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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LintSummary {
    pub generation: String,
    pub rules_evaluated: usize,
    pub errors: usize,
    pub warnings: usize,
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

/// Wire view of a single lint violation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LintFindingView {
    pub rule_id: RuleId,
    pub severity: String,
    pub path: String,
    pub line: usize,
    pub message: String,
}

/// Wire view of a rule catalog entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LintRuleView {
    pub id: String,
    pub category: String,
    pub severity: String,
    pub summary: String,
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
        changed_files: u64,
        affected_owners: u64,
    },
    Overlay {
        base_tree_anchor: String,
        modified_files: u64,
        affected_files: u64,
        rewritten_files: u64,
    },
}

/// Wire payload for `read` responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadContent {
    pub path: String,
    pub content: String,
    pub truncated: bool,
    pub generation: Option<String>,
}

/// Wire hit for `search` responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchHitView {
    pub path: String,
    pub line: usize,
    pub kind: String,
    pub name: String,
    pub snippet: String,
}

/// Wire payload for `search` responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchResultView {
    pub generation: String,
    pub total: u64,
    pub matches: Vec<SearchHitView>,
}

/// Wire hit for `ast_grep` responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AstGrepHitView {
    pub path: String,
    pub line: usize,
    pub text: String,
}

/// Wire payload for `ast_grep` responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AstGrepResultView {
    pub generation: String,
    pub total: u64,
    pub matches: Vec<AstGrepHitView>,
}

/// Wire payload for `get_doc` responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocResultView {
    pub path: String,
    pub title: String,
    pub content: String,
    pub truncated: bool,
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
    },
    Search {
        query: String,
        scope: CodeSearchScope,
        path: Option<String>,
        kind: Option<String>,
        limit: Option<usize>,
    },
    AstGrep {
        pattern: String,
        language: Option<String>,
        path: Option<String>,
        limit: Option<usize>,
    },
    GetDoc {
        target: String,
        section: Option<String>,
        detail: CodeDocDetail,
    },
    LintDetail {
        lint_op: CodeLintOp,
        categories: Vec<String>,
        path: Option<String>,
        rule_id: Option<RuleId>,
        allow_path: Option<String>,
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
    },
    Inspect {
        selector: String,
        path: Option<String>,
        limit: Option<usize>,
        #[serde(default)]
        offset: Option<usize>,
        generation: Option<String>,
    },
    Explain {
        selector: String,
        path: Option<String>,
        direction: CodeExplainDirection,
        limit: Option<usize>,
        #[serde(default)]
        offset: Option<usize>,
        generation: Option<String>,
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
